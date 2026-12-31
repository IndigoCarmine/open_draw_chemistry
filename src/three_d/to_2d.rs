//! 配座を保ったまま2Dへ: the model's conformation, as the 3D view shows it, added to the
//! drawing as a new structure turned in 3D, beside the structure it was generated from (which
//! stays as it was).
//!
//! Each atom of the drawing the model was generated from gets a copy, placed at its model
//! atom's position seen through the 3D view's camera: x to the right of the screen and y down
//! it (the drawing's y), so the copy is the model's orthographic projection as it was on
//! screen. Its depth ([`Atom::z`](chembuider_rs::molecule::Atom::z)) is along x × y, into the
//! page in the drawing's right-handed frame, so the turn from the model to the drawing is a
//! rotation and the copy keeps the model's chirality: it can be turned on with the 3D rotation
//! tool, or in ChemDraw, which reads the depth from the saved `xyz`.
//!
//! The depth is worked out from the screen's right and up alone, not from which way the camera
//! looks: the viewer projects with a left-handed perspective (`new_perspective_lh`, camera +z
//! into the screen), so it shows a model as its mirror image, and the side nearer the viewer
//! there comes out deeper here. The drawing has the model's chirality; the picture on screen
//! was its mirror image.
//!
//! The model is scaled so its mean bond between heavy atoms is the drawing's bond length. The
//! copy takes its atoms' labels, charges and looks, and its bonds (wedges and hashes included),
//! from the drawing; hydrogens the model added are not drawn, a hydrogen that is an atom of the
//! drawing is copied too. It is put beside the original, to its right if there is room there
//! ([`free_offset`]), and selected.

use std::fmt;

use std::collections::HashMap;

use chembuider_rs::config::StyleConfig;
use chembuider_rs::molecule::{Bracket, PageObject};
use chembuider_rs::widget::fonts::standalone_fonts;
use chembuider_rs::widget::scene::{MoleculeScene, RenderTransform};
use chembuider_rs::widget::{DEFAULT_BOND_LENGTH, SCALE_FACTOR};
use chembuider_rs::{Atom, Bond, ChemStructEditor, Molecule};
use egui::Rect;

use super::{Job, Model3d, part};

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

/// The part of `drawing` that becomes the new structure: the atoms placed by `placed` (drawing
/// atom id, position, depth), at their new positions and depths, with the bonds and ring fills
/// between them and the brackets around them. Atoms keep their drawing ids (see [`append`]).
fn projected_part(drawing: &Molecule, placed: &[(u32, [f32; 2], f32)]) -> Molecule {
    let at: HashMap<u32, ([f32; 2], f32)> =
        placed.iter().map(|&(id, pos, z)| (id, (pos, z))).collect();
    let mut part = part::extract(drawing, &at.keys().copied().collect());
    for atom in &mut part.atoms {
        if let Some(&(pos, z)) = at.get(&atom.id) {
            atom.pos = pos;
            atom.z = Some(z);
        }
    }
    part
}

