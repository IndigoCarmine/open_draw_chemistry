//! The electrons of the drawn structures: every atom (hydrogens too, drawn or implied) with its
//! charge, its bonds and its lone pairs, as the steps of a mechanism move them.
//!
//! [`Species`] is what was drawn. A [`State`] on the way from it to the products is only its
//! difference from that, so the search can hold many of them.

use std::collections::HashMap;

use chembuider_rs::BondOrder;
use chembuider_rs::molecule::{BondStereo, Molecule};

/// An element the mechanism search can move electrons on, or [`El::Inert`]: a metal, a label
/// that is no element, which may be there but take no part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum El {
    H,
    B,
    Al,
    C,
    N,
    O,
    F,
    Si,
    P,
    S,
    Cl,
    Br,
    I,
    Inert,
}

impl El {
    fn of(symbol: &str) -> Self {
        match symbol {
            "H" | "D" | "T" => El::H,
            "B" => El::B,
            "Al" => El::Al,
            "C" => El::C,
            "N" => El::N,
            "O" => El::O,
            "F" => El::F,
            "Si" => El::Si,
            "P" => El::P,
            "S" => El::S,
            "Cl" => El::Cl,
            "Br" => El::Br,
            "I" => El::I,
            _ => El::Inert,
        }
    }

    /// Valence electrons of the neutral atom.
    pub fn valence_electrons(self) -> i16 {
        match self {
            El::Inert => 0,
            El::H => 1,
            El::B | El::Al => 3,
            El::C | El::Si => 4,
            El::N | El::P => 5,
            El::O | El::S => 6,
            El::F | El::Cl | El::Br | El::I => 7,
        }
    }

    /// The electrons its shell holds at most in what the search makes.
    fn shell(self) -> i16 {
        match self {
            El::Inert => 0,
            El::H => 2,
            El::S => 12,
            El::P => 10,
            _ => 8,
        }
    }

    pub fn is_halogen(self) -> bool {
        matches!(self, El::F | El::Cl | El::Br | El::I)
    }

    /// Neither carbon nor hydrogen, and with lone pairs as a rule.
    pub fn is_hetero(self) -> bool {
        self.is_halogen() || matches!(self, El::N | El::O | El::P | El::S)
    }

    /// The hydrogens a drawn atom has without their being drawn: what fills the valence of the
    /// element it is isoelectronic with, as the editor counts them.
    fn implied_valence(self, charge: i16) -> i16 {
        if matches!(self, El::Inert | El::Al) {
            return 0;
        }
        let e = self.valence_electrons() - charge;
        let shell = if self == El::H { 2 } else { 8 };
        e.min(shell - e).max(0)
    }
}

/// One atom of [`Species`].
#[derive(Debug, Clone)]
pub struct Node {
    pub el: El,
    /// The element or label as drawn (two inert atoms are the same only with the same label).
    pub symbol: String,
    pub charge: i8,
    /// The atom in the drawing; `None` for a hydrogen the drawing only implies, or a proton
    /// the search has added.
    pub id: Option<u32>,
    pub pos: [f32; 2],
}

/// Drawn structures, as electrons. Heavy atoms come first, then the hydrogens.
#[derive(Debug, Clone, Default)]
pub struct Species {
    pub nodes: Vec<Node>,
    pub heavy: usize,
    /// Bond orders, by the two atoms (lower first).
    pub bonds: HashMap<(usize, usize), u8>,
    pub neighbors: Vec<Vec<usize>>,
}

/// Why no mechanism is offered for a reaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// There is no reaction arrow with structures on both sides.
    NoReaction,
    /// The reactants already have curly arrows, or the mechanism is drawn elsewhere.
    AlreadyDrawn,
    /// The products have atoms the reactants do not.
    AtomsMissing,
    /// Reactants and products are the same.
    NothingChanges,
    /// A radical, a coordination bond, or a change at a metal or at a label that is no element.
    Unsupported,
    /// More atoms than are searched.
    TooLarge,
    /// No sequence of the steps known leads to the products.
    NotFound,
}

