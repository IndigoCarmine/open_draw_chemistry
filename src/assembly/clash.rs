//! Atoms of different molecules that come too close, found with a cell list (a spatial grid)
//! in time proportional to the number of atoms.
//!
//! A pair clashes by the same rule as the 3D view's [`geom::clashes`]: closer than
//! [`geom::clash_limit`] (a fraction of the van der Waals contact, a smaller one for a
//! hydrogen bond). Only pairs in different molecules count — inside a molecule the bonds
//! decide the distances. With a periodic box (a crystal) every periodic image counts as a
//! molecule of its own, and a pair is reported once, at its closest image.
//!
//! The grid's bins are at least as wide as the largest possible clash distance, so every
//! partner of an atom lies in its own bin or one of the 26 around it. In a periodic box the
//! bins are laid out in fractional coordinates and the search wraps around, adding the lattice
//! translation it crossed, so the images found are exact even in a skewed (triclinic) cell.

use super::build::Built;
use super::math::{self, Vec3};
use crate::geometry::grid::squared;
pub use crate::geometry::grid::{Grid, Periodic};
use crate::three_d::geom::{self, Clash, ClashKind};

/// At most this many clashing pairs are kept; past it the search stops and says so (a design
/// with everything on top of everything else would otherwise list millions).
pub const MAX_CLASHES: usize = 100_000;

/// The clashing pairs of an assembly, worst (closest relative to its limit) first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Clashes {
    pub pairs: Vec<Clash>,
    /// More than [`MAX_CLASHES`] pairs: the search stopped early, and `pairs` is only part.
    pub truncated: bool,
}

/// Each atom's clash kind in `built`, from its element and its bonded neighbours.
pub fn kinds(built: &Built) -> Vec<ClashKind> {
    let mut neighbors: Vec<Vec<usize>> = vec![Vec::new(); built.atoms.len()];
    for b in &built.bonds {
        if b.begin < neighbors.len() && b.end < neighbors.len() {
            neighbors[b.begin].push(b.end);
            neighbors[b.end].push(b.begin);
        }
    }
    built
        .atoms
        .iter()
        .zip(&neighbors)
        .map(|(atom, n)| {
            ClashKind::of(
                &atom.element,
                n.iter().map(|&j| built.atoms[j].element.as_str()),
            )
        })
        .collect()
}

/// The clashes between the molecules of `built`, in an optional periodic box.
pub fn find(built: &Built, periodic: Option<&Periodic>) -> Clashes {
    let positions: Vec<Vec3> = built.atoms.iter().map(|a| a.pos).collect();
    find_in(&positions, &kinds(built), &built.molecule_of_atom, periodic)
}

/// The periodic box of `built`: its supercell (the box of what was built), if it has one.
pub fn periodic_of(built: &Built) -> Option<Periodic> {
    built
        .cell
        .as_ref()
        .and_then(|cell| Periodic::new(cell.vectors()))
}

/// Whether `clash` was found through a periodic image: its distance is not the direct one.
pub fn through_image(built: &Built, clash: &Clash) -> bool {
    let d = math::norm(math::sub(
        built.atoms[clash.a].pos,
        built.atoms[clash.b].pos,
    ));
    (d - clash.distance).abs() > 1e-6
}

/// The largest distance at which any two of these atoms can clash.
fn cutoff(kinds: &[ClashKind]) -> f64 {
    let r = kinds.iter().map(|k| k.radius).fold(0.0, f64::max);
    geom::CLASH_FACTOR * 2.0 * r
}

/// The clashes between atoms of different `molecules` (one entry per atom).
pub fn find_in(
    positions: &[Vec3],
    kinds: &[ClashKind],
    molecules: &[usize],
    periodic: Option<&Periodic>,
) -> Clashes {
    let n = positions.len().min(kinds.len()).min(molecules.len());
    if n == 0 {
        return Clashes::default();
    }
    let grid = Grid::new(&positions[..n], cutoff(&kinds[..n]), periodic);
    let mut hits: Vec<(f64, Clash)> = Vec::new();
    let mut truncated = false;
    'atoms: for i in 0..n {
        let p = grid.wrapped[i];
        let mut stop = false;
        grid.visit(grid.bin_of[i], |j, shift, cells| {
            if j <= i || stop {
                return;
            }
            // Wrapping moved each atom by its own lattice translation: the pair is the
            // molecule with itself only when the translations cancel.
            let own = (0..3).all(|k| cells[k] + grid.moved_by[i][k] == grid.moved_by[j][k]);
            if own && molecules[i] == molecules[j] {
                return;
            }
            let q = math::add(grid.wrapped[j], shift);
            let limit = geom::clash_limit(kinds[i], kinds[j]);
            let d2 = squared(math::sub(q, p));
            if d2 < limit * limit {
                let d = d2.sqrt();
                hits.push((
                    d / limit,
                    Clash {
                        a: i,
                        b: j,
                        distance: d,
                    },
                ));
                if hits.len() > MAX_CLASHES {
                    stop = true;
                }
            }
        });
        if stop {
            truncated = true;
            break 'atoms;
        }
    }
    if periodic.is_some() {
        // A pair may clash through several images: keep the closest.
        hits.sort_by(|x, y| {
            (x.1.a, x.1.b)
                .cmp(&(y.1.a, y.1.b))
                .then(x.0.total_cmp(&y.0))
        });
        hits.dedup_by(|later, kept| (later.1.a, later.1.b) == (kept.1.a, kept.1.b));
    }
    hits.sort_by(|x, y| x.0.total_cmp(&y.0));
    hits.truncate(MAX_CLASHES);
    Clashes {
        pairs: hits.into_iter().map(|(_, c)| c).collect(),
        truncated,
    }
}

