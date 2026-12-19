//! Molecule B moved as a rigid body against molecule A, which stays put: the dimer's energy as
//! a function of B's six degrees of freedom, minimised by the library's BFGS.
//!
//! B's atoms are at `centre + t + R(ω) · local` for a translation `t` and a rotation vector `ω`
//! (axis × angle). The force field gives each atom's gradient `gᵢ`; the translation's gradient
//! is their sum and the rotation's is the torque `τ = Σ (R·localᵢ) × gᵢ` taken through the left
//! Jacobian of the rotation vector, `J(ω)ᵀ τ`, so the gradient is exact at every ω and BFGS
//! sees one smooth function. The rotation vector is scaled by B's radius of gyration, so a unit
//! step of it moves B's atoms about as far as a unit step of the translation.
//!
//! The molecules' own energies do not change when B moves rigidly, so the whole force field
//! can stand for the energy between them.

use std::ops::ControlFlow;

use molecule_optimizer_rs::ff::ForceField as Field;
use molecule_optimizer_rs::optim::{self, IterationInfo, MinimizeOptions, MinimizeStatus};

use crate::assembly::math::{IDENTITY, Mat3, axis_angle, mat_vec};
use crate::three_d::geom::{self, Vec3};

use super::pose::centroid;

/// The furthest (in the scaled coordinates, about Å) one BFGS line search may move B.
const MAX_STEP: f64 = 0.5;

/// B's pose as a function of its six rigid-body coordinates.
pub struct RigidB<'a> {
    field: &'a dyn Field,
    /// Every atom's coordinates, B's as they were when this was set up.
    base: Vec<Vec3>,
    b: &'a [usize],
    centre: Vec3,
    /// B's atoms about its centre.
    local: Vec<Vec3>,
    /// B's radius of gyration (Å; 1 at least): rotation vector = scaled coordinate / radius.
    radius: f64,
}

impl<'a> RigidB<'a> {
    /// `field` of the whole dimer at `coords`, B (atoms `b`) free to move rigidly.
    pub fn new(field: &'a dyn Field, coords: &[Vec3], b: &'a [usize]) -> Self {
        let points: Vec<Vec3> = b.iter().map(|&i| coords[i]).collect();
        let centre = centroid(&points);
        let local: Vec<Vec3> = points.iter().map(|&p| geom::sub(p, centre)).collect();
        let gyration = (local.iter().map(|p| geom::dot(*p, *p)).sum::<f64>()
            / local.len().max(1) as f64)
            .sqrt();
        Self {
            field,
            base: coords.to_vec(),
            b,
            centre,
            local,
            radius: gyration.max(1.0),
        }
    }

    /// Every atom's coordinates at the six coordinates `x` (translation, scaled rotation).
    pub fn coords(&self, x: &[f64]) -> Vec<Vec3> {
        let rot = rotation(self.omega(x));
        let t = [x[0], x[1], x[2]];
        let mut out = self.base.clone();
        for (&i, &l) in self.b.iter().zip(&self.local) {
            out[i] = geom::add(geom::add(self.centre, t), mat_vec(&rot, l));
        }
        out
    }

    fn omega(&self, x: &[f64]) -> Vec3 {
        [x[3], x[4], x[5]].map(|v| v / self.radius)
    }

    /// Minimise from where B is now, for at most `steps` iterations, `stop` asked after every
    /// one. The coordinates reached and whether the minimiser converged; `None` when stopped.
    pub fn minimise(
        &self,
        steps: usize,
        stop: &dyn Fn() -> bool,
    ) -> Option<(Vec<Vec3>, f64, bool)> {
        let mut x = vec![0.0; 6];
        let options = MinimizeOptions {
            max_iters: steps.max(1),
            rdkit_grad_scaling: false,
            ..MinimizeOptions::default()
        };
        let mut watch = |_: &IterationInfo<'_>| {
            if stop() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let done = optim::minimize_with(self, &mut x, &options, false, &mut watch);
        if done.status == MinimizeStatus::Cancelled {
            return None;
        }
        Some((
            self.coords(&x),
            done.energy,
            done.status == MinimizeStatus::Converged,
        ))
    }
}

fn flat(coords: &[Vec3]) -> Vec<f64> {
    coords.iter().flatten().copied().collect()
}

impl Field for RigidB<'_> {
    fn num_points(&self) -> usize {
        2
    }

    fn energy(&self, pos: &[f64]) -> f64 {
        self.field.energy(&flat(&self.coords(pos)))
    }

    fn energy_grad(&self, pos: &[f64], grad: &mut [f64]) -> f64 {
        let coords = self.coords(pos);
        let mut g = vec![0.0; coords.len() * 3];
        let energy = self.field.energy_grad(&flat(&coords), &mut g);
        let omega = self.omega(pos);
        let rot = rotation(omega);
        let mut force = [0.0; 3];
        let mut torque = [0.0; 3];
        for (&i, &l) in self.b.iter().zip(&self.local) {
            let gi = [g[3 * i], g[3 * i + 1], g[3 * i + 2]];
            force = geom::add(force, gi);
            torque = geom::add(torque, geom::cross(mat_vec(&rot, l), gi));
        }
        let j = left_jacobian(omega);
        // Jᵀ τ, then through the scaling ω = x / radius.
        let d_omega: Vec3 = std::array::from_fn(|k| (0..3).map(|i| j[i][k] * torque[i]).sum());
        grad[..3].copy_from_slice(&force);
        for k in 0..3 {
            grad[3 + k] = d_omega[k] / self.radius;
        }
        energy
    }

    fn max_point_step(&self) -> Option<f64> {
        Some(MAX_STEP)
    }
}