/// The heavy atoms a side may have.
pub const MAX_HEAVY: usize = 120;

pub fn pair(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}

impl Species {
    /// The structures made of `atoms` of `mol`.
    pub fn read(mol: &Molecule, atoms: &[u32]) -> Result<Self, Refusal> {
        let mut heavy = Vec::new();
        let mut hydrogens = Vec::new();
        for &id in atoms {
            let Some(a) = mol.atom_by_id(id) else {
                continue;
            };
            if El::of(&a.element) == El::H {
                hydrogens.push(a);
            } else {
                heavy.push(a);
            }
        }
        if heavy.len() > MAX_HEAVY {
            return Err(Refusal::TooLarge);
        }
        let mut species = Species {
            heavy: heavy.len(),
            ..Default::default()
        };
        let mut index = HashMap::new();
        for a in heavy.into_iter().chain(hydrogens) {
            index.insert(a.id, species.nodes.len());
            species.push(Node {
                el: El::of(&a.element),
                symbol: a.element.clone(),
                charge: a.charge,
                id: Some(a.id),
                pos: a.pos,
            });
        }
        for b in &mol.bonds {
            let (Some(&i), Some(&j)) = (index.get(&b.begin), index.get(&b.end)) else {
                continue;
            };
            if b.stereo == BondStereo::Dative {
                return Err(Refusal::Unsupported);
            }
            species.bond(
                i,
                j,
                match b.order {
                    BondOrder::Single => 1,
                    BondOrder::Double => 2,
                    BondOrder::Triple => 3,
                    BondOrder::Quadruple => return Err(Refusal::Unsupported),
                },
            );
        }
        for i in 0..species.nodes.len() {
            let node = &species.nodes[i];
            let (el, charge, pos) = (node.el, i16::from(node.charge), node.pos);
            for _ in species.order_sum(i)..el.implied_valence(charge) {
                let h = species.push(Node {
                    el: El::H,
                    symbol: "H".to_owned(),
                    charge: 0,
                    id: None,
                    pos,
                });
                species.bond(i, h, 1);
            }
            if el != El::Inert {
                let free = el.valence_electrons() - charge - species.order_sum(i);
                if free < 0 || free % 2 != 0 {
                    return Err(Refusal::Unsupported);
                }
            }
        }
        Ok(species)
    }

    fn push(&mut self, node: Node) -> usize {
        self.nodes.push(node);
        self.neighbors.push(Vec::new());
        self.nodes.len() - 1
    }

    fn bond(&mut self, i: usize, j: usize, order: u8) {
        self.bonds.insert(pair(i, j), order);
        self.neighbors[i].push(j);
        self.neighbors[j].push(i);
    }

    fn order_sum(&self, i: usize) -> i16 {
        self.neighbors[i]
            .iter()
            .map(|&j| i16::from(self.order(i, j)))
            .sum()
    }

    /// Add a bare proton at `pos` (one the products need and the reactants do not have).
    pub fn add_proton(&mut self, pos: [f32; 2]) {
        self.push(Node {
            el: El::H,
            symbol: "H".to_owned(),
            charge: 1,
            id: None,
            pos,
        });
    }

    pub fn order(&self, i: usize, j: usize) -> u8 {
        self.bonds.get(&pair(i, j)).copied().unwrap_or(0)
    }

    pub fn is_h(&self, i: usize) -> bool {
        self.nodes[i].el == El::H
    }

    pub fn heavy_neighbors(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        self.neighbors[i]
            .iter()
            .copied()
            .filter(|&j| j < self.heavy)
    }

    /// How many hydrogens atom `i` has.
    pub fn h_count(&self, i: usize) -> usize {
        self.neighbors[i].iter().filter(|&&j| self.is_h(j)).count()
    }

    /// The connected parts, each as its atoms in order.
    pub fn components(&self) -> Vec<Vec<usize>> {
        State::default().components(self)
    }
}

/// What the steps taken so far have changed of the reactants: bond orders and charges.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct State {
    /// Differences of the bond orders, sorted by the atoms; none is zero.
    pub bonds: Vec<((usize, usize), i8)>,
    /// Differences of the charges, sorted by atom; none is zero.
    pub charges: Vec<(usize, i8)>,
}