/// The same as [`find_in`] by testing every pair (and, in a box, the images up to two cells
/// away): the reference the cell list is tested against. Quadratic — for tests only.
#[doc(hidden)]
pub fn brute_force(
    positions: &[Vec3],
    kinds: &[ClashKind],
    molecules: &[usize],
    periodic: Option<&Periodic>,
) -> Vec<Clash> {
    let n = positions.len().min(kinds.len()).min(molecules.len());
    let mut shifts = vec![([0.0; 3], [0i64; 3])];
    let mut positions = positions[..n].to_vec();
    let mut moved_by = vec![[0i64; 3]; n];
    if let Some(box_) = periodic {
        // Into the box first, so two cells either way reach every close image.
        for (p, by) in positions.iter_mut().zip(&mut moved_by) {
            let cell = box_.fractional(*p).map(f64::floor);
            *by = cell.map(|x| x as i64);
            *p = math::sub(*p, box_.cartesian(cell));
        }
        shifts.clear();
        for x in -2..=2 {
            for y in -2..=2 {
                for z in -2..=2 {
                    let cells = [x, y, z];
                    shifts.push((box_.cartesian(cells.map(|x| x as f64)), cells));
                }
            }
        }
    }
    let mut out = Vec::new();
    for i in 0..n {
        for j in i + 1..n {
            let limit = geom::clash_limit(kinds[i], kinds[j]);
            let closest = shifts
                .iter()
                .filter(|(_, cells)| {
                    molecules[i] != molecules[j]
                        || (0..3).any(|k| cells[k] + moved_by[i][k] != moved_by[j][k])
                })
                .map(|(s, _)| math::distance(positions[i], math::add(positions[j], *s)))
                .fold(f64::INFINITY, f64::min);
            if closest < limit {
                out.push((
                    closest / limit,
                    Clash {
                        a: i,
                        b: j,
                        distance: closest,
                    },
                ));
            }
        }
    }
    out.sort_by(|x, y| x.0.total_cmp(&y.0));
    out.into_iter().map(|(_, c)| c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small deterministic generator (no rand dependency).
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// `molecules` molecules of three to six atoms scattered in a `size` box.
    fn random_system(
        seed: u64,
        molecules: usize,
        size: f64,
    ) -> (Vec<Vec3>, Vec<ClashKind>, Vec<usize>) {
        let mut rng = Lcg(seed);
        let elements = ["C", "H", "O", "N", "H"];
        let (mut pos, mut kinds, mut mol) = (Vec::new(), Vec::new(), Vec::new());
        for m in 0..molecules {
            let centre = [rng.next() * size, rng.next() * size, rng.next() * size];
            let atoms = 3 + (rng.next() * 4.0) as usize;
            for _ in 0..atoms {
                pos.push([
                    centre[0] + rng.next() * 2.0 - 1.0,
                    centre[1] + rng.next() * 2.0 - 1.0,
                    centre[2] + rng.next() * 2.0 - 1.0,
                ]);
                let e = elements[(rng.next() * elements.len() as f64) as usize];
                // Some hydrogens are polar, to exercise the hydrogen-bond threshold.
                let neighbor = if rng.next() < 0.5 { "O" } else { "C" };
                kinds.push(ClashKind::of(e, std::iter::once(neighbor)));
                mol.push(m);
            }
        }
        (pos, kinds, mol)
    }

    fn same(grid: &Clashes, brute: &[Clash]) {
        assert!(!grid.truncated);
        let key = |c: &Clash| (c.a, c.b);
        let mut a: Vec<_> = grid.pairs.iter().map(|c| (key(c), c.distance)).collect();
        let mut b: Vec<_> = brute.iter().map(|c| (key(c), c.distance)).collect();
        a.sort_by_key(|x| x.0);
        b.sort_by_key(|x| x.0);
        assert_eq!(a.len(), b.len(), "pair counts differ");
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.0, y.0);
            assert!((x.1 - y.1).abs() < 1e-9, "{x:?} vs {y:?}");
        }
    }

    #[test]
    fn the_cell_list_finds_what_testing_every_pair_finds() {
        for seed in 1..=6 {
            let (pos, kinds, mol) = random_system(seed, 60, 14.0);
            let grid = find_in(&pos, &kinds, &mol, None);
            let brute = brute_force(&pos, &kinds, &mol, None);
            assert!(!brute.is_empty(), "the test system should have clashes");
            same(&grid, &brute);
            // Worst first.
            assert!(grid.pairs.windows(2).all(|w| {
                let r = |c: &Clash| c.distance / geom::clash_limit(kinds[c.a], kinds[c.b]);
                r(&w[0]) <= r(&w[1]) + 1e-12
            }));
        }
    }

    #[test]
    fn the_cell_list_finds_periodic_images_in_skewed_boxes() {
        let boxes = [
            [[14.0, 0.0, 0.0], [0.0, 14.0, 0.0], [0.0, 0.0, 14.0]],
            // Triclinic, and one axis narrower than three bins.
            [[13.0, 0.0, 0.0], [4.0, 12.0, 0.0], [-3.0, 2.5, 6.0]],
        ];
        for (seed, vectors) in (10..).zip(boxes) {
            let periodic = Periodic::new(vectors).unwrap();
            let (pos, kinds, mol) = random_system(seed, 50, 14.0);
            let grid = find_in(&pos, &kinds, &mol, Some(&periodic));
            let brute = brute_force(&pos, &kinds, &mol, Some(&periodic));
            same(&grid, &brute);
            // Wrapping makes clashes across the faces: more than in the open box.
            let open = brute_force(&pos, &kinds, &mol, None);
            assert!(
                brute.len() > open.len(),
                "{} vs {}",
                brute.len(),
                open.len()
            );
        }
        assert!(Periodic::new([[1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 1.0]]).is_none());
    }

    #[test]
    fn atoms_of_one_molecule_never_clash_except_with_its_images() {
        let kinds = vec![ClashKind::of("C", std::iter::empty()); 2];
        let pos = vec![[0.0; 3], [0.5, 0.0, 0.0]];
        assert!(find_in(&pos, &kinds, &[0, 0], None).pairs.is_empty());
        assert_eq!(find_in(&pos, &kinds, &[0, 1], None).pairs.len(), 1);
        // In a 2 Å box the molecule meets its own image 1.5 Å away.
        let periodic = Periodic::new([[2.0, 0.0, 0.0], [0.0, 30.0, 0.0], [0.0, 0.0, 30.0]]);
        let found = find_in(&pos, &kinds, &[0, 0], periodic.as_ref());
        assert_eq!(found.pairs.len(), 1);
        assert!((found.pairs[0].distance - 1.5).abs() < 1e-9);
    }

    #[test]
    fn a_molecule_across_the_box_face_does_not_clash_with_itself() {
        let kinds = vec![ClashKind::of("C", std::iter::empty()); 2];
        // Straddling x = 0 of a 10 Å box: wrapping puts the two atoms 9.5 Å apart.
        let pos = vec![[-0.25, 5.0, 5.0], [0.25, 5.0, 5.0]];
        let periodic = Periodic::new([[10.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, 10.0]]);
        assert!(
            find_in(&pos, &kinds, &[0, 0], periodic.as_ref())
                .pairs
                .is_empty()
        );
        assert!(brute_force(&pos, &kinds, &[0, 0], periodic.as_ref()).is_empty());
        assert_eq!(
            find_in(&pos, &kinds, &[0, 1], periodic.as_ref())
                .pairs
                .len(),
            1
        );
    }

    #[test]
    fn a_query_finds_nearby_atoms_only() {
        let pos = vec![[0.0; 3], [10.0, 0.0, 0.0], [10.0, 10.0, 10.0]];
        let grid = Grid::new(&pos, 2.5, None);
        assert!(grid.any_near([9.0, 0.5, 0.0], |_| 2.0));
        assert!(!grid.any_near([5.0, 5.0, 5.0], |_| 2.5));
        assert!(grid.any_near([-1.0, 0.0, 0.0], |_| 1.5), "outside the box");
    }
}
