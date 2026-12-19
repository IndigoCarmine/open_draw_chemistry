//! A dimer's geometry: a frame fixed to molecule A, and molecule B's pose in it — how high it
//! sits over A's plane, how far it is slipped along A's two in-plane axes, and how far it is
//! turned about A's normal. The search lists them, and a parameter scan steps them
//! ([`crate::scan::Param::Dimer`]).
//!
//! A molecule's frame is its heavy atoms' principal axes (all its atoms when it has fewer than
//! three heavy ones): x the axis of the largest spread, the normal that of the smallest, y
//! completing a right-handed frame. An axis has no sign of its own, so each is pointed towards
//! the first of the molecule's atoms (in atom order) that lies clearly off the plane through
//! the centre normal to it: the frame of one molecule does not flip as its geometry relaxes a
//! little, and two copies of one molecule get frames that correspond.

use crate::assembly::math::{Mat3, axis_angle, mat_mul, mat_vec, transpose};
use crate::three_d::geom::{self, Vec3};

/// An atom closer than this (Å) to the plane normal to an axis does not decide its sign.
const SIGN_MARGIN: f64 = 0.05;

/// A molecule's frame: its centre and its x, y and normal axes (unit, right-handed).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub origin: Vec3,
    /// x, y, normal.
    pub axes: [Vec3; 3],
}

impl Frame {
    /// The frame of the atoms `atoms` of `coords` (see the module).
    pub fn of(coords: &[Vec3], atoms: &[usize], heavy: &[bool]) -> Frame {
        let mut chosen: Vec<Vec3> = atoms
            .iter()
            .filter(|&&i| heavy.get(i).copied().unwrap_or(true))
            .map(|&i| coords[i])
            .collect();
        if chosen.len() < 3 {
            chosen = atoms.iter().map(|&i| coords[i]).collect();
        }
        let origin = centroid(&chosen);
        let mut cov = [[0.0; 3]; 3];
        for p in &chosen {
            let d = geom::sub(*p, origin);
            for i in 0..3 {
                for j in 0..3 {
                    cov[i][j] += d[i] * d[j];
                }
            }
        }
        let (values, vectors) = symmetric_eigen3(cov);
        let mut order = [0, 1, 2];
        order.sort_by(|&a, &b| values[b].total_cmp(&values[a]));
        let column = |k: usize| -> Vec3 { [vectors[0][k], vectors[1][k], vectors[2][k]] };
        let signed = |axis: Vec3| -> Vec3 {
            let decided = chosen
                .iter()
                .map(|&p| geom::dot(geom::sub(p, origin), axis))
                .find(|d| d.abs() > SIGN_MARGIN);
            if decided.is_some_and(|d| d < 0.0) {
                geom::scale(axis, -1.0)
            } else {
                axis
            }
        };
        let x = signed(column(order[0]));
        let y = signed(column(order[1]));
        let normal = geom::unit(geom::cross(x, y)).unwrap_or([0.0, 0.0, 1.0]);
        // y again from the normal and x, so the frame is exactly orthonormal.
        let y = geom::cross(normal, x);
        Frame {
            origin,
            axes: [x, y, normal],
        }
    }

    /// How far the atoms `atoms` of `coords` spread along the frame's x, y and normal axes:
    /// the variances, largest first. An axis is defined only when its variance stands apart
    /// from the others (see [`Frame::defined`]).
    pub fn spread(coords: &[Vec3], atoms: &[usize], heavy: &[bool]) -> [f64; 3] {
        let mut chosen: Vec<Vec3> = atoms
            .iter()
            .filter(|&&i| heavy.get(i).copied().unwrap_or(true))
            .map(|&i| coords[i])
            .collect();
        if chosen.len() < 3 {
            chosen = atoms.iter().map(|&i| coords[i]).collect();
        }
        let origin = centroid(&chosen);
        let mut cov = [[0.0; 3]; 3];
        for p in &chosen {
            let d = geom::sub(*p, origin);
            for i in 0..3 {
                for j in 0..3 {
                    cov[i][j] += d[i] * d[j] / chosen.len().max(1) as f64;
                }
            }
        }
        let (mut values, _) = symmetric_eigen3(cov);
        values.sort_by(|a, b| b.total_cmp(a));
        values
    }

