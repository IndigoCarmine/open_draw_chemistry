//! From the reactants to the products by the cheapest sequence of steps ([`super::steps`]):
//! best first, over the atoms that change and the lone pairs and π bonds next to them.
//!
//! Bonds between heavy atoms are only made when the products have them and only broken when
//! they do not, so what the search has to find is the order, and the protons and π electrons
//! that move on the way.

use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};

use super::mapping::Goal;
use super::state::{El, Species, State};
use super::steps::{Step, cost, strain};

/// The most steps a mechanism may take.
const MAX_STEPS: usize = 8;
/// States looked at before giving up.
const MAX_EXPANDED: usize = 12_000;
/// The dearest mechanism still offered.
const MAX_COST: f64 = 16.0;
/// The longest path of a step, in bonds.
const MAX_EDGES: usize = 7;

/// A mechanism: its steps in order, and how unlikely it is.
#[derive(Debug, Clone)]
pub struct Route {
    pub steps: Vec<Step>,
    pub cost: f64,
}

struct Search<'a> {
    base: &'a Species,
    goal: &'a Goal,
    /// The heavy atoms that may take part.
    active: Vec<bool>,
    zone: Vec<usize>,
    /// The bonds between heavy atoms the goal changes.
    changes: Vec<(usize, usize)>,
}

#[derive(Debug, PartialEq, Eq, Hash)]
struct Key {
    bonds: Vec<((usize, usize), i8)>,
    charges: Vec<(usize, i8)>,
    hydrogens: Vec<(usize, i8)>,
    free: i16,
}

/// A state found, in the order they are looked at: cheapest first, then oldest.
struct Entry {
    estimate: f64,
    index: usize,
}

impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Entry {}
impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Entry {
    fn cmp(&self, other: &Self) -> Ordering {
        self.estimate
            .total_cmp(&other.estimate)
            .then(self.index.cmp(&other.index))
    }
}

struct Seen {
    state: State,
    cost: f64,
    depth: usize,
    from: Option<(usize, Step)>,
}

impl<'a> Search<'a> {
    fn new(base: &'a Species, goal: &'a Goal) -> Self {
        let changes = goal.changes(base);
        let mut active = vec![false; base.nodes.len()];
        let mut front: Vec<usize> = changes.iter().flat_map(|&(i, j)| [i, j]).collect();
        front.extend((0..base.heavy).filter(|&i| goal.atom_changes(base, i)));
        for &i in &front {
            active[i] = true;
        }
        let aromatic = aromatic_atoms(base);
        // The groups a change can lean on: π bonds and lone pairs beside it, and beside those.
        for _ in 0..3 {
            let mut next = Vec::new();
            for &i in &front {
                for j in base.heavy_neighbors(i) {
                    let pi = base.neighbors[j].iter().any(|&k| base.order(j, k) > 1);
                    let inside = aromatic[j] && !aromatic[i];
                    if !active[j] && !inside && (pi || base.nodes[j].el.is_hetero()) {
                        active[j] = true;
                        next.push(j);
                    }
                }
            }
            front = next;
        }
        // Reagents that are in no product: acids, bases, hydride donors.
        for part in base.components() {
            if part.iter().any(|&i| i < base.heavy && goal.is_mapped(i)) {
                continue;
            }
            for i in part {
                let n = &base.nodes[i];
                if n.el.is_hetero() || n.charge < 0 || base.is_h(i) {
                    active[i] = true;
                }
            }
        }
        for (i, n) in base.nodes.iter().enumerate() {
            if n.el == El::Inert {
                active[i] = false;
            }
        }
        let zone = (0..base.nodes.len()).filter(|&i| active[i]).collect();
        Self {
            base,
            goal,
            active,
            zone,
            changes,
        }
    }

    fn key(&self, s: &State) -> Key {
        let mut key = Key {
            bonds: Vec::new(),
            charges: Vec::new(),
            hydrogens: Vec::new(),
            free: 0,
        };
        for &((i, j), by) in &s.bonds {
            if self.base.is_h(j) {
                match key.hydrogens.binary_search_by_key(&i, |e| e.0) {
                    Ok(k) => key.hydrogens[k].1 += by,
                    Err(k) => key.hydrogens.insert(k, (i, by)),
                }
            } else {
                key.bonds.push(((i, j), by));
            }
        }
        key.hydrogens.retain(|e| e.1 != 0);
        for &(i, by) in &s.charges {
            if self.base.is_h(i) {
                key.free += i16::from(by);
            } else {
                key.charges.push((i, by));
            }
        }
        key
    }

