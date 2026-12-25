//! One elementary step: a chain of electron pairs, each pushing the next.
//!
//! A step is a path of atoms along which bonds are made and broken in turn. It starts at a lone
//! pair (the first bond is made) or at a bond (the first is broken), and ends where a pair
//! finds room (an empty orbital, or the atom a bond breaks onto). Substitution, addition,
//! elimination, proton and hydride transfer, ionization and rearrangement are all such paths,
//! and a pericyclic reaction is one that closes on itself.
//!
//! [`cost`] says how unlikely a step is. The numbers are rules of thumb, in units of an easy
//! step: enough to choose between a carbonyl's addition–elimination and a displacement at it,
//! not to predict rates.

use super::state::{El, Species, State};

/// A step, as the atoms the electrons go along.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Step {
    pub path: Vec<usize>,
    /// Whether it starts with a lone pair of the first atom, not with its bond to the second.
    pub from_pair: bool,
}

/// Where the electrons of one curly arrow come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Pair(usize),
    /// The bond of the two atoms, whose electrons go by way of the second.
    Bond(usize, usize),
}

/// Where they go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Atom(usize),
    Bond(usize, usize),
}

impl Step {
    /// Whether the bond from the path's `k`th atom to the next is made (else it is broken).
    pub fn makes(&self, k: usize) -> bool {
        k.is_multiple_of(2) == self.from_pair
    }

    pub fn edges(&self) -> impl Iterator<Item = (usize, usize, bool)> + '_ {
        self.path
            .windows(2)
            .enumerate()
            .map(|(k, w)| (w[0], w[1], self.makes(k)))
    }

    pub fn apply(&self, before: &State) -> State {
        let mut after = before.clone();
        for (a, b, made) in self.edges() {
            after.change_order(a, b, if made { 1 } else { -1 });
        }
        after.change_charge(self.path[0], 1);
        after.change_charge(self.path[self.path.len() - 1], -1);
        after
    }

    /// The curly arrows of the step, in the order the electrons push.
    pub fn arrows(&self, base: &Species, before: &State) -> Vec<(Source, Target)> {
        let target = |a: usize, b: usize| {
            if before.order(base, a, b) > 0 {
                Target::Bond(a, b)
            } else {
                Target::Atom(b)
            }
        };
        let mut out = Vec::new();
        let mut k = 0;
        if self.from_pair {
            out.push((
                Source::Pair(self.path[0]),
                target(self.path[0], self.path[1]),
            ));
            k = 1;
        }
        while k + 1 < self.path.len() {
            let (a, b) = (self.path[k], self.path[k + 1]);
            let to = match self.path.get(k + 2) {
                Some(&c) => target(b, c),
                None => Target::Atom(b),
            };
            out.push((Source::Bond(a, b), to));
            k += 2;
        }
        out
    }
}

struct Look<'a> {
    base: &'a Species,
    state: &'a State,
}