/// Add `part` to `target`, moved by `offset`, under fresh ids: its atoms (with their charges,
/// depths and looks), the bonds between them (orders, wedges, looks), its ring fills and its
/// brackets. Returns the new atoms' and brackets' ids.
fn append(target: &mut Molecule, part: &Molecule, offset: [f32; 2]) -> (Vec<u32>, Vec<u32>) {
    let mut ids: HashMap<u32, u32> = HashMap::new();
    for a in &part.atoms {
        let pos = [a.pos[0] + offset[0], a.pos[1] + offset[1]];
        let id = target.add_atom(a.element.clone(), pos, a.charge);
        if let Some(atom) = target.atom_by_id_mut(id) {
            *atom = Atom {
                id,
                pos,
                ..a.clone()
            };
        }
        ids.insert(a.id, id);
    }
    for b in &part.bonds {
        let (Some(&begin), Some(&end)) = (ids.get(&b.begin), ids.get(&b.end)) else {
            continue;
        };
        let id = target.add_bond(begin, end, b.order.clone());
        if let Some(bond) = target.bond_by_id_mut(id) {
            *bond = Bond {
                id,
                begin,
                end,
                ..b.clone()
            };
        }
    }
    for fill in &part.ring_fills {
        let atoms: Option<Vec<u32>> = fill.atoms.iter().map(|a| ids.get(a).copied()).collect();
        if let Some(atoms) = atoms {
            target.set_ring_fill(atoms, fill.color);
        }
    }
    let mut brackets = Vec::new();
    for object in &part.objects {
        let Some(bracket) = object.as_bracket() else {
            continue;
        };
        let atoms: Vec<u32> = bracket
            .atoms
            .iter()
            .filter_map(|a| ids.get(a).copied())
            .collect();
        if !atoms.is_empty() {
            brackets.push(target.push_object(PageObject::Bracket(Bracket {
                atoms,
                source: None,
                ..bracket.clone()
            })));
        }
    }
    let mut atoms: Vec<u32> = ids.into_values().collect();
    atoms.sort_unstable();
    (atoms, brackets)
}

/// What a drawing covers on the page, in its units: each structure (its atoms, bonds and
/// labels as drawn in `style`) with its atom ids, and each page object (arrow, text, table,
/// bracket, curly arrow).
struct Footprints {
    structures: Vec<(Vec<u32>, Rect)>,
    objects: Vec<Rect>,
}

impl Footprints {
    fn of(mol: &Molecule, style: &StyleConfig) -> Self {
        let xf = RenderTransform {
            coord_scale: SCALE_FACTOR,
            offset: egui::Vec2::ZERO,
            visual_scale: 1.0,
        };
        let mut fonts = standalone_fonts();
        let mut view = fonts.with_pixels_per_point(1.0);
        let scene = MoleculeScene::build(mol, style, xf, |job| view.layout_job(job));
        let units = |r: Rect| {
            Rect::from_min_max(
                (r.min.to_vec2() / SCALE_FACTOR).to_pos2(),
                (r.max.to_vec2() / SCALE_FACTOR).to_pos2(),
            )
        };
        let structure_of: HashMap<u32, usize> = mol
            .structures()
            .iter()
            .enumerate()
            .flat_map(|(k, atoms)| atoms.iter().map(move |&a| (a, k)))
            .collect();
        let mut structures: Vec<(Vec<u32>, Rect)> = mol
            .structures()
            .into_iter()
            .map(|atoms| (atoms, Rect::NOTHING))
            .collect();
        for atom in &mol.atoms {
            if let Some(&k) = structure_of.get(&atom.id) {
                structures[k].1.extend_with(xf.apply(atom.pos));
                if let Some(label) = scene.labels.get(&atom.id) {
                    structures[k].1 = structures[k].1.union(label.rect);
                }
            }
        }
        let begin: HashMap<u32, u32> = mol.bonds.iter().map(|b| (b.id, b.begin)).collect();
        for bond in &scene.bonds {
            let Some(&k) = begin
                .get(&bond.bond_id)
                .and_then(|atom| structure_of.get(atom))
            else {
                continue;
            };
            let r = &mut structures[k].1;
            for s in &bond.strokes {
                r.extend_with(s.a);
                r.extend_with(s.b);
            }
            bond.fills.iter().flatten().for_each(|p| r.extend_with(*p));
        }
        Self {
            structures: structures
                .into_iter()
                .filter(|(_, r)| r.min.x <= r.max.x && r.min.y <= r.max.y)
                .map(|(atoms, r)| (atoms, units(r)))
                .collect(),
            objects: scene
                .objects
                .iter()
                .map(|o| o.rect)
                .filter(|r| r.is_finite() && r.min.x <= r.max.x && r.min.y <= r.max.y)
                .map(units)
                .collect(),
        }
    }