    /// How far `s` is from the goal: what is left to change.
    fn left(&self, s: &State) -> (usize, usize) {
        let wrong =
            |&(i, j): &(usize, usize)| s.order(self.base, i, j) != self.goal.order(i, j) as i8;
        let bonds = self.changes.iter().filter(|c| wrong(c)).count()
            + s.bonds
                .iter()
                .map(|b| b.0)
                .filter(|&(i, j)| j < self.base.heavy && self.goal.covers(i, j))
                .filter(|c| self.changes.binary_search(c).is_err() && wrong(c))
                .count();
        let atoms = self
            .zone
            .iter()
            .filter(|&&i| i < self.base.heavy && self.goal.is_mapped(i))
            .map(|&i| {
                self.goal.hydrogens[i].abs_diff(s.h_count(self.base, i))
                    + usize::from(self.goal.charge[i] != s.charge(self.base, i))
            })
            .sum();
        (bonds, atoms)
    }

    /// Whether `i` may give up a hydrogen: heteroatoms may at any time, carbon only when it
    /// has more than it will.
    fn gives_h(&self, s: &State, i: usize) -> bool {
        if !self.active[i] {
            return false;
        }
        match self.base.nodes[i].el {
            El::C => self.goal.is_mapped(i) && s.h_count(self.base, i) > self.goal.hydrogens[i],
            El::Inert => false,
            _ => true,
        }
    }

    fn takes_h(&self, s: &State, i: usize) -> bool {
        if !self.active[i] {
            return false;
        }
        match self.base.nodes[i].el {
            El::C if self.goal.is_mapped(i) => s.h_count(self.base, i) < self.goal.hydrogens[i],
            El::C | El::H => s.charge(self.base, i) < 0,
            el if el.is_halogen() => s.charge(self.base, i) < 0,
            El::B | El::Al | El::Si | El::Inert => false,
            _ => true,
        }
    }

    /// Whether a bond may be made (or made one order higher) from `a` to `b`.
    fn may_make(&self, s: &State, a: usize, b: usize) -> bool {
        let order = s.order(self.base, a, b);
        if self.base.is_h(b) {
            return order == 0 && self.takes_h(s, a);
        }
        if self.base.is_h(a) {
            return order == 0 && self.base.nodes[b].el == El::C && self.takes_h(s, b);
        }
        if !self.active[a] || !self.active[b] {
            return false;
        }
        let aim = self.goal.order(a, b).max(self.base.order(a, b));
        match order {
            0 => self.goal.order(a, b) > 0 || self.bridges(s, a, b) || self.bridges(s, b, a),
            1 => true,
            2 => aim == 3,
            _ => false,
        }
    }

    /// Whether a halogen `x` going to a carbon beside `c` may hold on to `c` as well meanwhile
    /// (a bromonium ion).
    fn bridges(&self, s: &State, x: usize, c: usize) -> bool {
        matches!(self.base.nodes[x].el, El::Cl | El::Br | El::I)
            && self.base.nodes[c].el == El::C
            && s.neighbors(self.base, c).iter().any(|&(n, _)| {
                n < self.base.heavy && self.base.nodes[n].el == El::C && self.goal.order(x, n) > 0
            })
    }

    fn may_break(&self, s: &State, a: usize, b: usize) -> bool {
        let order = s.order(self.base, a, b);
        if order < 1 {
            return false;
        }
        if self.base.is_h(b) || self.base.is_h(a) {
            let heavy = if self.base.is_h(b) { a } else { b };
            return self.gives_h(s, heavy);
        }
        self.active[a]
            && self.active[b]
            && (order > 1 || (self.goal.covers(a, b) && self.goal.order(a, b) == 0))
    }