impl Look<'_> {
    fn el(&self, i: usize) -> El {
        self.base.nodes[i].el
    }

    fn charge(&self, i: usize) -> i8 {
        self.state.charge(self.base, i)
    }

    fn around(&self, i: usize) -> Vec<(usize, i8)> {
        self.state.neighbors(self.base, i)
    }

    /// A double or triple bond at atom `i`.
    fn has_pi(&self, i: usize) -> bool {
        self.around(i).iter().any(|n| n.1 > 1)
    }

    /// How many neighbours of `i` other than `but` are electron-withdrawing π systems: a C=O,
    /// C=N, C≡N, N=O, S=O or P=O.
    fn withdrawing(&self, i: usize, but: Option<usize>) -> usize {
        self.around(i)
            .iter()
            .filter(|n| Some(n.0) != but && self.el(n.0) != El::H)
            .filter(|n| {
                self.around(n.0).iter().any(|m| {
                    m.0 != i
                        && m.1 > 1
                        && matches!(self.el(m.0), El::O | El::N | El::S)
                        && self.el(n.0) != El::O
                })
            })
            .count()
    }

    /// Whether `i` is beside an unsaturated carbon (a phenol's O, an allylic carbon).
    fn beside_pi(&self, i: usize) -> bool {
        self.around(i)
            .iter()
            .any(|n| self.el(n.0) == El::C && self.has_pi(n.0))
    }

    fn in_three_ring(&self, a: usize, b: usize) -> bool {
        self.around(a)
            .iter()
            .any(|n| n.0 != b && self.el(n.0) != El::H && self.state.order(self.base, n.0, b) > 0)
    }

    /// About the pKa of a hydrogen on atom `x`, as it is in this state.
    fn acidity(&self, x: usize) -> f64 {
        let charge = self.charge(x);
        let withdrawing = self.withdrawing(x, None);
        match self.el(x) {
            El::O if charge > 0 && self.has_pi(x) => -6.0,
            El::O if charge > 0 => -2.0,
            El::O if withdrawing > 0 => {
                let strong = self
                    .around(x)
                    .iter()
                    .any(|n| matches!(self.el(n.0), El::S | El::P | El::N));
                if strong { 0.0 } else { 4.8 }
            }
            El::O if self.beside_pi(x) => 10.0,
            El::O => 16.0,
            El::N if charge > 0 && withdrawing > 0 => 0.0,
            El::N if charge > 0 && (self.has_pi(x) || self.beside_pi(x)) => 5.5,
            El::N if charge > 0 => 10.0,
            El::N if withdrawing > 1 => 9.0,
            El::N if withdrawing > 0 => 17.0,
            El::N => 36.0,
            El::S if charge > 0 => -7.0,
            El::S => 9.0,
            El::P if charge > 0 => 5.0,
            El::P => 27.0,
            El::F => 3.0,
            El::Cl => -7.0,
            El::Br => -9.0,
            El::I => -10.0,
            El::C => {
                let cation = self
                    .around(x)
                    .iter()
                    .any(|n| self.el(n.0) == El::C && self.is_empty_carbon(n.0));
                let onium = self.around(x).iter().any(|n| {
                    self.around(n.0)
                        .iter()
                        .any(|m| m.1 > 1 && self.charge(m.0) > 0)
                });
                let triple = self.around(x).iter().any(|n| n.1 == 3);
                match withdrawing {
                    _ if cation => -5.0,
                    _ if onium => 5.0,
                    0 if triple => 25.0,
                    0 if self.beside_pi(x) => 41.0,
                    0 => 50.0,
                    1 => 20.0,
                    _ => 11.0,
                }
            }
            El::H => 35.0,
            // Their hydrogens leave as hydride, never as protons.
            El::B | El::Al => 500.0,
            _ => 30.0,
        }
    }

    fn is_empty_carbon(&self, i: usize) -> bool {
        self.el(i) == El::C && self.charge(i) > 0 && self.state.electrons(self.base, i) < 8
    }

    /// The carbons on `i`, `but` two atoms aside.
    fn degree(&self, i: usize, but: [usize; 2]) -> usize {
        self.around(i)
            .iter()
            .filter(|n| !but.contains(&n.0) && self.el(n.0) == El::C)
            .count()
    }
}

/// How unstable the charges of `state` at `atoms` are.
pub fn strain(base: &Species, state: &State, atoms: &[usize]) -> f64 {
    let look = Look { base, state };
    let mut total = 0.0;
    let (mut acid, mut alkali) = (false, false);
    for &i in atoms {
        let charge = look.charge(i);
        if charge == 0 {
            continue;
        }
        if charge.abs() > 1 {
            total += 6.0;
        }
        let around = look.around(i);
        total += match (look.el(i), charge > 0) {
            (El::C, true) => {
                let donor = around
                    .iter()
                    .any(|n| look.el(n.0).is_hetero() && look.state.has_lone_pair(base, n.0));
                let carbons = look.degree(i, [i, i]);
                let pi = around
                    .iter()
                    .filter(|n| look.el(n.0) == El::C && look.has_pi(n.0))
                    .count();
                let own: f64 = match carbons {
                    0 => 6.0,
                    1 => 3.9,
                    2 => 2.5,
                    _ => 1.2,
                };
                let vinyl = if look.has_pi(i) { 3.0 } else { 0.0 };
                let acyl = 3.0 * look.withdrawing(i, None) as f64;
                if donor {
                    1.5 + acyl
                } else {
                    (own - 1.5 * pi as f64).max(0.6) + vinyl + acyl
                }
            }
            (El::C, false) => {
                alkali = true;
                let triple = around.iter().any(|n| n.1 == 3);
                let ylide = around
                    .iter()
                    .any(|n| look.charge(n.0) > 0 && look.el(n.0) != El::C);
                match look.withdrawing(i, None) {
                    _ if triple || ylide => 0.8,
                    0 if look.beside_pi(i) => 3.0,
                    0 => 4.0,
                    1 => 1.5,
                    _ => 0.8,
                }
            }
            (El::N, false) if look.withdrawing(i, None) > 0 => 1.0,
            (El::N, false) => {
                alkali = true;
                2.5
            }
            (El::O, false) if look.acidity(i) > 12.0 => {
                alkali = true;
                0.4
            }
            (El::O, false) => 0.1,
            (El::O, true) => {
                acid = true;
                0.7
            }
            (El::N, true) => 0.1,
            (el, true) if el.is_halogen() => 1.2,
            (El::B | El::Al | El::Si, false) => 0.1,
            (El::H, true) => 0.2,
            (El::H, false) => 1.0,
            _ => 0.0,
        };
    }
    if acid && alkali {
        total += 1.0;
    }
    total
}

