//! A cell list: which points are near a point, in time proportional to how many are, in the
//! open or in a periodic box.
//!
//! The bins are at least as wide as the distance searched, so every partner of a point lies in
//! its own bin or one of the 26 around it. In a periodic box they are laid out in fractional
//! coordinates and the search wraps around, adding the lattice translation it crossed, so the
//! images found are exact even in a skewed (triclinic) cell.

use super::math::{self, Mat3, Vec3};

/// A periodic box: the three lattice vectors (ångström). The crystal builder's unit cell
/// gives them; every atom then repeats at every lattice translation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Periodic {
    /// Lattice vectors as the columns: a point at fractional `f` is `lattice · f`.
    lattice: Mat3,
    inverse: Mat3,
}

impl Periodic {
    /// The box spanned by `a`, `b` and `c`, or `None` when they span no volume.
    pub fn new([a, b, c]: [Vec3; 3]) -> Option<Self> {
        let lattice = math::transpose(&[a, b, c]);
        let volume = math::dot(a, math::cross(b, c));
        if volume.abs() < 1e-9 {
            return None;
        }
        // The inverse's rows are the reciprocal vectors (b×c, c×a, a×b) / V.
        let inverse = [
            math::scale(math::cross(b, c), 1.0 / volume),
            math::scale(math::cross(c, a), 1.0 / volume),
            math::scale(math::cross(a, b), 1.0 / volume),
        ];
        Some(Self { lattice, inverse })
    }

    fn vectors(&self) -> [Vec3; 3] {
        math::transpose(&self.lattice)
    }

    pub(crate) fn fractional(&self, p: Vec3) -> Vec3 {
        math::mat_vec(&self.inverse, p)
    }

    pub(crate) fn cartesian(&self, f: Vec3) -> Vec3 {
        math::mat_vec(&self.lattice, f)
    }

    /// The distance between the opposite faces along each axis.
    fn widths(&self) -> Vec3 {
        let [a, b, c] = self.vectors();
        let volume = math::dot(a, math::cross(b, c)).abs();
        [
            volume / math::norm(math::cross(b, c)),
            volume / math::norm(math::cross(c, a)),
            volume / math::norm(math::cross(a, b)),
        ]
    }
}

/// How positions map onto the grid.
#[derive(Debug, Clone, Copy)]
enum Frame {
    /// The bounding box of the atoms, no wrapping.
    Open {
        min: Vec3,
        size: Vec3,
    },
    Periodic(Periodic),
}

/// A cell list: atoms sorted into bins at least `cutoff` wide.
pub struct Grid {
    frame: Frame,
    bins: [usize; 3],
    /// How many bins either way the search must look along each axis.
    reach: [i64; 3],
    /// The atoms of bin `k` are `order[start[k]..start[k + 1]]`.
    start: Vec<usize>,
    order: Vec<usize>,
    /// Each atom's position, moved into the box in a periodic frame.
    pub(crate) wrapped: Vec<Vec3>,
    /// The lattice translation (in cells) each atom was moved back by when wrapped.
    pub(crate) moved_by: Vec<[i64; 3]>,
    pub(crate) bin_of: Vec<[i64; 3]>,
}

impl Grid {
    /// The grid of `positions` for neighbours within `cutoff`, in an optional periodic box.
    pub fn new(positions: &[Vec3], cutoff: f64, periodic: Option<&Periodic>) -> Self {
        let cutoff = cutoff.max(1e-6);
        let (frame, widths) = match periodic {
            Some(box_) => (Frame::Periodic(*box_), box_.widths()),
            None => {
                let mut min = [f64::INFINITY; 3];
                let mut max = [f64::NEG_INFINITY; 3];
                for p in positions {
                    for k in 0..3 {
                        min[k] = min[k].min(p[k]);
                        max[k] = max[k].max(p[k]);
                    }
                }
                if positions.is_empty() {
                    (min, max) = ([0.0; 3], [0.0; 3]);
                }
                let size = [
                    (max[0] - min[0]).max(1e-9),
                    (max[1] - min[1]).max(1e-9),
                    (max[2] - min[2]).max(1e-9),
                ];
                (Frame::Open { min, size }, size)
            }
        };
        // Bins no narrower than the cutoff, and not many more of them than atoms (a sparse
        // assembly in a large box would otherwise allocate a huge, empty grid).
        let mut bins = widths.map(|w| ((w / cutoff).floor() as usize).clamp(1, 1 << 20));
        let cap = (2 * positions.len()).max(8);
        while bins.iter().product::<usize>() > cap {
            let k = (0..3).max_by_key(|&k| bins[k]).expect("three axes");
            bins[k] = (bins[k] / 2).max(1);
        }
        let reach: [i64; 3] = std::array::from_fn(|k| match frame {
            Frame::Open { .. } => 1,
            // A box narrower than the cutoff needs images further than one bin away.
            Frame::Periodic(_) => ((cutoff * bins[k] as f64 / widths[k]).ceil() as i64).max(1),
        });

        let mut wrapped = Vec::with_capacity(positions.len());
        let mut bin_of = Vec::with_capacity(positions.len());
        let mut moved_by = Vec::with_capacity(positions.len());
        for &p in positions {
            let (fraction, moved) = match &frame {
                Frame::Open { min, size } => {
                    (std::array::from_fn(|k| (p[k] - min[k]) / size[k]), p)
                }
                Frame::Periodic(box_) => {
                    let f = box_.fractional(p);
                    let cell = f.map(f64::floor);
                    moved_by.push(cell.map(|x| x as i64));
                    let f = math::sub(f, cell);
                    (f, math::sub(p, box_.cartesian(cell)))
                }
            };
            moved_by.resize(wrapped.len() + 1, [0; 3]);
            let fraction: Vec3 = fraction;
            wrapped.push(moved);
            bin_of.push(std::array::from_fn(|k| {
                ((fraction[k] * bins[k] as f64).floor() as i64).clamp(0, bins[k] as i64 - 1)
            }));
        }
        let index =
            |b: [i64; 3]| (b[0] as usize * bins[1] + b[1] as usize) * bins[2] + b[2] as usize;
        let total = bins.iter().product::<usize>();
        let mut start = vec![0usize; total + 1];
        for b in &bin_of {
            start[index(*b) + 1] += 1;
        }
        for k in 0..total {
            start[k + 1] += start[k];
        }
        let mut fill = start.clone();
        let mut order = vec![0usize; positions.len()];
        for (i, b) in bin_of.iter().enumerate() {
            let k = index(*b);
            order[fill[k]] = i;
            fill[k] += 1;
        }
        Self {
            frame,
            bins,
            reach,
            start,
            order,
            wrapped,
            moved_by,
            bin_of,
        }
    }