    /// Which of a frame's axes mean something for atoms spread as `spread` ([`Frame::spread`]):
    /// `[in-plane x and y, normal]`. The normal needs the plane to stand out from the third
    /// direction (not a sphere or a line); x needs the two in-plane spreads to differ (not a
    /// ring as round as benzene's).
    pub fn defined(spread: [f64; 3]) -> [bool; 2] {
        let [l1, l2, l3] = spread;
        let apart = |a: f64, b: f64| a - b > 0.15 * l1.max(1e-9);
        [
            apart(l1, l2),
            apart(l2, l3) || (l3 < 0.02 * l1.max(1e-9) && l2 > 0.02 * l1),
        ]
    }

    /// `p` in this frame's coordinates.
    pub fn local(&self, p: Vec3) -> Vec3 {
        let d = geom::sub(p, self.origin);
        self.axes.map(|a| geom::dot(d, a))
    }
}

/// Molecule B's pose in molecule A's frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// The height of B's centre over A's plane (Å, signed along A's normal).
    pub distance: f64,
    /// B's centre slipped along A's x and y axes (Å).
    pub slip: [f64; 2],
    /// B's x axis turned from A's about A's normal (degrees, in (−180°, 180°]).
    pub twist: f64,
    /// The angle between the two planes (degrees, 0–90°).
    pub tilt: f64,
    /// The distance between the two centres (Å).
    pub centres: f64,
}

/// Which atoms are which molecule of a dimer, and which are heavy. Serialised as a scan of
/// the dimer's coordinates saves it (see [`crate::scan::Param::Dimer`]).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Parts {
    pub a: Vec<usize>,
    pub b: Vec<usize>,
    pub heavy: Vec<bool>,
}

/// B's frame in A's: its rotation (the columns B's axes in A's frame) and its origin there.
pub type Relative = (Mat3, Vec3);

impl Frame {
    /// The rotation whose columns are the axes.
    fn matrix(&self) -> Mat3 {
        let [x, y, n] = self.axes;
        [[x[0], y[0], n[0]], [x[1], y[1], n[1]], [x[2], y[2], n[2]]]
    }
}

impl Parts {
    /// The parts of a model of `atoms` atoms whose molecules are `a` and `b`, `heavy` telling
    /// which of its atoms are not hydrogens.
    pub fn new(a: Vec<usize>, b: Vec<usize>, heavy: Vec<bool>) -> Self {
        Self { a, b, heavy }
    }

    /// Whether the parts name atoms of a structure of `atoms` atoms, each at most once.
    pub fn fits(&self, atoms: usize) -> bool {
        let mut seen = vec![false; atoms];
        self.heavy.len() == atoms
            && !self.a.is_empty()
            && !self.b.is_empty()
            && self
                .a
                .iter()
                .chain(&self.b)
                .all(|&i| i < atoms && !std::mem::replace(&mut seen[i], true))
    }

    /// B's frame in A's at `coords`.
    pub fn relative(&self, coords: &[Vec3]) -> Relative {
        let (fa, fb) = self.frames(coords);
        let ra = transpose(&fa.matrix());
        (mat_mul(&ra, &fb.matrix()), fa.local(fb.origin))
    }

    /// Move B rigidly so that its frame in A's is `relative` again, whatever shapes A and B
    /// have taken: the pose a relaxed scan holds while the molecules relax.
    pub fn hold(&self, coords: &mut [Vec3], relative: &Relative) {
        if coords.len() != self.heavy.len() {
            return;
        }
        let (fa, fb) = self.frames(coords);
        let a = fa.matrix();
        let want = mat_mul(&a, &relative.0);
        let origin = geom::add(fa.origin, mat_vec(&a, relative.1));
        let turn = mat_mul(&want, &transpose(&fb.matrix()));
        for &i in &self.b {
            coords[i] = geom::add(origin, mat_vec(&turn, geom::sub(coords[i], fb.origin)));
        }
    }

    pub fn frames(&self, coords: &[Vec3]) -> (Frame, Frame) {
        (
            Frame::of(coords, &self.a, &self.heavy),
            Frame::of(coords, &self.b, &self.heavy),
        )
    }

    /// B's pose in A's frame at `coords`.
    pub fn pose(&self, coords: &[Vec3]) -> Pose {
        let (fa, fb) = self.frames(coords);
        let local = fa.local(fb.origin);
        let [nx, ny, nz] = fa.axes;
        // B's x axis as seen down A's normal.
        let bx = fb.axes[0];
        let twist = geom::dot(bx, ny).atan2(geom::dot(bx, nx)).to_degrees();
        let cos_tilt = geom::dot(fb.axes[2], nz).abs().min(1.0);
        Pose {
            distance: local[2],
            slip: [local[0], local[1]],
            twist: geom::wrap_degrees(twist),
            tilt: cos_tilt.acos().to_degrees(),
            centres: geom::distance(fa.origin, fb.origin),
        }
    }

