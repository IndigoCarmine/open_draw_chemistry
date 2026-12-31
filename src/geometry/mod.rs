//! Vectors, rigid motions and neighbour search, which everything that places or measures atoms
//! shares. Nothing here knows what an atom is: a position is a plain `[f64; 3]` in ångström.

pub mod grid;
pub mod math;

pub type Vec3 = [f64; 3];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(a: Vec3, s: f64) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn norm(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

pub fn distance(a: Vec3, b: Vec3) -> f64 {
    norm(sub(a, b))
}

/// Unit vector, or `None` for one too short to have a direction or not finite. (`n < 1e-12`
/// alone is false for NaN, which would let a NaN through into the coordinates.)
pub fn unit(a: Vec3) -> Option<Vec3> {
    let n = norm(a);
    if !n.is_finite() || n < 1e-12 {
        return None;
    }
    Some(scale(a, 1.0 / n))
}

/// The mean of `points` (the origin for none).
pub fn centroid(points: &[Vec3]) -> Vec3 {
    if points.is_empty() {
        return [0.0; 3];
    }
    let sum = points.iter().fold([0.0; 3], |s, p| add(s, *p));
    scale(sum, 1.0 / points.len() as f64)
}

/// The camera as seen from the molecule: unit directions in the scene, and the scale at the
/// molecule's depth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenBasis {
    /// To the right of the screen.
    pub right: Vec3,
    /// Up the screen.
    pub up: Vec3,
    /// Out of the screen, toward the viewer.
    pub toward_viewer: Vec3,
    /// Ångström per screen point at the molecule.
    pub angstrom_per_point: f64,
}

impl ScreenBasis {
    /// The scene vector of a screen drag `delta` (points, y down), unscaled.
    pub fn drag_direction(&self, [dx, dy]: [f64; 2]) -> Vec3 {
        sub(scale(self.right, dx), scale(self.up, dy))
    }
}
