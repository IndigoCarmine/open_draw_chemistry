//! Which atom of the reactants becomes which of the products: the correspondence that breaks
//! and makes the fewest bonds between heavy atoms. There can be several (either oxygen of an
//! ester may be the one that stays); the search tells them apart by the mechanisms they need.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use super::state::{El, Refusal, Species, pair};

/// The most bonds between heavy atoms a reaction may break and make.
const MAX_CHANGES: usize = 9;
/// Assignments tried for one number of changes before giving up on it.
const MAX_TRIALS: usize = 150_000;
/// Correspondences collected, and those kept for the search.
const MAX_FOUND: usize = 200;
const MAX_KEPT: usize = 10;

/// What the reactants have to become, by their atoms.
#[derive(Debug, Clone, PartialEq)]
pub struct Goal {
    /// The product's atom each heavy atom of the reactants becomes; `None` for one the drawn
    /// products leave out.
    pub product: Vec<Option<usize>>,
    /// Bond orders between heavy atoms that are in the products.
    pub bonds: HashMap<(usize, usize), u8>,
    pub charge: Vec<i8>,
    pub hydrogens: Vec<usize>,
}

impl Goal {
    pub fn order(&self, i: usize, j: usize) -> u8 {
        self.bonds.get(&pair(i, j)).copied().unwrap_or(0)
    }

    pub fn is_mapped(&self, i: usize) -> bool {
        self.product[i].is_some()
    }

    /// Whether bond `i`–`j` is the goal's concern: an atom of it is in the products.
    pub fn covers(&self, i: usize, j: usize) -> bool {
        self.is_mapped(i) || self.is_mapped(j)
    }

    /// The bonds between heavy atoms whose order has to change.
    pub fn changes(&self, base: &Species) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = base
            .bonds
            .keys()
            .chain(self.bonds.keys())
            .copied()
            .filter(|&(i, j)| j < base.heavy && self.covers(i, j))
            .filter(|&(i, j)| base.order(i, j) != self.order(i, j))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Whether atom `i` has something to change by itself: its charge or its hydrogens.
    pub fn atom_changes(&self, base: &Species, i: usize) -> bool {
        self.is_mapped(i)
            && (self.charge[i] != base.nodes[i].charge || self.hydrogens[i] != base.h_count(i))
    }
}

fn hash(value: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

/// A number for each heavy atom that tells it from those in other surroundings, after `rounds`
/// of looking one bond further. Aromatic rings count the same however their bonds are drawn.
fn environments(s: &Species, rounds: usize, detailed: bool) -> Vec<u64> {
    let mut now: Vec<u64> = (0..s.heavy)
        .map(|i| {
            let n = &s.nodes[i];
            let detail = detailed.then(|| (n.charge, s.h_count(i)));
            hash((n.el, &n.symbol, detail))
        })
        .collect();
    for _ in 0..rounds {
        now = (0..s.heavy)
            .map(|i| {
                let mut around: Vec<u64> = s.heavy_neighbors(i).map(|j| now[j]).collect();
                around.sort_unstable();
                hash((now[i], around))
            })
            .collect();
    }
    now
}

/// A name for the whole of `s`'s heavy atoms, the same for the same structures.
pub fn signature(s: &Species) -> u64 {
    let mut all: Vec<u64> = environments(s, 8, true);
    let mut orders: Vec<u64> = s
        .bonds
        .iter()
        .filter(|((_, j), _)| *j < s.heavy)
        .map(|(&(i, j), &o)| hash((all[i].min(all[j]), all[i].max(all[j]), o)))
        .collect();
    orders.sort_unstable();
    all.sort_unstable();
    hash((all, orders))
}

struct Mapper<'a> {
    r: &'a Species,
    p: &'a Species,
    /// The products' heavy atoms in the order they are assigned: each beside one before it.
    order: Vec<usize>,
    /// The reactants' atoms each product atom may be, likeliest first.
    candidates: Vec<Vec<usize>>,
    class: Vec<u64>,
    to_r: Vec<Option<usize>>,
    to_p: Vec<Option<usize>>,
    trials: usize,
    found: Vec<Vec<Option<usize>>>,
}

