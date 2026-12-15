//! 配座を保ったまま2Dへ: the model's conformation, as the 3D view shows it, written back into
//! the drawing as a structure turned in 3D.
//!
//! Each atom of the drawing the model was generated from takes its model atom's position, seen
//! through the 3D view's camera: x to the right of the screen and y down it (the drawing's y),
//! so the drawing is the model's orthographic projection as it was on screen. Its depth
//! ([`Atom::z`](chembuider_rs::molecule::Atom::z)) is along x × y, into the page in the
//! drawing's right-handed frame, so the turn from the model to the drawing is a rotation and the
//! drawing keeps the model's chirality: it can be turned on with the 3D rotation tool, or in
//! ChemDraw, which reads the depth from the saved `xyz`.
//!
//! The depth is worked out from the screen's right and up alone, not from which way the camera
//! looks: the viewer projects with a left-handed perspective (`new_perspective_lh`, camera +z
//! into the screen), so it shows a model as its mirror image, and the side nearer the viewer
//! there comes out deeper here. The drawing has the model's chirality; the picture on screen
//! was its mirror image.
//!
//! The model is scaled so its mean bond between heavy atoms is the drawing's bond length, and
//! placed where the structure was (the centroid of its atoms in the drawing). Hydrogens the
//! model added are not drawn; a hydrogen that is an atom of the drawing gets its position.
//! Wedges and hashes are left as they were.

use std::fmt;

use chembuider_rs::widget::DEFAULT_BOND_LENGTH;
use chembuider_rs::{ChemStructEditor, Molecule};

use super::{Job, Model3d};

/// The 3D view's screen directions in the model's frame (orthogonal unit vectors).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewAxes {
    pub right: [f64; 3],
    pub up: [f64; 3],
}

impl Default for ViewAxes {
    /// The model's own frame: x right, y up.
    fn default() -> Self {
        Self {
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
        }
    }
}

/// Why the conformation cannot be written into the drawing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// There is no model.
    NoModel,
    /// The model is being generated or optimised.
    Running,
    /// The model was not generated from the drawing (read from a 3D file), or its atoms have
    /// since been deleted: which drawing atom each model atom is, is not known.
    NotFromDrawing,
    /// The drawing has changed since the model was generated.
    Stale,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Refusal::NoModel => t!("three_d.to_2d.no_model"),
            Refusal::Running => t!("three_d.to_2d.running"),
            Refusal::NotFromDrawing => t!("three_d.to_2d.not_from_drawing"),
            Refusal::Stale => t!("three_d.to_2d.stale"),
        })
    }
}