/// How unlikely a step is whose electrons go round a ring: easy for the pericyclic reactions of
/// six electrons (a cycloaddition or its reverse, a sigmatropic shift; an ene reaction is
/// harder), not for bonds that merely happen to change in a circle.
fn ring_cost(base: &Species, before: &State, after: &State, step: &Step) -> f64 {
    const NONE: f64 = 50.0;
    if step.path.len() != 7 {
        return NONE;
    }
    let (mut made_sigma, mut broken_sigma, mut hydrogen) = (0, 0, false);
    for (a, b, made) in step.edges() {
        if base.is_h(a) || base.is_h(b) {
            let heavy = if base.is_h(a) { b } else { a };
            if base.nodes[heavy].el != El::C {
                return NONE;
            }
            hydrogen = true;
        }
        if made && before.order(base, a, b) == 0 {
            made_sigma += 1;
        } else if !made && after.order(base, a, b) == 0 {
            broken_sigma += 1;
        }
    }
    match (made_sigma, broken_sigma) {
        (2, 0) | (0, 2) | (1, 1) if !hydrogen => 1.2,
        (2, 1) | (1, 2) if hydrogen => 3.0,
        _ => NONE,
    }
}

/// How unlikely `step` is, taking `before` to `after`; 1 is an easy step.
pub fn cost(base: &Species, before: &State, after: &State, step: &Step) -> f64 {
    let was = Look {
        base,
        state: before,
    };
    let is = Look { base, state: after };
    let path = &step.path;
    let is_h = |i: usize| base.is_h(i);
    let last = path[path.len() - 1];

    if path[0] == last {
        return ring_cost(base, before, after, step);
    }
    // A hydrogen leaving on its own: to a base that is not drawn.
    if !step.from_pair && is_h(path[0]) {
        let uphill = (was.acidity(path[1]) + 2.0).max(0.0);
        let displaces = step.edges().any(|(a, b, made)| {
            !is_h(a) && !is_h(b) && (if made { before } else { after }).order(base, a, b) == 0
        });
        let far = path.len().saturating_sub(3) as f64;
        return 1.6 + 0.12 * uphill + 1.5 * far + if displaces { 6.0 } else { 0.0 };
    }
    // A proton passed from one atom to another.
    if step.from_pair && is_h(path[1]) && path.len() <= 3 {
        let taken = is.acidity(path[0]);
        let given = path.get(2).map_or(-2.0, |&x| was.acidity(x));
        let near = path
            .get(2)
            .is_some_and(|&x| before.neighbors(base, path[0]).iter().any(|n| n.0 == x));
        return 0.6 + 0.12 * (given - taken).max(0.0) + if near { 1.5 } else { 0.0 };
    }

    let mut total = 1.0;
    let edges: Vec<(usize, usize, bool)> = step.edges().collect();
    let sigma = |&(a, b, made): &(usize, usize, bool)| {
        !is_h(a)
            && !is_h(b)
            && if made {
                before.order(base, a, b) == 0
            } else {
                after.order(base, a, b) == 0
            }
    };
    let moves_h = path.iter().any(|&i| is_h(i));

    // The atom that starts it, by giving a pair.
    let first = path[0];
    if step.from_pair {
        let resonance = was.withdrawing(first, Some(path[1])) > 0;
        if was.charge(first) == 0 {
            if resonance && matches!(was.el(first), El::N | El::O) {
                total += 1.5;
            }
            let twice = path[1..].contains(&first);
            if was.el(first).is_halogen() && !twice {
                total += 1.0;
            }
            if was.el(first) == El::O && sigma(&edges[0]) {
                // Water and alcohols add to a carbonyl once it is protonated, or slowly.
                let activated = path.iter().skip(1).any(|&i| was.charge(i) > 0);
                total += if activated { 0.2 } else { 1.0 };
            }
        }
    }

    for (k, &(a, b, made)) in edges.iter().enumerate() {
        if made || !sigma(&(a, b, made)) {
            continue;
        }
        // A bond between heavy atoms broken: how good the leaving group is, and what it leaves.
        let (from, leaving) = (a, b);
        let pushed_in = k > 0 && sigma(&edges[k - 1]);
        let ring = was.in_three_ring(from, leaving);
        let carried_on = k + 1 < edges.len();
        if !carried_on {
            let base_strength = is.acidity(leaving);
            let helped = k > 0 && !pushed_in && was.charge(first) <= 0 && !moves_h;
            total += match base_strength {
                _ if was.charge(leaving) > 0 => 0.0,
                _ if ring => 0.4,
                s if s < 3.5 => 0.0,
                s if s < 12.0 => 0.5,
                s if s < 18.0 && helped => 0.8,
                s if s < 18.0 => 3.5,
                s if helped && s < 25.0 => 2.5,
                _ => 5.0,
            };
            if was.el(leaving) == El::C {
                total += 1.0;
            }
        } else if was.el(leaving).is_hetero() {
            total += 0.8;
        } else if was.el(leaving) == El::C && !pushed_in {
            // A carbon that moves with its pair: a 1,2-shift.
            total += 0.5;
        }
        if pushed_in {
            // Displacement in one step.
            let at = from;
            if was.has_pi(at) {
                total += 6.0;
            }
            let carbon = was.el(at) == El::C;
            if carbon {
                total += match was.degree(at, [path[k - 1], leaving]) {
                    0 => 0.0,
                    1 => 0.3,
                    2 => 1.0,
                    _ => 3.5,
                };
                // Esters are taken apart at the acyl carbon.
                let ester = was.withdrawing(leaving, Some(at)) > 0
                    && was
                        .around(leaving)
                        .iter()
                        .any(|n| n.0 != at && was.el(n.0) == El::C);
                if was.el(leaving) == El::O && ester {
                    total += 4.0;
                }
                if step.from_pair
                    && was.el(first) == El::O
                    && was.charge(first) == 0
                    && k == 1
                    && !ring
                {
                    total += 2.0;
                }
                // Nor do acids and alcohols alkylate themselves with an alcohol, protonated or
                // not; a sulfonate leaves readily.
                if was.el(leaving) == El::O
                    && (was.charge(leaving) > 0 || is.acidity(leaving) > 3.5)
                    && was.el(path[k - 1]) == El::O
                    && !ring
                {
                    total += 6.0;
                }
            }
        }
    }
    // Making a bond to one atom while a proton moves elsewhere on the way asks for three
    // partners, except in eliminations and enolizations, where the hydrogen is on carbon.
    if moves_h && edges.iter().any(sigma) {
        // An elimination: what breaks from the hydrogen makes a π bond.
        let elimination = edges.windows(2).any(|w| {
            let ((a, b, made), next) = (w[0], w[1]);
            !made && is_h(a) && was.el(b) == El::C && !sigma(&next)
        });
        total += if elimination { 0.3 } else { 6.0 };
        if step.from_pair && is_h(path[1]) {
            // How strong a base an E2 takes.
            total += 0.05 * (16.0 - is.acidity(first)).max(0.0);
        }
    } else if let Some(k) = (1..path.len()).find(|&k| is_h(path[k]) && step.makes(k - 1)) {
        // A proton passed on by way of π bonds (an enolate made, or protonated): downhill at
        // best.
        let mut ends = [k.checked_sub(1), Some(k + 1)]
            .into_iter()
            .flatten()
            .filter_map(|j| path.get(j).copied());
        let taker = ends.clone().find(|&i| after.order(base, i, path[k]) > 0);
        let giver = ends.find(|&i| before.order(base, i, path[k]) > 0);
        let given = giver.map_or(-2.0, |i| was.acidity(i));
        let taken = taker.map_or(-2.0, |i| is.acidity(i));
        total += 0.1 * (given - taken).max(0.0);
    }
    // A hydride and a proton at once are two reagents.
    if path.iter().filter(|&&i| is_h(i)).count() > 1 {
        total += 2.0;
    }
    // Few steps change more than two bonds between heavy atoms at once.
    let twice = path[1..].contains(&first);
    let changed = edges.iter().filter(|e| sigma(e)).count();
    total += 2.5 * changed.saturating_sub(if twice { 3 } else { 2 }) as f64;
    total + 0.2 * path.len().saturating_sub(4) as f64
}