impl Mapper<'_> {
    /// The bonds broken and made by making product atom `p` of reactant atom `r`, among the
    /// atoms assigned already.
    fn added(&self, p: usize, r: usize) -> usize {
        let made = self
            .p
            .heavy_neighbors(p)
            .filter_map(|q| self.to_r[q])
            .filter(|&s| self.r.order(r, s) == 0)
            .count();
        let broken = self
            .r
            .heavy_neighbors(r)
            .filter_map(|s| self.to_p[s])
            .filter(|&q| self.p.order(p, q) == 0)
            .count();
        made + broken
    }

    fn assign(&mut self, depth: usize, left: usize) {
        if self.trials >= MAX_TRIALS || self.found.len() >= MAX_FOUND {
            return;
        }
        let Some(&p) = self.order.get(depth) else {
            let cut = self
                .r
                .bonds
                .keys()
                .filter(|&&(i, j)| {
                    j < self.r.heavy && (self.to_p[i].is_some() != self.to_p[j].is_some())
                })
                .count();
            if cut == left {
                self.found.push(self.to_p.clone());
            }
            return;
        };
        // An atom beside one assigned is most likely beside it in the reactants as well.
        let beside: Vec<usize> = self
            .p
            .heavy_neighbors(p)
            .filter_map(|q| self.to_r[q])
            .collect();
        let mut options: Vec<(usize, usize)> = self.candidates[p]
            .iter()
            .filter(|&&r| self.to_p[r].is_none())
            .map(|&r| (self.added(p, r), r))
            .filter(|o| o.0 <= left)
            .collect();
        options.sort_by_key(|o| o.0);
        let mut tried: HashSet<(u64, Vec<usize>)> = HashSet::new();
        for (added, r) in options {
            // Of atoms alike in kind and in where they stand, one is as good as another.
            let mut around: Vec<usize> = beside
                .iter()
                .copied()
                .filter(|&s| self.r.order(r, s) > 0)
                .collect();
            around.sort_unstable();
            if !tried.insert((self.class[r], around)) {
                continue;
            }
            self.trials += 1;
            self.to_r[p] = Some(r);
            self.to_p[r] = Some(p);
            self.assign(depth + 1, left - added);
            self.to_r[p] = None;
            self.to_p[r] = None;
        }
    }
}

/// How the orders of a product's bonds may be drawn otherwise without a change: a ring of
/// alternating double bonds the other way round. Every such ring is given the reactants' way.
fn settle_kekule(r: &Species, goal: &mut Goal) {
    loop {
        let mut diff: HashMap<usize, Vec<(usize, i8)>> = HashMap::new();
        for (i, j) in goal.changes(r) {
            let (was, is) = (r.order(i, j), goal.order(i, j));
            if was > 0 && is > 0 && was.abs_diff(is) == 1 {
                let by = is as i8 - was as i8;
                diff.entry(i).or_default().push((j, by));
                diff.entry(j).or_default().push((i, by));
            }
        }
        let mut starts: Vec<usize> = diff.keys().copied().collect();
        starts.sort_unstable();
        let Some(ring) = starts
            .into_iter()
            .find_map(|s| alternating_ring(&diff, &mut vec![s], None))
        else {
            return;
        };
        for k in 0..ring.len() {
            let (i, j) = (ring[k], ring[(k + 1) % ring.len()]);
            goal.bonds.insert(pair(i, j), r.order(i, j));
        }
    }
}

fn alternating_ring(
    diff: &HashMap<usize, Vec<(usize, i8)>>,
    path: &mut Vec<usize>,
    last: Option<(i8, i8)>,
) -> Option<Vec<usize>> {
    let here = *path.last()?;
    for &(next, by) in diff.get(&here).into_iter().flatten() {
        if last.is_some_and(|(_, l)| l == by) {
            continue;
        }
        if next == path[0] && path.len() >= 4 && last.is_some_and(|(first, _)| first != by) {
            return Some(path.clone());
        }
        if path.contains(&next) || path.len() >= 30 {
            continue;
        }
        path.push(next);
        let found = alternating_ring(diff, path, Some((last.map_or(by, |l| l.0), by)));
        if found.is_some() {
            return found;
        }
        path.pop();
    }
    None
}