    /// `coords` with B moved rigidly by `delta` (Å).
    pub fn shifted(&self, coords: &[Vec3], delta: Vec3) -> Vec<Vec3> {
        let mut out = coords.to_vec();
        for &i in &self.b {
            out[i] = geom::add(out[i], delta);
        }
        out
    }

    /// `coords` with B turned rigidly by `rot` about `centre`.
    pub fn turned(&self, coords: &[Vec3], rot: &Mat3, centre: Vec3) -> Vec<Vec3> {
        let mut out = coords.to_vec();
        for &i in &self.b {
            out[i] = geom::add(centre, mat_vec(rot, geom::sub(out[i], centre)));
        }
        out
    }

    /// `coords` with B's centre at height `value` over A's plane, A where it is.
    pub fn with_distance(&self, coords: &[Vec3], value: f64) -> Vec<Vec3> {
        self.with_local(coords, 2, value)
    }

    /// `coords` with B's centre slipped to `value` along A's x (`axis` 0) or y (1).
    pub fn with_slip(&self, coords: &[Vec3], axis: usize, value: f64) -> Vec<Vec3> {
        self.with_local(coords, axis.min(1), value)
    }

    fn with_local(&self, coords: &[Vec3], k: usize, value: f64) -> Vec<Vec3> {
        let (fa, fb) = self.frames(coords);
        let now = fa.local(fb.origin)[k];
        self.shifted(coords, geom::scale(fa.axes[k], value - now))
    }

    /// `coords` with B turned about A's normal (through B's centre) to the twist `value`.
    pub fn with_twist(&self, coords: &[Vec3], value: f64) -> Vec<Vec3> {
        let (fa, fb) = self.frames(coords);
        let now = self.pose(coords).twist;
        let rot = axis_angle(fa.axes[2], geom::wrap_degrees(value - now));
        self.turned(coords, &rot, fb.origin)
    }
}

pub fn centroid(points: &[Vec3]) -> Vec3 {
    if points.is_empty() {
        return [0.0; 3];
    }
    let n = points.len() as f64;
    let s = points.iter().fold([0.0; 3], |s, p| geom::add(s, *p));
    geom::scale(s, 1.0 / n)
}

