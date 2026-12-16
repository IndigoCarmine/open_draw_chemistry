//! 外力: the extra forces a push run ([`crate::push`]) puts on a 3D model on top of its force
//! field, to bend it out of shape on purpose — the minimiser then relaxes the structure under
//! both, and the user stops it when the shape suits.
//!
//! Three kinds of push act on the atoms pushed (those selected in the viewer, or for Spin and
//! Floor every atom when none are):
//!
//! - **Dryer** — every pushed atom is accelerated the same way, along `dir`, as a hair dryer
//!   would blow it: `F = m/m_C · s · dir`.
//! - **Spin** — the structure spins about an axis through `centre`: each pushed atom is thrown
//!   out at right angles to the axis, `F = m/m_C · s · r⊥` (r⊥ its offset from the axis).
//! - **Floor** — the pushed atoms fall onto a plate ([`Plate`]), a plane placed in the model's
//!   space, along its normal, and cannot go through it: the plate is a one-sided harmonic
//!   wall, `½ k (depth past it)²`.
//!
//! The force on an atom grows with its mass (`m_C` is carbon's), so the push is an
//! acceleration, the same for every atom, and the strength `s` is the force on a carbon: in
//! kcal/mol/Å for Dryer and Floor, kcal/mol/Å² (per ångström off the axis) for Spin.
//!
//! A push only bends a molecule, it does not carry it off: for Dryer and Spin each molecule's
//! push is measured from the centre of its atoms that are not pushed (or all of them, when all
//! are), so that the potential does not change when the molecule moves as a whole and its net
//! force is nil. A molecule holding a fixed atom is held by it instead. Floor needs none of
//! this, since the wall takes the push.

use super::geom::{self, Vec3};

/// Carbon's atomic mass: the atom whose push the strength gives.
pub const CARBON_MASS: f64 = 12.011;

/// The Floor wall's stiffness (kcal/mol/Å²): a pushed atom pressed against it at the
/// strongest push sinks about `MAX_STRENGTH / WALL_FORCE` Å into it.
pub const WALL_FORCE: f64 = 100.0;

/// How far a Floor plate reaches beyond the atoms it is put against (Å), as drawn.
const PLATE_MARGIN: f64 = 2.0;
/// The smallest half-side of a Floor plate as drawn (Å).
const PLATE_MIN_HALF: f64 = 3.0;

/// The strongest push of each kind: at most a few times what a bond bends under, so the
/// structure is bent, not torn apart.
pub const MAX_STRENGTH: f64 = 50.0;
pub const MAX_SPIN_STRENGTH: f64 = 20.0;
/// The weakest push the strength can be turned down to.
pub const MIN_STRENGTH: f64 = 0.1;

/// The kinds of push (see the module).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum PushKind {
    #[default]
    Dryer,
    Spin,
    Floor,
}

impl PushKind {
    pub const ALL: [PushKind; 3] = [PushKind::Dryer, PushKind::Spin, PushKind::Floor];

    /// The largest strength of this kind of push.
    pub fn max_strength(self) -> f64 {
        match self {
            PushKind::Spin => MAX_SPIN_STRENGTH,
            PushKind::Dryer | PushKind::Floor => MAX_STRENGTH,
        }
    }

    /// The strength a push of this kind starts at.
    pub fn default_strength(self) -> f64 {
        match self {
            PushKind::Spin => 2.0,
            PushKind::Dryer | PushKind::Floor => 5.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PushKind::Dryer => t!("three_d.push.dryer"),
            PushKind::Spin => t!("three_d.push.spin"),
            PushKind::Floor => t!("three_d.push.floor"),
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            PushKind::Dryer => t!("three_d.push.dryer_tip"),
            PushKind::Spin => t!("three_d.push.spin_tip"),
            PushKind::Floor => t!("three_d.push.floor_tip"),
        }
    }

    /// The name of the undoable step a push of this kind makes.
    pub fn undo_label(self) -> &'static str {
        match self {
            PushKind::Dryer => t!("three_d.push.undo_dryer"),
            PushKind::Spin => t!("three_d.push.undo_spin"),
            PushKind::Floor => t!("three_d.push.undo_floor"),
        }
    }

    /// Whether a push of this kind does anything to a model with no atom selected: Spin and
    /// Floor push every atom then, while a Dryer blowing on every atom alike only moves the
    /// molecules, which the push takes back.
    pub fn works_on_everything(self) -> bool {
        !matches!(self, PushKind::Dryer)
    }
}

