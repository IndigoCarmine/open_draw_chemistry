//! Reactions for the tests, written as SMILES (atoms, charges, bonds, branches, rings; no
//! aromatic letters or stereo) and drawn left and right of a reaction arrow.

use std::collections::HashMap;

use chembuider_rs::BondOrder;
use chembuider_rs::molecule::cleanup::cleanup_2d;
use chembuider_rs::molecule::{ArrowKind, Molecule};

/// One molecule, laid out.
pub(crate) fn molecule(smiles: &str) -> Molecule {
    let mut m = Molecule::default();
    let chars: Vec<char> = smiles.chars().collect();
    let mut at: Option<u32> = None;
    let mut stack = Vec::new();
    let mut order = BondOrder::Single;
    let mut rings: HashMap<char, (u32, BondOrder)> = HashMap::new();
    let mut n = 0;
    let mut k = 0;
    while k < chars.len() {
        let c = chars[k];
        k += 1;
        let (symbol, charge) = match c {
            '(' => {
                stack.push(at);
                continue;
            }
            ')' => {
                at = stack.pop().flatten();
                continue;
            }
            '=' => {
                order = BondOrder::Double;
                continue;
            }
            '#' => {
                order = BondOrder::Triple;
                continue;
            }
            '1'..='9' => {
                let here = at.unwrap();
                match rings.remove(&c) {
                    Some((other, o)) => {
                        let o = if order == BondOrder::Single { o } else { order };
                        m.add_bond(other, here, o);
                    }
                    None => {
                        rings.insert(c, (here, order));
                    }
                }
                order = BondOrder::Single;
                continue;
            }
            '[' => {
                let end = k + chars[k..].iter().position(|&c| c == ']').unwrap();
                let inner: String = chars[k..end].iter().collect();
                k = end + 1;
                // The hydrogens in brackets are those the charge implies anyway.
                let mut letters = inner.chars();
                let mut symbol = letters.next().unwrap().to_string();
                symbol.extend(letters.next().filter(|c| c.is_lowercase()));
                let charge = inner.matches('+').count() as i8 - inner.matches('-').count() as i8;
                (symbol, charge)
            }
            _ => {
                let mut s = c.to_string();
                if let Some(&l) = chars.get(k).filter(|l| l.is_lowercase()) {
                    s.push(l);
                    k += 1;
                }
                (s, 0)
            }
        };
        let id = m.add_atom(symbol, [1.3 * n as f32, 0.75 * (n % 2) as f32], charge);
        n += 1;
        if let Some(a) = at {
            m.add_bond(a, id, std::mem::replace(&mut order, BondOrder::Single));
        }
        at = Some(id);
    }
    assert!(rings.is_empty(), "{smiles}");
    if m.atoms.len() > 2 {
        cleanup_2d(&mut m);
    }
    m
}

/// `reaction` (`A.B>>C.D`) drawn, and its arrow's id.
pub fn drawn(reaction: &str) -> (Molecule, u32) {
    let (left, right) = reaction.split_once(">>").unwrap();
    let mut page = Molecule::default();
    let mut x = 0.0;
    let put = |page: &mut Molecule, side: &str, x: &mut f32| {
        for s in side.split('.').filter(|s| !s.is_empty()) {
            let m = molecule(s);
            let of = |axis: usize| m.atoms.iter().map(move |a| a.pos[axis]);
            let (x0, x1) = (
                of(0).fold(f32::INFINITY, f32::min),
                of(0).fold(f32::NEG_INFINITY, f32::max),
            );
            let (y0, y1) = (
                of(1).fold(f32::INFINITY, f32::min),
                of(1).fold(f32::NEG_INFINITY, f32::max),
            );
            page.insert(&m, [*x - x0, -(y0 + y1) / 2.0]);
            *x += x1 - x0 + 2.5;
        }
    };
    put(&mut page, left, &mut x);
    let arrow = page.add_arrow([x, 0.0], [x + 4.5, 0.0], ArrowKind::Reaction);
    x += 7.0;
    put(&mut page, right, &mut x);
    (page, arrow)
}