    /// Everything: the structures' rects and the objects'.
    fn all(&self) -> impl Iterator<Item = Rect> + '_ {
        self.structures
            .iter()
            .map(|(_, r)| *r)
            .chain(self.objects.iter().copied())
    }

    /// What all of it covers (`None` for nothing).
    fn bounds(&self) -> Option<Rect> {
        self.all().reduce(|a, b| a.union(b))
    }
}

/// How far, in bond lengths, [`free_offset`] looks from the spots beside the original.
const SEARCH_STEPS: usize = 40;

/// The move that puts something covering `new` beside `original` without touching any of
/// `taken` (what is on the page already, the original included): `gap` bond lengths (of
/// `bond_length`) to the right of the original and level with it if that is clear of the rest
/// by a bond length; else the nearest clear spot found stepping a bond length at a time away
/// from the original's right, bottom, left and top sides, in that order at each distance; and
/// if none is within [`SEARCH_STEPS`], to the right of everything.
pub fn free_offset(new: Rect, original: Rect, taken: &[Rect], bond_length: f32) -> [f32; 2] {
    let gap = 2.0 * bond_length;
    let clear = |r: Rect| !taken.iter().any(|t| t.expand(bond_length).intersects(r));
    let centre = original.center() - new.center();
    // Where `new` goes beside each side of the original, and which way is further away.
    let sides = [
        (
            egui::vec2(original.max.x + gap - new.min.x, centre.y),
            egui::vec2(1.0, 0.0),
        ),
        (
            egui::vec2(centre.x, original.max.y + gap - new.min.y),
            egui::vec2(0.0, 1.0),
        ),
        (
            egui::vec2(original.min.x - gap - new.max.x, centre.y),
            egui::vec2(-1.0, 0.0),
        ),
        (
            egui::vec2(centre.x, original.min.y - gap - new.max.y),
            egui::vec2(0.0, -1.0),
        ),
    ];
    for step in 0..=SEARCH_STEPS {
        for (base, away) in sides {
            let offset = base + away * (step as f32 * bond_length);
            if clear(new.translate(offset)) {
                return [offset.x, offset.y];
            }
        }
    }
    let right = taken.iter().fold(original.max.x, |x, t| x.max(t.max.x));
    [right + gap - new.min.x, centre.y]
}