/// Where a push acts, in the model's coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pull {
    /// Along `dir` (a unit vector).
    Dryer { dir: Vec3 },
    /// Out from the axis through `centre` along `axis` (a unit vector).
    Spin { centre: Vec3, axis: Vec3 },
    /// Onto `plate`, along its normal.
    Floor { plate: Plate },
}

impl Pull {
    pub fn kind(&self) -> PushKind {
        match self {
            Pull::Dryer { .. } => PushKind::Dryer,
            Pull::Spin { .. } => PushKind::Spin,
            Pull::Floor { .. } => PushKind::Floor,
        }
    }

    /// A point on the Floor wall, and its normal (pointing into the wall).
    pub fn wall(&self) -> Option<(Vec3, Vec3)> {
        match *self {
            Pull::Floor { plate } => Some((plate.point, plate.normal)),
            _ => None,
        }
    }
}

/// Floor's plate: a plane in the model's space, put against the molecule and moved or turned
/// from there by hand, which the pushed atoms fall onto and cannot pass. It does not follow
/// the camera.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plate {
    /// A point on the plane: the middle of the plate as drawn.
    pub point: Vec3,
    /// The plane's unit normal, pointing into the wall: the way the atoms fall.
    pub normal: Vec3,
    /// Half the side of the square drawn for it (Å); the wall itself is the whole plane.
    pub half_side: f64,
}

impl Plate {
    /// The plate across `normal` (a unit vector) that the atoms `atoms` at `coords` (all of
    /// them when it is empty) lie against: it touches the one furthest along `normal`, and is
    /// drawn under the middle of them.
    pub fn touching(coords: &[Vec3], atoms: &[usize], normal: Vec3) -> Plate {
        let normal = geom::unit(normal).unwrap_or([0.0, -1.0, 0.0]);
        let (centre, reach) = spread(coords, atoms);
        let listed: Vec<Vec3> = if atoms.is_empty() {
            coords.to_vec()
        } else {
            atoms
                .iter()
                .filter_map(|&i| coords.get(i).copied())
                .collect()
        };
        let depth = listed
            .iter()
            .map(|&p| geom::dot(geom::sub(p, centre), normal))
            .fold(0.0, f64::max);
        Plate {
            point: geom::add(centre, geom::scale(normal, depth)),
            normal,
            half_side: (reach + PLATE_MARGIN).max(PLATE_MIN_HALF),
        }
    }

    /// The same plate put back against the atoms `atoms` at `coords`, keeping its slant.
    pub fn against(&self, coords: &[Vec3], atoms: &[usize]) -> Plate {
        Plate::touching(coords, atoms, self.normal)
    }

    /// The plate moved by `by` (Å).
    pub fn moved(&self, by: Vec3) -> Plate {
        Plate {
            point: geom::add(self.point, by),
            ..*self
        }
    }

    /// The plate turned about its middle by `rotation` (a rotation matrix, by rows).
    pub fn turned(&self, rotation: [Vec3; 3]) -> Plate {
        let normal = rotation.map(|row| geom::dot(row, self.normal));
        Plate {
            normal: geom::unit(normal).unwrap_or(self.normal),
            ..*self
        }
    }

    /// The corners of the square drawn for it, in order round it.
    pub fn corners(&self) -> [Vec3; 4] {
        let n = self.normal;
        // Any direction not along the normal gives the square's sides.
        let other = if n[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let u = geom::unit(geom::cross(n, other)).unwrap_or([1.0, 0.0, 0.0]);
        let v = geom::cross(n, u);
        let h = self.half_side;
        let at = |a: f64, b: f64| {
            geom::add(
                self.point,
                geom::add(geom::scale(u, a * h), geom::scale(v, b * h)),
            )
        };
        [at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)]
    }
}

/// A push: where, and how strong (see the module for the units).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    pub pull: Pull,
    pub strength: f64,
}