/// The likeliest correspondences of the atoms of `r` with those of `p`, as goals for `r`.
pub fn goals(r: &Species, p: &Species) -> Result<Vec<Goal>, Refusal> {
    let (deep_r, deep_p) = (environments(r, 3, true), environments(p, 3, true));
    let (near_r, near_p) = (environments(r, 1, false), environments(p, 1, false));
    let class = environments(r, 10, true);
    let mut candidates = Vec::with_capacity(p.heavy);
    for q in 0..p.heavy {
        let mut c: Vec<usize> = (0..r.heavy)
            .filter(|&i| r.nodes[i].el == p.nodes[q].el)
            .filter(|&i| r.nodes[i].el != El::Inert || r.nodes[i].symbol == p.nodes[q].symbol)
            .collect();
        if c.is_empty() {
            return Err(Refusal::AtomsMissing);
        }
        c.sort_by_key(|&i| {
            (
                deep_r[i] != deep_p[q],
                near_r[i] != near_p[q],
                r.nodes[i].charge != p.nodes[q].charge,
                r.h_count(i) != p.h_count(q),
                i,
            )
        });
        candidates.push(c);
    }
    for el in candidates.iter().flatten().map(|&i| r.nodes[i].el) {
        let count = |s: &Species| (0..s.heavy).filter(|&i| s.nodes[i].el == el).count();
        if count(p) > count(r) {
            return Err(Refusal::AtomsMissing);
        }
    }

    // Start each structure from the atom with the fewest candidates that look like it.
    let mut order: Vec<usize> = Vec::with_capacity(p.heavy);
    let mut placed = vec![false; p.heavy];
    let alike = |q: usize| {
        let same = (0..r.heavy).filter(|&i| deep_r[i] == deep_p[q]).count();
        (same == 0, same, candidates[q].len(), q)
    };
    while order.len() < p.heavy {
        let next = (0..p.heavy)
            .filter(|&q| !placed[q])
            .min_by_key(|&q| {
                let beside = p.heavy_neighbors(q).filter(|&n| placed[n]).count();
                (beside == 0, usize::MAX - beside, alike(q))
            })
            .expect("an atom is left");
        placed[next] = true;
        order.push(next);
    }

    let mut mapper = Mapper {
        r,
        p,
        order,
        candidates,
        class,
        to_r: vec![None; p.heavy],
        to_p: vec![None; r.heavy],
        trials: 0,
        found: Vec::new(),
    };
    for changes in 0..=MAX_CHANGES {
        mapper.trials = 0;
        mapper.assign(0, changes);
        if !mapper.found.is_empty() {
            break;
        }
    }
    if mapper.found.is_empty() {
        return Err(Refusal::NotFound);
    }

    let mut goals: Vec<(usize, Goal)> = Vec::new();
    let mut seen = HashSet::new();
    for to_p in &mapper.found {
        let mut goal = Goal {
            product: to_p.clone(),
            bonds: HashMap::new(),
            charge: vec![0; r.heavy],
            hydrogens: vec![0; r.heavy],
        };
        for i in 0..r.heavy {
            let Some(q) = to_p[i] else { continue };
            goal.charge[i] = p.nodes[q].charge;
            goal.hydrogens[i] = p.h_count(q);
            for (j, other) in to_p.iter().enumerate().skip(i + 1) {
                if let Some(o) = other.map(|s| p.order(q, s)).filter(|&o| o > 0) {
                    goal.bonds.insert((i, j), o);
                }
            }
        }
        settle_kekule(r, &mut goal);
        let changes = goal.changes(r);
        // The same change at atoms alike is the same reaction.
        let mut kinds: Vec<_> = changes
            .iter()
            .map(|&(i, j)| {
                let (a, b) = (mapper.class[i], mapper.class[j]);
                (a.min(b), a.max(b), r.order(i, j), goal.order(i, j))
            })
            .collect();
        kinds.sort_unstable();
        let atoms: Vec<usize> = (0..r.heavy).filter(|&i| goal.atom_changes(r, i)).collect();
        let mut changed: Vec<_> = atoms
            .iter()
            .map(|&i| (mapper.class[i], goal.charge[i], goal.hydrogens[i]))
            .collect();
        changed.sort_unstable();
        if seen.insert((kinds, changed)) {
            goals.push((2 * changes.len() + atoms.len(), goal));
        }
    }
    goals.sort_by_key(|g| g.0);
    goals.truncate(MAX_KEPT);
    Ok(goals.into_iter().map(|g| g.1).collect())
}