/// Add the model's conformation, seen through `axes`, to the drawing it was generated from as
/// a new structure beside the original (see [`free_offset`]), as one undo step, and select it;
/// the rest of the drawing stays as it is, and the model stays the original's (not stale).
/// Returns how many atoms the new structure has.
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
    let part = projected_part(&editor.molecule, &placed);
    let style = &editor.config.style;
    let page = Footprints::of(&editor.molecule, style);
    let Some(new) = Footprints::of(&part, style).bounds() else {
        return Err(Refusal::NotFromDrawing);
    };
    let original = page
        .structures
        .iter()
        .filter(|(atoms, _)| atoms.iter().any(|a| part.atom_by_id(*a).is_some()))
        .map(|(_, r)| *r)
        .reduce(|a, b| a.union(b))
        .unwrap_or(new);
    let taken: Vec<Rect> = page.all().collect();
    let offset = free_offset(new, original, &taken, DEFAULT_BOND_LENGTH);

    // A running cleanup would write its layout over the drawing it started from.
    editor.cancel_cleanup();
    editor.push_undo();
    let (atoms, brackets) = append(&mut editor.molecule, &part, offset);
    editor.selected_atoms = atoms.iter().copied().collect();
    editor.selected_bonds.clear();
    editor.selected_objects = brackets.into_iter().collect();
    job.keep_scope(&editor.molecule);
    Ok(atoms.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three_d::{Atom3d, Bond3d, ForceField};
    use chembuider_rs::{BondOrder, BondStereo, Config};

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

    /// The atoms `editor` has that `drawing` does not, in the order they were added.
    fn added(editor: &ChemStructEditor, drawing: &Molecule) -> Vec<Atom> {
        editor
            .molecule
            .atoms
            .iter()
            .filter(|a| drawing.atom_by_id(a.id).is_none())
            .cloned()
            .collect()
    }

    /// The rect the atoms cover.
    fn span<'a>(atoms: impl IntoIterator<Item = &'a Atom>) -> Rect {
        atoms.into_iter().fold(Rect::NOTHING, |r, a| {
            r.union(Rect::from_min_max(
                egui::pos2(a.pos[0], a.pos[1]),
                egui::pos2(a.pos[0], a.pos[1]),
            ))
        })
    }

    /// The conformation comes as a new structure beside the original, which stays exactly as
    /// it was: a copy of each drawing atom (no hydrogen the model added), bonded as drawn, its
    /// bonds keeping their proportions in space (each bond's length with the depth is its
    /// length in the model times one scale, which makes the mean heavy-atom bond the
    /// drawing's bond length), to the right of the original, clear of it, and selected. One
    /// undo step takes it away; the model stays current; saved as CDXML, every atom of the new
    /// structure has its `xyz`.
    #[test]
    fn the_conformation_is_added_as_a_new_structure() {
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
            "the model is still the original's"
        );
        assert_eq!(
            availability(&job, &editor.molecule),
            Ok(()),
            "and can go again"
        );

        // The original: the same atoms and bonds, ids, positions and all.
        for atom in &drawing.atoms {
            assert_eq!(editor.molecule.atom_by_id(atom.id), Some(atom));
        }
        for bond in &drawing.bonds {
            assert!(editor.molecule.bonds.contains(bond), "{bond:?}");
        }
        // The new structure: one atom per drawing atom, in the drawing's order.
        let new = added(&editor, &drawing);
        assert_eq!(
            new.iter().map(|a| a.element.as_str()).collect::<Vec<_>>(),
            ["N", "C", "O", "S", "Cl", "H"]
        );
        assert!(new.iter().all(|a| a.z.is_some()), "it keeps its depth");
        assert_eq!(
            editor.molecule.bonds.len(),
            2 * drawing.bonds.len(),
            "bonded as drawn, no more"
        );
        let copy: HashMap<u32, u32> = ids.iter().copied().zip(new.iter().map(|a| a.id)).collect();
        assert_eq!(
            editor.selected_atoms,
            new.iter().map(|a| a.id).collect(),
            "the new structure is selected"
        );
        assert!(editor.selected_bonds.is_empty());

        let model = job.model().unwrap();
        let sources = job.drawing_atoms().unwrap();
        let index = |id: u32| sources.iter().position(|s| *s == Some(id)).unwrap();
        let at = |id: u32| {
            let a = editor.molecule.atom_by_id(copy[&id]).unwrap();
            [
                f64::from(a.pos[0]),
                f64::from(a.pos[1]),
                f64::from(a.z.unwrap()),
            ]
        };
        let scale = f64::from(DEFAULT_BOND_LENGTH) / mean_bond(model).unwrap();
        for b in &drawing.bonds {
            assert!(
                editor
                    .molecule
                    .bond_between(copy[&b.begin], copy[&b.end])
                    .is_some(),
                "{b:?} is copied"
            );
            let drawn = length(at(b.begin), at(b.end));
            let real = model.distance(index(b.begin), index(b.end));
            assert!(
                (drawn - real * scale).abs() < 1e-4,
                "{drawn} vs {real} × {scale}"
            );
        }
        let heavy: Vec<(u32, u32)> = drawing
            .bonds
            .iter()
            .filter(|b| drawing.atom_by_id(b.end).unwrap().element != "H")
            .map(|b| (b.begin, b.end))
            .collect();
        let mean_drawn = heavy
            .iter()
            .map(|&(a, b)| length(at(a), at(b)))
            .sum::<f64>()
            / heavy.len() as f64;
        // The drawing's heavy bonds are the model's heavy bonds here.
        assert!(
            (mean_drawn - f64::from(DEFAULT_BOND_LENGTH)).abs() < 1e-3,
            "{mean_drawn}"
        );
        // Beside the original: to its right, clear of it.
        let (old, placed) = (span(&drawing.atoms), span(&new));
        assert!(!old.intersects(placed), "{old:?} and {placed:?}");
        assert!(
            placed.min.x > old.max.x + DEFAULT_BOND_LENGTH,
            "{old:?} {placed:?}"
        );
        assert!(
            (placed.center().y - old.center().y).abs() < 1.0,
            "level with it"
        );

        let xml = String::from_utf8(
            crate::io::encode(crate::io::Format::Cdxml, &editor.molecule, None).unwrap(),
        )
        .unwrap();
        // Every node of the new structure, the drawn hydrogen's too.
        assert_eq!(xml.matches(" xyz=\"").count(), ids.len());
        let back = crate::io::decode(crate::io::Format::Cdxml, xml.as_bytes()).unwrap();
        assert_eq!(
            back.molecule.atoms.iter().filter(|a| a.z.is_some()).count(),
            ids.len()
        );

        assert!(editor.undo());
        assert_eq!(editor.molecule, drawing, "one undo step takes it away");
        assert!(!job.is_stale(&editor.molecule));
    }

    /// The new structure is drawn as the original is: abbreviations (Ph, OH), charges, wedges
    /// and looks are copied; the model's hydrogens are not drawn. A model of one molecule of
    /// several stays that molecule's.
    #[test]
    fn labels_charges_and_wedges_are_copied() {
        let mut drawing = Molecule::default();
        let other = drawing.add_atom("N".to_owned(), [0.0, 8.0], 0);
        let ph = drawing.add_atom("Ph".to_owned(), [0.0, 0.0], 0);
        let c = drawing.add_atom("C".to_owned(), [1.3, 0.75], 0);
        let oh = drawing.add_atom("OH".to_owned(), [1.3, 2.25], 0);
        let acid = drawing.add_atom("C".to_owned(), [2.6, 0.0], 0);
        let o = drawing.add_atom("O".to_owned(), [2.6, -1.5], 0);
        let ox = drawing.add_atom("O".to_owned(), [3.9, 0.75], -1);
        drawing.add_bond(ph, c, BondOrder::Single);
        let wedge = drawing.add_bond(c, oh, BondOrder::Single);
        drawing.add_bond(c, acid, BondOrder::Single);
        drawing.add_bond(acid, o, BondOrder::Double);
        drawing.add_bond(acid, ox, BondOrder::Single);
        drawing.bond_by_id_mut(wedge).unwrap().stereo = BondStereo::WedgeUp;
        drawing.atom_by_id_mut(oh).unwrap().color = Some([200, 0, 0, 255]);
        let mut editor = ChemStructEditor::default();
        editor.molecule = drawing.clone();
        let mut job = generated(&drawing, Some(vec![c]));
        assert_eq!(apply(&mut editor, &mut job, &ViewAxes::default()), Ok(6));
        let new = added(&editor, &drawing);
        assert_eq!(
            new.iter()
                .map(|a| (a.element.as_str(), a.charge))
                .collect::<Vec<_>>(),
            [
                ("Ph", 0),
                ("C", 0),
                ("OH", 0),
                ("C", 0),
                ("O", 0),
                ("O", -1)
            ]
        );
        assert_eq!(new[2].color, Some([200, 0, 0, 255]));
        let bond = editor.molecule.bond_between(new[1].id, new[2].id).unwrap();
        assert_eq!(bond.stereo, BondStereo::WedgeUp);
        assert_eq!(
            editor
                .molecule
                .bond_between(new[3].id, new[4].id)
                .unwrap()
                .order,
            BondOrder::Double
        );
        assert_eq!(editor.molecule.bonds.len(), 2 * drawing.bonds.len());
        assert_eq!(editor.molecule.atom_by_id(other), drawing.atom_by_id(other));
        assert!(!job.is_stale(&editor.molecule));
        assert_eq!(job.scope(), Some(&[c][..]));
    }

    /// A model of the whole drawing becomes the model of the molecules the drawing had, so the
    /// structure added beside them leaves it current, and regenerating it makes a model of
    /// them alone; editing them still makes it stale.
    #[test]
    fn the_added_structure_is_not_part_of_the_model() {
        let (drawing, ids) = chain();
        let mut editor = ChemStructEditor::default();
        editor.molecule = drawing.clone();
        let mut job = generated(&drawing, None);
        assert_eq!(job.scope(), None);
        apply(&mut editor, &mut job, &ViewAxes::default()).unwrap();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        assert_eq!(job.scope(), Some(&sorted[..]));
        assert!(!job.is_stale(&editor.molecule));
        // Twice, from another side: a third structure, clear of both.
        let axes = ViewAxes {
            right: [0.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
        };
        let before = editor.molecule.clone();
        apply(&mut editor, &mut job, &axes).unwrap();
        assert_eq!(editor.molecule.structures().len(), 3);
        let second = added(&editor, &drawing);
        let (first, third) = second.split_at(ids.len());
        assert!(!span(first).intersects(span(third)));
        assert!(!span(&drawing.atoms).intersects(span(third)));
        assert!(editor.undo());
        assert_eq!(editor.molecule, before);
        // Editing the original still makes the model stale.
        let o = editor.molecule.add_atom("O".to_owned(), [9.0, 9.0], 0);
        editor.molecule.add_bond(ids[0], o, BondOrder::Single);
        assert!(job.is_stale(&editor.molecule));
    }

    /// To the right of the original when that is clear; else the nearest clear side (below
    /// first); further away when every side is taken nearby.
    #[test]
    fn the_new_structure_finds_a_free_spot() {
        let rect = |x0: f32, y0: f32, x1: f32, y1: f32| {
            Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1))
        };
        let original = rect(0.0, 0.0, 4.0, 2.0);
        let new = rect(-1.0, -1.0, 1.0, 1.0);
        let moved = |offset: [f32; 2]| new.translate(egui::vec2(offset[0], offset[1]));
        let clear_of = |r: Rect, taken: &[Rect]| taken.iter().all(|t| !t.intersects(r));

        let at = moved(free_offset(new, original, &[original], 1.5));
        assert_eq!(at.min.x, 4.0 + 3.0, "two bond lengths to the right");
        assert_eq!(at.center().y, original.center().y);

        // Something just to the right: below the original.
        let text = rect(6.0, 0.0, 9.0, 1.0);
        let taken = [original, text];
        let at = moved(free_offset(new, original, &taken, 1.5));
        assert!(clear_of(at.expand(1.0), &taken), "{at:?}");
        assert_eq!(at.min.y, 2.0 + 3.0, "{at:?}");
        assert_eq!(at.center().x, original.center().x);

        // Taken all round nearby: the first clear spot further out.
        let ring = [
            rect(5.0, -10.0, 12.0, 12.0),
            rect(-10.0, 3.0, 12.0, 12.0),
            rect(-12.0, -10.0, -1.0, 12.0),
            rect(-10.0, -12.0, 12.0, -1.0),
        ];
        let taken: Vec<Rect> = std::iter::once(original).chain(ring).collect();
        let at = moved(free_offset(new, original, &taken, 1.5));
        assert!(clear_of(at.expand(1.4), &taken), "{at:?}");
        assert!(at.min.x >= 12.0, "past the right-hand block: {at:?}");
        assert_eq!(at.center().y, original.center().y);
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
            ..Default::default()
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
                    ..Default::default()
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

    /// Once the drawing has changed since the model was generated, nothing is added: which
    /// drawing atom each model atom is no longer holds.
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