/// The atoms a push acts on, worked out once when it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Targets {
    /// Each atom's share of the push: its mass over carbon's when it is pushed, 0 when not.
    weight: Vec<f64>,
    /// The molecules whose push is measured from a centre that moves with them (see the
    /// module).
    groups: Vec<Group>,
    /// Each atom's group in [`Targets::groups`], if any.
    group_of: Vec<Option<usize>>,
}

/// A molecule whose push follows it.
#[derive(Debug, Clone, PartialEq)]
struct Group {
    /// The atoms its centre is of, each with its share of the centre (by mass, summing to 1).
    reference: Vec<(usize, f64)>,
    /// The pushed atoms of the molecule.
    pushed: Vec<usize>,
    /// Where the centre was when the push started.
    start: Vec3,
}

impl Targets {
    /// The push on `pushed` of a structure of atoms of `masses` at `coords`, made of the
    /// molecules `fragments`, with the atoms `fixed` held in place. With `follow`, each
    /// molecule's push follows it (Dryer and Spin); without, the push is fixed in space
    /// (Floor).
    pub fn new(
        masses: &[f64],
        coords: &[Vec3],
        pushed: &[usize],
        fragments: &[Vec<usize>],
        fixed: &[usize],
        follow: bool,
    ) -> Targets {
        let n = masses.len();
        let mut weight = vec![0.0; n];
        for &i in pushed.iter().filter(|&&i| i < n) {
            weight[i] = masses[i] / CARBON_MASS;
        }
        let mut groups = Vec::new();
        let mut group_of = vec![None; n];
        if follow {
            for fragment in fragments {
                let pushed: Vec<usize> = fragment
                    .iter()
                    .copied()
                    .filter(|&i| i < n && weight[i] > 0.0)
                    .collect();
                if pushed.is_empty() || fragment.iter().any(|i| fixed.contains(i)) {
                    continue;
                }
                let rest: Vec<usize> = fragment
                    .iter()
                    .copied()
                    .filter(|&i| i < n && weight[i] == 0.0)
                    .collect();
                let of = if rest.is_empty() {
                    pushed.clone()
                } else {
                    rest
                };
                let total: f64 = of.iter().map(|&i| masses[i]).sum();
                if total <= 0.0 {
                    continue;
                }
                let reference: Vec<(usize, f64)> =
                    of.iter().map(|&i| (i, masses[i] / total)).collect();
                let start = centre_of(&reference, coords);
                for &i in fragment.iter().filter(|&&i| i < n) {
                    group_of[i] = Some(groups.len());
                }
                groups.push(Group {
                    reference,
                    pushed,
                    start,
                });
            }
        }
        Targets {
            weight,
            groups,
            group_of,
        }
    }

    /// Whether any atom is pushed.
    pub fn is_empty(&self) -> bool {
        self.weight.iter().all(|&w| w == 0.0)
    }

    /// The push's energy (kcal/mol) at the flat coordinates `pos`, with its gradient added
    /// into `grad` when given.
    pub fn energy(&self, params: &Params, pos: &[f64], grad: Option<&mut [f64]>) -> f64 {
        let n = self.weight.len().min(pos.len() / 3);
        let at = |i: usize| -> Vec3 { [pos[3 * i], pos[3 * i + 1], pos[3 * i + 2]] };
        // How far each group's centre has moved since the start.
        let shifts: Vec<Vec3> = self
            .groups
            .iter()
            .map(|g| geom::sub(centre_of_flat(&g.reference, pos), g.start))
            .collect();
        let s = params.strength;
        let mut energy = 0.0;
        // The gradient by each pushed atom's own position, before the groups pass it on.
        let mut own = vec![[0.0; 3]; n];
        for (i, own) in own.iter_mut().enumerate() {
            let w = self.weight[i];
            if w == 0.0 {
                continue;
            }
            let r = at(i);
            let u = match self.group_of[i] {
                Some(g) => geom::sub(r, shifts[g]),
                None => r,
            };
            match params.pull {
                Pull::Dryer { dir } => {
                    energy -= s * w * geom::dot(dir, u);
                    *own = geom::scale(dir, -s * w);
                }
                Pull::Spin { centre, axis } => {
                    let perp = off_axis(geom::sub(u, centre), axis);
                    energy -= 0.5 * s * w * geom::dot(perp, perp);
                    *own = geom::scale(perp, -s * w);
                }
                Pull::Floor { plate } => {
                    let down = plate.normal;
                    energy -= s * w * geom::dot(down, u);
                    *own = geom::scale(down, -s * w);
                    if let Some((point, normal)) = params.pull.wall() {
                        let depth = geom::dot(geom::sub(u, point), normal);
                        if depth > 0.0 {
                            energy += 0.5 * WALL_FORCE * depth * depth;
                            *own = geom::add(*own, geom::scale(normal, WALL_FORCE * depth));
                        }
                    }
                }
            }
        }
        if let Some(grad) = grad {
            for (i, g) in own.iter().enumerate() {
                for k in 0..3 {
                    grad[3 * i + k] += g[k];
                }
            }
            // A group's centre carries its pushed atoms' push back onto the atoms it is of.
            for group in &self.groups {
                let total = group
                    .pushed
                    .iter()
                    .filter(|&&i| i < n)
                    .fold([0.0; 3], |sum, &i| geom::add(sum, own[i]));
                for &(j, share) in group.reference.iter().filter(|(j, _)| *j < n) {
                    for k in 0..3 {
                        grad[3 * j + k] -= share * total[k];
                    }
                }
            }
        }
        energy
    }
}