/// The rotation by the rotation vector `omega`.
pub fn rotation(omega: Vec3) -> Mat3 {
    let angle = geom::norm(omega);
    if angle < 1e-15 {
        return IDENTITY;
    }
    axis_angle(omega, angle.to_degrees())
}

/// The left Jacobian of the rotation vector: `R(ω + δ) ≈ R(J(ω) δ) · R(ω)`.
fn left_jacobian(omega: Vec3) -> Mat3 {
    let theta = geom::norm(omega);
    let k = [
        [0.0, -omega[2], omega[1]],
        [omega[2], 0.0, -omega[0]],
        [-omega[1], omega[0], 0.0],
    ];
    let (a, b) = if theta < 1e-6 {
        (
            0.5 - theta * theta / 24.0,
            1.0 / 6.0 - theta * theta / 120.0,
        )
    } else {
        let t2 = theta * theta;
        (
            (1.0 - theta.cos()) / t2,
            (theta - theta.sin()) / (t2 * theta),
        )
    };
    let mut j = IDENTITY;
    for r in 0..3 {
        for c in 0..3 {
            let k2: f64 = (0..3).map(|m| k[r][m] * k[m][c]).sum();
            j[r][c] += a * k[r][c] + b * k2;
        }
    }
    j
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A toy field: harmonic springs between pairs of points (all of B to a few of A), so the
    /// gradient can be checked by finite differences.
    struct Springs {
        n: usize,
        pairs: Vec<(usize, usize, f64)>,
    }

    impl Field for Springs {
        fn num_points(&self) -> usize {
            self.n
        }
        fn energy(&self, pos: &[f64]) -> f64 {
            let mut g = vec![0.0; pos.len()];
            self.energy_grad(pos, &mut g)
        }
        fn energy_grad(&self, pos: &[f64], grad: &mut [f64]) -> f64 {
            grad.fill(0.0);
            let mut e = 0.0;
            for &(i, j, r0) in &self.pairs {
                let d: Vec3 = std::array::from_fn(|k| pos[3 * i + k] - pos[3 * j + k]);
                let r = geom::norm(d);
                e += (r - r0).powi(2);
                for k in 0..3 {
                    let f = 2.0 * (r - r0) * d[k] / r;
                    grad[3 * i + k] += f;
                    grad[3 * j + k] -= f;
                }
            }
            e
        }
    }

    fn setup() -> (Springs, Vec<Vec3>, Vec<usize>) {
        let coords = vec![
            [0.0, 0.0, 0.0],
            [1.4, 0.0, 0.0],
            [0.0, 1.3, 0.2],
            [0.3, 0.2, 3.6],
            [1.6, -0.1, 3.4],
            [0.2, 1.5, 3.9],
        ];
        let pairs = vec![
            (0, 3, 3.5),
            (1, 4, 3.4),
            (2, 5, 3.8),
            (0, 4, 3.9),
            (2, 3, 3.3),
        ];
        (Springs { n: 6, pairs }, coords, vec![3, 4, 5])
    }

    #[test]
    fn gradient_matches_finite_differences() {
        let (field, coords, b) = setup();
        let rigid = RigidB::new(&field, &coords, &b);
        let x = [0.3, -0.2, 0.1, 0.7, -0.4, 1.1];
        let mut g = [0.0; 6];
        rigid.energy_grad(&x, &mut g);
        for k in 0..6 {
            let h = 1e-6;
            let mut up = x;
            up[k] += h;
            let mut down = x;
            down[k] -= h;
            let numeric = (rigid.energy(&up) - rigid.energy(&down)) / (2.0 * h);
            assert!(
                (numeric - g[k]).abs() < 1e-5 * (1.0 + numeric.abs()),
                "coordinate {k}: {numeric} vs {}",
                g[k]
            );
        }
    }

    /// Minimising moves B as a rigid body: its own distances are kept, A stays, and the energy
    /// goes down.
    #[test]
    fn minimising_keeps_b_rigid() {
        let (field, coords, b) = setup();
        let before = field.energy(&flat(&coords));
        let rigid = RigidB::new(&field, &coords, &b);
        let (after, energy, _) = rigid.minimise(500, &|| false).expect("not stopped");
        assert!(energy < before, "{energy} vs {before}");
        assert_eq!(after[..3], coords[..3]);
        for &i in &b {
            for &j in &b {
                let was = geom::distance(coords[i], coords[j]);
                let now = geom::distance(after[i], after[j]);
                assert!((was - now).abs() < 1e-9);
            }
        }
    }
}