    /// Whether the atoms of `step` are all left in a state an atom can be in.
    fn is_sound(&self, after: &State, step: &Step) -> bool {
        step.path.iter().all(|&i| {
            let electrons = after.electrons(self.base, i);
            let charge = after.charge(self.base, i);
            after.is_sound(self.base, i)
                && match self.base.nodes[i].el {
                    // No free hydride.
                    El::H => charge == 1 || (electrons == 2 && charge == 0),
                    El::C => {
                        electrons == 8
                            || (electrons == 6 && charge == 1 && !self.has_donor(after, i))
                    }
                    El::B | El::Al | El::Si => electrons >= 6 && charge <= 1,
                    _ => electrons >= 8 && charge.abs() <= 1,
                }
        })
    }

    /// Whether an atom beside the empty carbon `i` would share a lone pair with it: that cation
    /// is written with the double bond (C=O⁺, C=N⁺) and is reached by the pair pushing in.
    fn has_donor(&self, s: &State, i: usize) -> bool {
        s.neighbors(self.base, i).iter().any(|&(n, _)| {
            matches!(self.base.nodes[n].el, El::N | El::O | El::S)
                && s.charge(self.base, n) <= 0
                && s.has_lone_pair(self.base, n)
        })
    }

    /// The hydrogens a step can reach: one of each atom's, as they are alike.
    fn movable_hydrogens(&self, s: &State) -> Vec<(usize, Option<usize>)> {
        let mut out = Vec::new();
        for h in self.base.heavy..self.base.nodes.len() {
            if !self.base.is_h(h) {
                continue;
            }
            match s.neighbors(self.base, h).first() {
                None if s.charge(self.base, h) > 0 => out.push((h, None)),
                None => {}
                Some(&(x, _)) if self.gives_h(s, x) && !out.iter().any(|o| o.1 == Some(x)) => {
                    out.push((h, Some(x)));
                }
                Some(_) => {}
            }
        }
        // One free proton stands for all.
        let mut free = false;
        out.retain(|o| o.1.is_some() || !std::mem::replace(&mut free, true));
        out
    }

    fn steps(&self, s: &State) -> Vec<(Step, State)> {
        let hydrogens = self.movable_hydrogens(s);
        let mut found = Vec::new();
        for &x in &self.zone {
            let el = self.base.nodes[x].el;
            if s.has_lone_pair(self.base, x) && s.charge(self.base, x) <= 0 && el != El::Inert {
                self.extend(s, &hydrogens, &mut vec![x], true, &mut found);
            }
            if matches!(el, El::C | El::B | El::Al) {
                self.extend(s, &hydrogens, &mut vec![x], false, &mut found);
            }
        }
        for &(h, on) in &hydrogens {
            if on.is_some() {
                self.extend(s, &hydrogens, &mut vec![h], false, &mut found);
            }
        }
        found
    }

    fn keep(&self, s: &State, step: Step, found: &mut Vec<(Step, State)>) {
        let after = step.apply(s);
        if self.is_sound(&after, &step) {
            found.push((step, after));
        }
    }

    fn extend(
        &self,
        s: &State,
        hydrogens: &[(usize, Option<usize>)],
        path: &mut Vec<usize>,
        from_pair: bool,
        found: &mut Vec<(Step, State)>,
    ) {
        let edges = path.len() - 1;
        let here = path[edges];
        let make = edges.is_multiple_of(2) == from_pair;
        // It may end here: after a bond is broken onto `here`, or made to it if it had room.
        if edges > 0 && (make || s.has_room(self.base, here) || here == path[0]) {
            let step = Step {
                path: path.clone(),
                from_pair,
            };
            self.keep(s, step, found);
        }
        if edges >= MAX_EDGES || (edges > 0 && here == path[0] && !from_pair) {
            return;
        }
        let nexts: Vec<usize> = if make {
            let bound = self.zone.iter().copied().filter(|&y| !self.base.is_h(y));
            let free = hydrogens
                .iter()
                .filter(|h| h.1 != Some(here) && !self.base.is_h(here))
                .map(|h| h.0);
            let hydride = self.base.nodes[here].el == El::H && s.charge(self.base, here) < 0;
            let acid = hydrogens.iter().filter(|_| hydride).map(|h| h.0);
            bound.chain(free).chain(acid).collect()
        } else {
            s.neighbors(self.base, here)
                .into_iter()
                .map(|n| n.0)
                .filter(|&y| !self.base.is_h(y) || hydrogens.iter().any(|h| h.0 == y))
                .collect()
        };
        for next in nexts {
            if next == here {
                continue;
            }
            // Back to the start only: to close a ring of electrons, or to use the atom that
            // began as a nucleophile a second time (a bromonium ion).
            if path.contains(&next) && !(make && next == path[0] && edges >= 2) {
                continue;
            }
            let allowed = if make {
                self.may_make(s, here, next)
            } else {
                self.may_break(s, here, next)
            };
            if !allowed || path.windows(2).any(|w| w == [next, here]) {
                continue;
            }
            path.push(next);
            self.extend(s, hydrogens, path, from_pair, found);
            path.pop();
        }
    }