/// The share-weighted centre of `reference` at `coords`.
fn centre_of(reference: &[(usize, f64)], coords: &[Vec3]) -> Vec3 {
    reference.iter().fold([0.0; 3], |sum, &(i, share)| {
        coords
            .get(i)
            .map_or(sum, |&p| geom::add(sum, geom::scale(p, share)))
    })
}

fn centre_of_flat(reference: &[(usize, f64)], pos: &[f64]) -> Vec3 {
    reference.iter().fold([0.0; 3], |sum, &(i, share)| {
        if 3 * i + 2 < pos.len() {
            geom::add(
                sum,
                geom::scale([pos[3 * i], pos[3 * i + 1], pos[3 * i + 2]], share),
            )
        } else {
            sum
        }
    })
}

/// `v` without its part along the unit vector `axis`.
fn off_axis(v: Vec3, axis: Vec3) -> Vec3 {
    geom::sub(v, geom::scale(axis, geom::dot(v, axis)))
}

/// The centre of the atoms at `coords` listed in `atoms` (all of them when it is empty), and
/// the largest distance of one of them from it.
pub fn spread(coords: &[Vec3], atoms: &[usize]) -> (Vec3, f64) {
    let points: Vec<Vec3> = if atoms.is_empty() {
        coords.to_vec()
    } else {
        atoms
            .iter()
            .filter_map(|&i| coords.get(i).copied())
            .collect()
    };
    if points.is_empty() {
        return ([0.0; 3], 0.0);
    }
    let sum = points.iter().fold([0.0; 3], |s, &p| geom::add(s, p));
    let centre = geom::scale(sum, 1.0 / points.len() as f64);
    let reach = points
        .iter()
        .map(|&p| geom::norm(geom::sub(p, centre)))
        .fold(0.0, f64::max);
    (centre, reach)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bent chain of five atoms (C, C, O, C, H) and a separate pair (C, C).
    fn structure() -> (Vec<f64>, Vec<Vec3>, Vec<Vec<usize>>) {
        let masses = vec![12.011, 12.011, 15.999, 12.011, 1.008, 12.011, 12.011];
        let coords = vec![
            [0.0, 0.0, 0.0],
            [1.5, 0.2, -0.1],
            [2.1, 1.4, 0.3],
            [3.6, 1.5, 0.2],
            [4.0, 2.4, 0.9],
            [0.0, 4.0, 1.0],
            [1.4, 4.3, 1.2],
        ];
        (masses, coords, vec![vec![0, 1, 2, 3, 4], vec![5, 6]])
    }

    fn flat(coords: &[Vec3]) -> Vec<f64> {
        coords.iter().flatten().copied().collect()
    }

    fn pulls(coords: &[Vec3]) -> [Pull; 3] {
        let (centre, reach) = spread(coords, &[2, 3, 4]);
        [
            Pull::Dryer {
                dir: geom::unit([0.3, -1.0, 0.2]).unwrap(),
            },
            Pull::Spin {
                centre: [1.0, 1.0, 0.0],
                axis: geom::unit([0.2, 0.1, 1.0]).unwrap(),
            },
            Pull::Floor {
                // A wall through the pushed atoms, so some are pressed into it.
                plate: Plate {
                    point: geom::add(centre, [0.0, -0.3 * reach, 0.0]),
                    normal: geom::unit([0.1, -1.0, 0.0]).unwrap(),
                    half_side: 5.0,
                },
            },
        ]
    }

    fn gradient(targets: &Targets, params: &Params, pos: &[f64]) -> Vec<f64> {
        let mut grad = vec![0.0; pos.len()];
        targets.energy(params, pos, Some(&mut grad));
        grad
    }

    /// The forces are the slope of the energy, whatever the push and however the atoms have
    /// moved since it started.
    #[test]
    fn the_forces_are_the_energy_s_slope() {
        let (masses, coords, fragments) = structure();
        for pull in pulls(&coords) {
            let follow = pull.kind() != PushKind::Floor;
            let targets = Targets::new(&masses, &coords, &[2, 3, 4, 6], &fragments, &[], follow);
            let params = Params {
                pull,
                strength: 3.0,
            };
            // Somewhere else than where it started.
            let mut pos = flat(&coords);
            for (k, x) in pos.iter_mut().enumerate() {
                *x += 0.1 * ((k * 7 % 5) as f64 - 2.0);
            }
            let grad = gradient(&targets, &params, &pos);
            let h = 1e-6;
            for k in 0..pos.len() {
                let mut up = pos.clone();
                up[k] += h;
                let mut down = pos.clone();
                down[k] -= h;
                let slope = (targets.energy(&params, &up, None)
                    - targets.energy(&params, &down, None))
                    / (2.0 * h);
                assert!(
                    (slope - grad[k]).abs() < 1e-5,
                    "{pull:?} coordinate {k}: {slope} by difference, {} by gradient",
                    grad[k]
                );
            }
        }
    }

    fn net_force(grad: &[f64], atoms: &[usize]) -> Vec3 {
        atoms.iter().fold([0.0; 3], |sum, &i| {
            geom::add(sum, [grad[3 * i], grad[3 * i + 1], grad[3 * i + 2]])
        })
    }

    /// Dryer and Spin bend a molecule without pushing it as a whole, part of it pushed or all
    /// of it; a molecule holding a fixed atom is pushed, the atom holding it.
    #[test]
    fn a_molecule_is_bent_not_carried_off_unless_an_atom_holds_it() {
        let (masses, coords, fragments) = structure();
        let pos = flat(&coords);
        for pull in &pulls(&coords)[..2] {
            let params = Params {
                pull: *pull,
                strength: 4.0,
            };
            // The chain part pushed, the pair all pushed.
            let targets = Targets::new(&masses, &coords, &[3, 4, 5, 6], &fragments, &[], true);
            let grad = gradient(&targets, &params, &pos);
            for fragment in &fragments {
                let net = net_force(&grad, fragment);
                assert!(geom::norm(net) < 1e-9, "{pull:?} {fragment:?}: {net:?}");
            }
            assert!(geom::norm(net_force(&grad, &[3, 4])) > 1.0, "{pull:?}");
            // Atom 0 is fixed: the chain is pushed as a whole, its unpushed atoms not at all.
            let held = Targets::new(&masses, &coords, &[3, 4], &fragments, &[0], true);
            let grad = gradient(&held, &params, &pos);
            assert!(
                geom::norm(net_force(&grad, &fragments[0])) > 1.0,
                "{pull:?}"
            );
            assert_eq!(net_force(&grad, &[0, 1, 2]), [0.0; 3], "{pull:?}");
        }
    }

    /// A Dryer blowing on the whole of a molecule leaves it be.
    #[test]
    fn a_dryer_on_a_whole_molecule_does_nothing() {
        let (masses, coords, fragments) = structure();
        let targets = Targets::new(&masses, &coords, &[5, 6], &fragments, &[], true);
        let params = Params {
            pull: pulls(&coords)[0],
            strength: 4.0,
        };
        let grad = gradient(&targets, &params, &flat(&coords));
        assert!(grad.iter().all(|g| g.abs() < 1e-12), "{grad:?}");
    }

    /// Spin throws atoms out at right angles to its axis, the heavier and the further out
    /// the harder.
    #[test]
    fn spin_throws_atoms_out_from_the_axis() {
        let masses = [12.011, 15.999];
        let coords = [[2.0, 0.0, 5.0], [0.0, 3.0, -1.0]];
        let axis = [0.0, 0.0, 1.0];
        // Fixed in space (no molecule to follow).
        let targets = Targets::new(&masses, &coords, &[0, 1], &[], &[], false);
        let params = Params {
            pull: Pull::Spin {
                centre: [0.0; 3],
                axis,
            },
            strength: 2.0,
        };
        let grad = gradient(&targets, &params, &flat(&coords));
        let force = |i: usize| [-grad[3 * i], -grad[3 * i + 1], -grad[3 * i + 2]];
        assert!((geom::dot(force(0), axis)).abs() < 1e-12);
        assert!((force(0)[0] - 2.0 * 2.0).abs() < 1e-12, "{:?}", force(0));
        let oxygen = 15.999 / CARBON_MASS * 2.0 * 3.0;
        assert!((force(1)[1] - oxygen).abs() < 1e-12, "{:?}", force(1));
    }

    /// The Floor wall pushes back only on what has gone into it, in proportion to how far,
    /// and only on the pushed atoms; the others go through it.
    #[test]
    fn the_floor_wall_holds_only_the_pushed_atoms_that_reach_it() {
        let masses = [12.011, 12.011, 12.011];
        let pull = Pull::Floor {
            plate: Plate {
                point: [0.0, -2.0, 0.0],
                normal: [0.0, -1.0, 0.0],
                half_side: 3.0,
            },
        };
        let params = Params {
            pull,
            strength: 1.0,
        };
        // Above the wall, 0.5 Å into it, and an unpushed atom well past it.
        let coords = [[0.0, 0.0, 0.0], [1.0, -2.5, 0.0], [0.0, -4.0, 0.0]];
        let targets = Targets::new(&masses, &coords, &[0, 1], &[vec![0, 1, 2]], &[], false);
        let grad = gradient(&targets, &params, &flat(&coords));
        // The fall alone above it; the wall's 100 × 0.5 against the fall in it; nothing on
        // the unpushed atom.
        assert_eq!(&grad[0..3], &[0.0, 1.0, 0.0]);
        assert!(
            (grad[4] - (1.0 - WALL_FORCE * 0.5)).abs() < 1e-12,
            "{grad:?}"
        );
        assert_eq!(&grad[6..9], &[0.0; 3]);
    }

    /// A plate is put against the atom furthest along its normal, and moves and turns about
    /// its middle.
    #[test]
    fn a_plate_touches_the_atoms_and_is_moved_and_turned_by_hand() {
        let coords = [[0.0, 0.0, 0.0], [2.0, -1.5, 0.0], [10.0, -9.0, 0.0]];
        let plate = Plate::touching(&coords, &[0, 1], [0.0, -2.0, 0.0]);
        assert_eq!(plate.normal, [0.0, -1.0, 0.0]);
        assert_eq!(plate.point, [1.0, -1.5, 0.0]);
        assert!(plate.half_side >= PLATE_MIN_HALF);
        let moved = plate.moved([0.0, -1.0, 2.0]);
        assert_eq!(moved.point, [1.0, -2.5, 2.0]);
        // A quarter turn about z: the normal goes from -y to +x.
        let turned = moved.turned([[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]);
        assert_eq!(turned.point, moved.point);
        assert!(geom::norm(geom::sub(turned.normal, [1.0, 0.0, 0.0])) < 1e-12);
        // Put back against the same atoms, slanted as it is now: it touches atom 1 (x = 2).
        assert!((turned.against(&coords, &[0, 1]).point[0] - 2.0).abs() < 1e-12);
        // The corners lie in the plane, a square round its middle.
        for corner in turned.corners() {
            let off = geom::sub(corner, turned.point);
            assert!(geom::dot(off, turned.normal).abs() < 1e-12);
        }
    }

    #[test]
    fn spread_is_the_centre_and_the_farthest_atom() {
        let coords = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [10.0, 0.0, 0.0]];
        assert_eq!(spread(&coords, &[0, 1]), ([1.0, 0.0, 0.0], 1.0));
        let (centre, reach) = spread(&coords, &[]);
        assert_eq!(centre, [4.0, 0.0, 0.0]);
        assert_eq!(reach, 6.0);
    }
}