fn add_to<K: Ord + Copy>(list: &mut Vec<(K, i8)>, key: K, by: i8) {
    match list.binary_search_by_key(&key, |e| e.0) {
        Ok(k) => {
            list[k].1 += by;
            if list[k].1 == 0 {
                list.remove(k);
            }
        }
        Err(k) => list.insert(k, (key, by)),
    }
}

impl State {
    pub fn order(&self, base: &Species, i: usize, j: usize) -> i8 {
        let key = pair(i, j);
        let by = self
            .bonds
            .binary_search_by_key(&key, |e| e.0)
            .map_or(0, |k| self.bonds[k].1);
        base.order(i, j) as i8 + by
    }

    pub fn charge(&self, base: &Species, i: usize) -> i8 {
        base.nodes[i].charge
            + self
                .charges
                .binary_search_by_key(&i, |e| e.0)
                .map_or(0, |k| self.charges[k].1)
    }

    pub fn change_order(&mut self, i: usize, j: usize, by: i8) {
        add_to(&mut self.bonds, pair(i, j), by);
    }

    pub fn change_charge(&mut self, i: usize, by: i8) {
        add_to(&mut self.charges, i, by);
    }

    /// The atoms bonded to `i`, with the bonds' orders.
    pub fn neighbors(&self, base: &Species, i: usize) -> Vec<(usize, i8)> {
        let mut out: Vec<(usize, i8)> = base.neighbors[i]
            .iter()
            .map(|&j| (j, self.order(base, i, j)))
            .filter(|n| n.1 > 0)
            .collect();
        for &((a, b), by) in &self.bonds {
            if (a == i || b == i) && base.order(a, b) == 0 && by > 0 {
                out.push((if a == i { b } else { a }, by));
            }
        }
        out.sort_unstable();
        out
    }

    pub fn order_sum(&self, base: &Species, i: usize) -> i16 {
        self.neighbors(base, i).iter().map(|n| i16::from(n.1)).sum()
    }

    /// The electrons atom `i` has to itself.
    pub fn free_electrons(&self, base: &Species, i: usize) -> i16 {
        base.nodes[i].el.valence_electrons()
            - i16::from(self.charge(base, i))
            - self.order_sum(base, i)
    }

    /// The electrons around atom `i`, its bonds' counted whole.
    pub fn electrons(&self, base: &Species, i: usize) -> i16 {
        self.free_electrons(base, i) + 2 * self.order_sum(base, i)
    }

    /// Whether atom `i` can take a pair of electrons more.
    pub fn has_room(&self, base: &Species, i: usize) -> bool {
        self.electrons(base, i) + 2 <= base.nodes[i].el.shell().min(8)
    }

    pub fn has_lone_pair(&self, base: &Species, i: usize) -> bool {
        self.free_electrons(base, i) >= 2
    }

    /// Whether what a step made of atom `i` is within its shell.
    pub fn is_sound(&self, base: &Species, i: usize) -> bool {
        let free = self.free_electrons(base, i);
        free >= 0 && self.electrons(base, i) <= base.nodes[i].el.shell()
    }

    pub fn h_count(&self, base: &Species, i: usize) -> usize {
        self.neighbors(base, i)
            .iter()
            .filter(|n| base.is_h(n.0))
            .count()
    }

    pub fn components(&self, base: &Species) -> Vec<Vec<usize>> {
        let mut seen = vec![false; base.nodes.len()];
        let mut out = Vec::new();
        for start in 0..base.nodes.len() {
            if std::mem::replace(&mut seen[start], true) {
                continue;
            }
            let mut members = vec![start];
            let mut k = 0;
            while k < members.len() {
                for (j, _) in self.neighbors(base, members[k]) {
                    if !std::mem::replace(&mut seen[j], true) {
                        members.push(j);
                    }
                }
                k += 1;
            }
            members.sort_unstable();
            out.push(members);
        }
        out
    }
}