    fn run(&self, bound: f64) -> Option<Route> {
        let start = State::default();
        let estimate = |s: &State| {
            let (bonds, atoms) = self.left(s);
            0.3 * bonds as f64 + 0.15 * atoms as f64
        };
        let mut best: HashMap<Key, f64> = HashMap::from([(self.key(&start), 0.0)]);
        let mut heap = BinaryHeap::from([Reverse(Entry {
            estimate: estimate(&start),
            index: 0,
        })]);
        let mut seen = vec![Seen {
            state: start,
            cost: 0.0,
            depth: 0,
            from: None,
        }];
        let mut expanded = 0;
        while let Some(Reverse(entry)) = heap.pop() {
            let at = entry.index;
            let (here, so_far, depth) = (seen[at].state.clone(), seen[at].cost, seen[at].depth);
            if best.get(&self.key(&here)).is_some_and(|&b| b < so_far) {
                continue;
            }
            if depth > 0 && self.left(&here) == (0, 0) {
                let mut steps = Vec::new();
                let mut k = at;
                while let Some((from, step)) = &seen[k].from {
                    steps.push(step.clone());
                    k = *from;
                }
                steps.reverse();
                return Some(Route {
                    steps,
                    cost: so_far,
                });
            }
            expanded += 1;
            if expanded > MAX_EXPANDED {
                return None;
            }
            if depth >= MAX_STEPS {
                continue;
            }
            for (step, after) in self.steps(&here) {
                let total = so_far
                    + cost(self.base, &here, &after, &step)
                    + strain(self.base, &after, &self.zone);
                if total >= bound {
                    continue;
                }
                let key = self.key(&after);
                if best.get(&key).is_some_and(|&b| b <= total) {
                    continue;
                }
                best.insert(key, total);
                heap.push(Reverse(Entry {
                    estimate: total + estimate(&after),
                    index: seen.len(),
                }));
                seen.push(Seen {
                    state: after,
                    cost: total,
                    depth: depth + 1,
                    from: Some((at, step)),
                });
            }
        }
        None
    }
}

/// The atoms of six-membered rings of alternating double bonds.
fn aromatic_atoms(base: &Species) -> Vec<bool> {
    let mut out = vec![false; base.nodes.len()];
    let double = |i: usize| base.heavy_neighbors(i).find(|&j| base.order(i, j) == 2);
    for a in 0..base.heavy {
        let Some(b) = double(a) else { continue };
        for c in base.heavy_neighbors(b).filter(|&c| c != a) {
            let Some(d) = double(c).filter(|&d| d != a && d != b) else {
                continue;
            };
            for e in base.heavy_neighbors(d).filter(|&e| ![a, b, c].contains(&e)) {
                let Some(f) = double(e).filter(|f| ![a, b, c, d].contains(f)) else {
                    continue;
                };
                if base.order(f, a) == 1 {
                    for i in [a, b, c, d, e, f] {
                        out[i] = true;
                    }
                }
            }
        }
    }
    out
}

/// The cheapest mechanism from `base` to one of `goals`, and which.
pub fn cheapest(base: &Species, goals: &[Goal]) -> Option<(usize, Route)> {
    let mut best: Option<(usize, Route)> = None;
    for (k, goal) in goals.iter().enumerate() {
        let bound = best.as_ref().map_or(MAX_COST, |b| b.1.cost - 1e-6);
        if let Some(route) = Search::new(base, goal).run(bound) {
            best = Some((k, route));
        }
    }
    best
}