/// The eigenvalues of the symmetric `a` and its eigenvectors (the columns), by cyclic Jacobi
/// rotations.
fn symmetric_eigen3(mut a: [[f64; 3]; 3]) -> ([f64; 3], [[f64; 3]; 3]) {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..50 {
        let off = a[0][1].powi(2) + a[0][2].powi(2) + a[1][2].powi(2);
        if off < 1e-24 {
            break;
        }
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if a[p][q].abs() < 1e-300 {
                continue;
            }
            let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
            let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
            let t = if theta == 0.0 { 1.0 } else { t };
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for row in &mut a {
                let (akp, akq) = (row[p], row[q]);
                row[p] = c * akp - s * akq;
                row[q] = s * akp + c * akq;
            }
            let (rp, rq) = (a[p], a[q]);
            for k in 0..3 {
                a[p][k] = c * rp[k] - s * rq[k];
                a[q][k] = s * rp[k] + c * rq[k];
            }
            for row in &mut v {
                let (vp, vq) = (row[p], row[q]);
                row[p] = c * vp - s * vq;
                row[q] = s * vp + c * vq;
            }
        }
    }
    ([a[0][0], a[1][1], a[2][2]], v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembly::math::euler_xyz;

    /// A benzene-like hexagon of carbons in the xy plane, radius 1.4 Å, centred at `c`, turned
    /// by `rot`.
    fn ring(c: Vec3, rot: &Mat3) -> Vec<Vec3> {
        (0..6)
            .map(|k| {
                let t = (k as f64 * 60.0 + 10.0).to_radians();
                geom::add(c, mat_vec(rot, [1.4 * t.cos(), 1.1 * t.sin(), 0.0]))
            })
            .collect()
    }

    fn dimer(c: Vec3, rot: &Mat3) -> (Parts, Vec<Vec3>) {
        let id = euler_xyz([0.0; 3]);
        let mut coords = ring([0.0; 3], &id);
        coords.extend(ring(c, rot));
        let parts = Parts {
            a: (0..6).collect(),
            b: (6..12).collect(),
            heavy: vec![true; 12],
        };
        (parts, coords)
    }

    #[test]
    fn eigen_decomposes_a_symmetric_matrix() {
        let a = [[4.0, 1.0, 0.5], [1.0, 3.0, 0.2], [0.5, 0.2, 1.0]];
        let (values, v) = symmetric_eigen3(a);
        for k in 0..3 {
            let col = [v[0][k], v[1][k], v[2][k]];
            let av = mat_vec(&a, col);
            for i in 0..3 {
                assert!((av[i] - values[k] * col[i]).abs() < 1e-9);
            }
        }
    }

    /// A stack 3.5 Å over A, slipped 1.0 and −0.5 Å, twisted 30°: the pose reads it back.
    #[test]
    fn pose_reads_a_slipped_twisted_stack() {
        let (parts, coords) = dimer([1.0, -0.5, 3.5], &euler_xyz([0.0, 0.0, 30.0]));
        let pose = parts.pose(&coords);
        assert!((pose.distance - 3.5).abs() < 1e-9, "{pose:?}");
        assert!((pose.slip[0] - 1.0).abs() < 1e-9, "{pose:?}");
        assert!((pose.slip[1] + 0.5).abs() < 1e-9, "{pose:?}");
        assert!((pose.twist - 30.0).abs() < 1e-6, "{pose:?}");
        assert!(pose.tilt < 1e-6, "{pose:?}");
    }

    /// Each value written is read back, the others unchanged, and A never moves.
    #[test]
    fn values_written_are_read_back() {
        let (parts, coords) = dimer([0.4, 0.3, 3.6], &euler_xyz([5.0, -3.0, 20.0]));
        let before = parts.pose(&coords);
        let set = parts.with_distance(&coords, 4.2);
        assert!((parts.pose(&set).distance - 4.2).abs() < 1e-9);
        assert!((parts.pose(&set).slip[0] - before.slip[0]).abs() < 1e-9);
        let set = parts.with_slip(&coords, 1, -1.5);
        assert!((parts.pose(&set).slip[1] + 1.5).abs() < 1e-9);
        assert!((parts.pose(&set).distance - before.distance).abs() < 1e-9);
        let set = parts.with_twist(&coords, -75.0);
        let after = parts.pose(&set);
        assert!((after.twist + 75.0).abs() < 1e-6, "{after:?}");
        assert!((after.distance - before.distance).abs() < 1e-9);
        assert!((after.slip[0] - before.slip[0]).abs() < 1e-9);
        assert_eq!(set[..6], coords[..6], "A stays");
    }

    /// Holding B puts it back where it was relative to A, after A and B both moved.
    #[test]
    fn hold_restores_bs_pose() {
        let (parts, coords) = dimer([0.7, -0.2, 3.4], &euler_xyz([4.0, 2.0, 25.0]));
        let relative = parts.relative(&coords);
        let before = parts.pose(&coords);
        let mut moved = parts.turned(&coords, &euler_xyz([10.0, -5.0, 40.0]), [0.0; 3]);
        moved = parts.shifted(&moved, [0.5, 0.3, -0.4]);
        moved[0] = geom::add(moved[0], [0.01, 0.0, 0.0]);
        parts.hold(&mut moved, &relative);
        let after = parts.pose(&moved);
        assert!((after.distance - before.distance).abs() < 0.01, "{after:?}");
        assert!((after.slip[0] - before.slip[0]).abs() < 0.01, "{after:?}");
        assert!((after.twist - before.twist).abs() < 0.5, "{after:?}");
        assert!(parts.fits(12));
        assert!(!parts.fits(11));
    }

    /// A frame keeps its signs when the molecule moves a little.
    #[test]
    fn frame_signs_are_stable() {
        let (parts, coords) = dimer([0.0, 0.0, 3.5], &euler_xyz([0.0; 3]));
        let f = Frame::of(&coords, &parts.a, &parts.heavy);
        let mut nudged = coords.clone();
        nudged[2] = geom::add(nudged[2], [0.02, -0.01, 0.03]);
        let g = Frame::of(&nudged, &parts.a, &parts.heavy);
        for k in 0..3 {
            assert!(geom::dot(f.axes[k], g.axes[k]) > 0.99, "axis {k}");
        }
    }
}