/// Whether the model of `job` can be written into `drawing` now.
pub fn availability(job: &Job, drawing: &Molecule) -> Result<(), Refusal> {
    if job.is_running() {
        return Err(Refusal::Running);
    }
    if job.model().is_none() {
        return Err(Refusal::NoModel);
    }
    if job.drawing_atoms().is_none() {
        return Err(Refusal::NotFromDrawing);
    }
    if job.is_stale(drawing) {
        return Err(Refusal::Stale);
    }
    Ok(())
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The mean length (Å) of the model's bonds between heavy atoms; of all its bonds when it has
/// none such (H₂); `None` without bonds.
fn mean_bond(model: &Model3d) -> Option<f64> {
    let heavy = |i: usize| model.atoms.get(i).is_some_and(|a| a.element != "H");
    let lengths = |only_heavy: bool| -> Vec<f64> {
        model
            .bonds
            .iter()
            .filter(|b| !only_heavy || (heavy(b.begin) && heavy(b.end)))
            .filter(|b| b.begin < model.atoms.len() && b.end < model.atoms.len())
            .map(|b| model.distance(b.begin, b.end))
            .filter(|l| l.is_finite() && *l > 1e-6)
            .collect()
    };
    let mut l = lengths(true);
    if l.is_empty() {
        l = lengths(false);
    }
    (!l.is_empty()).then(|| l.iter().sum::<f64>() / l.len() as f64)
}

/// Where each drawing atom of `sources` (model index → drawing atom id) goes: its id, its new
/// position and its depth, in the drawing's units. Seen through `axes`, scaled so the model's
/// mean heavy-atom bond is `bond_length`, centred where those atoms are in `drawing`, depths
/// about 0.
pub fn placements(
    drawing: &Molecule,
    model: &Model3d,
    sources: &[Option<u32>],
    axes: &ViewAxes,
    bond_length: f32,
) -> Vec<(u32, [f32; 2], f32)> {
    // x right, y down, and z = x × y = up × right: a rotation of the model's frame.
    let depth = cross(axes.up, axes.right);
    let seen = |p: [f64; 3]| [dot(p, axes.right), -dot(p, axes.up), dot(p, depth)];
    let mapped: Vec<(u32, [f64; 2], [f64; 3])> = sources
        .iter()
        .enumerate()
        .filter_map(|(i, id)| {
            let id = (*id)?;
            let atom = drawing.atom_by_id(id)?;
            let p = model.atoms.get(i)?.pos;
            Some((
                id,
                [f64::from(atom.pos[0]), f64::from(atom.pos[1])],
                seen(p),
            ))
        })
        .collect();
    if mapped.is_empty() {
        return Vec::new();
    }
    let n = mapped.len() as f64;
    let (mut old, mut centre) = ([0.0; 2], [0.0; 3]);
    for (_, drawn, v) in &mapped {
        (0..2).for_each(|i| old[i] += drawn[i] / n);
        (0..3).for_each(|i| centre[i] += v[i] / n);
    }
    let k = mean_bond(model).map_or(1.0, |l| f64::from(bond_length) / l);
    mapped
        .into_iter()
        .map(|(id, _, v)| {
            let pos = [
                (old[0] + (v[0] - centre[0]) * k) as f32,
                (old[1] + (v[1] - centre[1]) * k) as f32,
            ];
            (id, pos, ((v[2] - centre[2]) * k) as f32)
        })
        .collect()
}

/// Write the model's conformation, seen through `axes`, into the drawing it was generated
/// from, as one undo step; the model stays the drawing's (not stale). Returns how many atoms
/// were placed.
pub fn apply(
    editor: &mut ChemStructEditor,
    job: &mut Job,
    axes: &ViewAxes,
) -> Result<usize, Refusal> {
    availability(job, &editor.molecule)?;
    let (Some(model), Some(sources)) = (job.model(), job.drawing_atoms()) else {
        return Err(Refusal::NoModel);
    };
    let placed = placements(&editor.molecule, model, sources, axes, DEFAULT_BOND_LENGTH);
    if placed.is_empty() {
        return Err(Refusal::NotFromDrawing);
    }
    // A running cleanup would write its flat layout over it.
    editor.cancel_cleanup();
    editor.push_undo();
    for &(id, pos, z) in &placed {
        if let Some(atom) = editor.molecule.atom_by_id_mut(id) {
            atom.pos = pos;
            atom.z = Some(z);
        }
    }
    job.rebase(&editor.molecule);
    Ok(placed.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three_d::{Atom3d, Bond3d, ForceField};
    use chembuider_rs::{BondOrder, Config};

    /// Generate the model of `scope` of `drawing` and wait for it.
    fn generated(drawing: &Molecule, scope: Option<Vec<u32>>) -> Job {
        let mut job = Job::default();
        job.generate_part(drawing, scope, &Config::default());
        while job.is_running() {
            if job.poll().is_none() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        assert!(job.model().is_some(), "{:?}", job.state);
        job
    }

    /// N–C–O–S–Cl with one hydrogen drawn on the carbon, and a methane apart from it.
    fn chain() -> (Molecule, Vec<u32>) {
        let mut mol = Molecule::default();
        let ids: Vec<u32> = ["N", "C", "O", "S", "Cl"]
            .iter()
            .enumerate()
            .map(|(k, e)| {
                let y = if k % 2 == 0 { 0.0 } else { -0.75 };
                mol.add_atom((*e).to_owned(), [k as f32 * 1.3, y], 0)
            })
            .collect();
        for w in ids.windows(2) {
            mol.add_bond(w[0], w[1], BondOrder::Single);
        }
        let h = mol.add_atom("H".to_owned(), [1.3, -2.25], 0);
        mol.add_bond(ids[1], h, BondOrder::Single);
        let mut all = ids;
        all.push(h);
        (mol, all)
    }

    fn length(p: [f64; 3], q: [f64; 3]) -> f64 {
        ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
    }

    /// Each drawing atom is its own model atom: the same element, and bonded as in the
    /// drawing; the hydrogens the model added come after them.
    #[test]
    fn each_drawing_atom_is_its_own_model_atom() {
        let (drawing, ids) = chain();
        let job = generated(&drawing, None);
        let (model, sources) = (job.model().unwrap(), job.drawing_atoms().unwrap());
        assert_eq!(sources, ids.iter().map(|&id| Some(id)).collect::<Vec<_>>());
        let index = |id: u32| sources.iter().position(|s| *s == Some(id)).unwrap();
        for &id in &ids {
            assert_eq!(
                model.atoms[index(id)].element,
                drawing.atom_by_id(id).unwrap().element
            );
        }
        for b in &drawing.bonds {
            let (i, j) = (index(b.begin), index(b.end));
            assert!(
                model
                    .bonds
                    .iter()
                    .any(|m| (m.begin, m.end) == (i, j) || (m.begin, m.end) == (j, i)),
                "drawing bond {}–{} is model bond {i}–{j}",
                b.begin,
                b.end
            );
        }
        assert!(model.atoms[ids.len()..].iter().all(|a| a.element == "H"));
    }

    /// An abbreviation in one molecule of several: the model is of that molecule, its atoms
    /// joined as drawn (a part's expansion once gave new atoms the ids of the part's own), and
    /// the abbreviation's atom is the one it is attached by.
    #[test]
    fn an_abbreviation_in_a_part_maps_to_its_attaching_atom() {
        let mut drawing = Molecule::default();
        let far = drawing.add_atom("N".to_owned(), [20.0, 0.0], 0);
        let c = drawing.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let ph = drawing.add_atom("Ph".to_owned(), [1.5, 0.0], 0);
        drawing.add_bond(c, ph, BondOrder::Single);
        let scope = vec![c, ph];
        let part = crate::three_d::part::scoped(&drawing, Some(&scope));
        let sources = crate::three_d::molfile::atom_sources(&part, &Config::default()).unwrap();
        assert_eq!(&sources[..2], &[Some(c), Some(ph)]);
        assert!(sources[2..].iter().all(Option::is_none));
        assert!(!sources.contains(&Some(far)));
        let job = generated(&drawing, Some(scope));
        let model = job.model().unwrap();
        assert_eq!(model.formula, "C7H8", "toluene, joined as drawn");
        assert_eq!(model.atoms[1].element, "C");
    }

    /// The bonds keep their proportions in space: each bond's length in the drawing (with the
    /// depth) is its length in the model times one scale, which makes the mean heavy-atom bond
    /// the drawing's bond length. One undo step takes it back; the model stays current; saved
    /// as CDXML, every atom has its `xyz`.
    #[test]
    fn the_conformation_is_written_into_the_drawing() {
        let (drawing, ids) = chain();
        let mut editor = ChemStructEditor::default();
        editor.molecule = drawing.clone();
        let mut job = generated(&drawing, None);
        assert_eq!(availability(&job, &editor.molecule), Ok(()));
        let axes = ViewAxes {
            right: [0.0, 0.0, -1.0],
            up: [0.0, 1.0, 0.0],
        };
        assert_eq!(apply(&mut editor, &mut job, &axes), Ok(ids.len()));
        assert_eq!(editor.undo_stack.len(), 1);
        assert!(
            !job.is_stale(&editor.molecule),
            "the model is still the drawing's"
        );

        let model = job.model().unwrap();
        let sources = job.drawing_atoms().unwrap();
        let index = |id: u32| sources.iter().position(|s| *s == Some(id)).unwrap();
        let at = |id: u32| {
            let a = editor.molecule.atom_by_id(id).unwrap();
            [
                f64::from(a.pos[0]),
                f64::from(a.pos[1]),
                f64::from(a.z.unwrap()),
            ]
        };
        let heavy: Vec<(u32, u32)> = drawing
            .bonds
            .iter()
            .filter(|b| drawing.atom_by_id(b.end).unwrap().element != "H")
            .map(|b| (b.begin, b.end))
            .collect();
        let scale = f64::from(DEFAULT_BOND_LENGTH) / mean_bond(model).unwrap();
        for b in &drawing.bonds {
            let drawn = length(at(b.begin), at(b.end));
            let real = model.distance(index(b.begin), index(b.end));
            assert!(
                (drawn - real * scale).abs() < 1e-4,
                "{drawn} vs {real} × {scale}"
            );
        }
        let mean_drawn = heavy
            .iter()
            .map(|&(a, b)| length(at(a), at(b)))
            .sum::<f64>()
            / heavy.len() as f64;
        // The drawing's heavy bonds are the model's heavy bonds here (no hydrogen between heavy atoms).
        assert!((mean_drawn - 1.5).abs() < 0.05, "{mean_drawn}");
        // Centred where the structure was.
        let centroid = |m: &Molecule| {
            let n = ids.len() as f32;
            let s = ids.iter().fold([0.0; 2], |s, id| {
                let p = m.atom_by_id(*id).unwrap().pos;
                [s[0] + p[0], s[1] + p[1]]
            });
            [s[0] / n, s[1] / n]
        };
        let (c0, c1) = (centroid(&drawing), centroid(&editor.molecule));
        assert!((c0[0] - c1[0]).abs() < 1e-4 && (c0[1] - c1[1]).abs() < 1e-4);

        let xml = String::from_utf8(
            crate::io::encode(crate::io::Format::Cdxml, &editor.molecule, None).unwrap(),
        )
        .unwrap();
        // Every node, the drawn hydrogen's too.
        assert_eq!(xml.matches(" xyz=\"").count(), ids.len());
        let back = crate::io::decode(crate::io::Format::Cdxml, xml.as_bytes()).unwrap();
        assert!(
            back.molecule
                .atoms
                .iter()
                .filter(|a| a.element != "H")
                .all(|a| a.z.is_some())
        );

        assert!(editor.undo());
        assert_eq!(editor.molecule, drawing);
    }

    /// A known camera: what is to the right on screen goes right, what is up goes up the page
    /// (y smaller), and the depth is along right × down, so the chirality is the model's.
    #[test]
    fn the_drawing_is_the_view_as_seen() {
        let mut drawing = Molecule::default();
        let ids: Vec<u32> = (0..4)
            .map(|k| drawing.add_atom("C".to_owned(), [k as f32, 0.0], 0))
            .collect();
        let atom = |pos: [f64; 3]| Atom3d {
            element: "C".to_owned(),
            pos,
        };
        let model = Model3d {
            atoms: vec![
                atom([0.0, 0.0, 0.0]),
                atom([1.5, 0.0, 0.0]),
                atom([0.0, 1.5, 0.0]),
                atom([0.0, 0.0, 1.5]),
            ],
            bonds: (1..4)
                .map(|end| Bond3d {
                    begin: 0,
                    end,
                    order: 1,
                })
                .collect(),
            force_field: ForceField::Uff,
            energy: 0.0,
            energy_unit: String::new(),
            solvation: crate::three_d::Solvation::default(),
            formula: String::new(),
            molfile: String::new(),
        };
        let sources: Vec<Option<u32>> = ids.iter().map(|&id| Some(id)).collect();
        let delta = |placed: &[(u32, [f32; 2], f32)], k: usize| {
            let (o, p) = (placed[0], placed[k]);
            [p.1[0] - o.1[0], p.1[1] - o.1[1], p.2 - o.2]
        };
        let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        // The model's own frame on screen: x right, y up; its z comes out of the page.
        let placed = placements(&drawing, &model, &sources, &ViewAxes::default(), 1.5);
        assert!(close(delta(&placed, 1), [1.5, 0.0, 0.0]));
        assert!(
            close(delta(&placed, 2), [0.0, -1.5, 0.0]),
            "up the screen is up the page"
        );
        assert!(
            close(delta(&placed, 3), [0.0, 0.0, -1.5]),
            "the model's +z is out of the page"
        );
        // The camera turned a quarter round the vertical: the model's z axis is to the right.
        let turned = ViewAxes {
            right: [0.0, 0.0, 1.0],
            up: [0.0, 1.0, 0.0],
        };
        let placed = placements(&drawing, &model, &sources, &turned, 1.5);
        assert!(close(delta(&placed, 3), [1.5, 0.0, 0.0]));
        assert!(
            close(delta(&placed, 1), [0.0, 0.0, 1.5]),
            "the model's x now points into the page"
        );
        // Any view: the signed volume of the four atoms keeps its sign (no mirror image).
        let volume = |p: [[f64; 3]; 4]| {
            let d = |k: usize| [p[k][0] - p[0][0], p[k][1] - p[0][1], p[k][2] - p[0][2]];
            dot(d(1), cross(d(2), d(3)))
        };
        let s = 0.5_f64.sqrt();
        let model_volume = volume([0, 1, 2, 3].map(|k| model.atoms[k].pos));
        for axes in [
            ViewAxes::default(),
            turned,
            ViewAxes {
                right: [s, s, 0.0],
                up: [0.0, 0.0, 1.0],
            },
        ] {
            let placed = placements(&drawing, &model, &sources, &axes, 1.5);
            let p = |k: usize| {
                [
                    f64::from(placed[k].1[0]),
                    f64::from(placed[k].1[1]),
                    f64::from(placed[k].2),
                ]
            };
            assert!(
                volume([p(0), p(1), p(2), p(3)]) * model_volume > 0.0,
                "{axes:?}"
            );
        }
    }

    /// Once the drawing has changed since the model was generated, nothing is written.
    #[test]
    fn a_stale_model_is_not_written() {
        let (drawing, ids) = chain();
        let mut editor = ChemStructEditor::default();
        editor.molecule = drawing.clone();
        let mut job = generated(&drawing, None);
        let o = editor.molecule.add_atom("O".to_owned(), [9.0, 9.0], 0);
        editor.molecule.add_bond(ids[0], o, BondOrder::Single);
        let before = editor.molecule.clone();
        assert_eq!(availability(&job, &editor.molecule), Err(Refusal::Stale));
        assert_eq!(
            apply(&mut editor, &mut job, &ViewAxes::default()),
            Err(Refusal::Stale)
        );
        assert_eq!(editor.molecule, before);
        assert!(editor.undo_stack.is_empty());
        // Nor is a model that was not generated from the drawing.
        let read = Job::with_model(job.model().unwrap().clone(), &drawing);
        assert_eq!(availability(&read, &drawing), Err(Refusal::NotFromDrawing));
        assert_eq!(
            availability(&Job::default(), &drawing),
            Err(Refusal::NoModel)
        );
    }
}