    /// Every atom in the bins around `bin`, with the lattice translation to add to its
    /// (wrapped) position — zero outside a periodic box — and that translation in cells.
    pub(crate) fn visit(&self, bin: [i64; 3], mut f: impl FnMut(usize, Vec3, [i64; 3])) {
        let bins = self.bins.map(|b| b as i64);
        let [rx, ry, rz] = self.reach;
        for dx in -rx..=rx {
            for dy in -ry..=ry {
                for dz in -rz..=rz {
                    let at = [bin[0] + dx, bin[1] + dy, bin[2] + dz];
                    let mut cells = [0i64; 3];
                    let shift = match &self.frame {
                        Frame::Open { .. } => {
                            if (0..3).any(|k| at[k] < 0 || at[k] >= bins[k]) {
                                continue;
                            }
                            [0.0; 3]
                        }
                        Frame::Periodic(box_) => {
                            cells = std::array::from_fn(|k| at[k].div_euclid(bins[k]));
                            if cells == [0; 3] {
                                [0.0; 3]
                            } else {
                                box_.cartesian(cells.map(|x| x as f64))
                            }
                        }
                    };
                    let b: [i64; 3] = std::array::from_fn(|k| at[k].rem_euclid(bins[k]));
                    let k = (b[0] as usize * self.bins[1] + b[1] as usize) * self.bins[2]
                        + b[2] as usize;
                    for &j in &self.order[self.start[k]..self.start[k + 1]] {
                        f(j, shift, cells);
                    }
                }
            }
        }
    }

    /// Whether any atom of the grid is closer to `p` than `within(atom)`, which must not exceed
    /// the grid's cutoff.
    pub fn any_near(&self, p: Vec3, mut within: impl FnMut(usize) -> f64) -> bool {
        let (p, bin) = self.locate(p);
        let mut found = false;
        self.visit(bin, |j, shift, _| {
            if !found {
                let r = within(j);
                found = squared(math::sub(math::add(self.wrapped[j], shift), p)) < r * r;
            }
        });
        found
    }

    /// Every atom of the grid within `r` (which must not exceed the grid's cutoff) of any point
    /// `p`: its index and the vector from `p` to it. In a periodic box an atom comes once for
    /// each of its images within reach, the vector pointing at that image.
    pub fn for_each_within(&self, p: Vec3, r: f64, mut f: impl FnMut(usize, Vec3)) {
        let (moved, bin) = self.locate(p);
        self.visit(bin, |j, shift, _| {
            let d = math::sub(math::add(self.wrapped[j], shift), moved);
            if squared(d) <= r * r {
                f(j, d);
            }
        });
    }

    /// The bin of any point (clamped to the grid outside an open frame), and the point moved
    /// into the box in a periodic one.
    fn locate(&self, p: Vec3) -> (Vec3, [i64; 3]) {
        let (fraction, moved): (Vec3, Vec3) = match &self.frame {
            Frame::Open { min, size } => (std::array::from_fn(|k| (p[k] - min[k]) / size[k]), p),
            Frame::Periodic(box_) => {
                let f = box_.fractional(p);
                let cell = f.map(f64::floor);
                (math::sub(f, cell), math::sub(p, box_.cartesian(cell)))
            }
        };
        let bin = std::array::from_fn(|k| {
            let b = (fraction[k] * self.bins[k] as f64).floor();
            (b.clamp(0.0, self.bins[k] as f64 - 1.0)) as i64
        });
        (moved, bin)
    }
}

pub(crate) fn squared(v: Vec3) -> f64 {
    math::dot(v, v)
}
