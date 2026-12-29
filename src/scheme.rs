//! 「反応式に組み立てる」: put the structures on the page together as a reaction scheme — in a
//! row with the "+" and the arrow, and the reaction table under it.
//!
//! The product is the last structure in reading order, all the others are reactants. The
//! structures are not redrawn; the product and the reactants after the first are turned to lie as the
//! first one does (see [`Molecule::align_reaction`]).

use std::collections::HashSet;

use chembuider_rs::config::StyleConfig;
use chembuider_rs::molecule::reaction_cleanup::{Bounds, Extents};
use chembuider_rs::molecule::reaction_table::new_table;
use chembuider_rs::molecule::{ArrowKind, PageArrow, PageObject};
use chembuider_rs::widget::scene::{MoleculeScene, RenderTransform};
use chembuider_rs::widget::{SCALE_FACTOR, fonts};
use chembuider_rs::{ChemStructEditor, Molecule};

/// Between two things in the row, and how long the arrow is (room for its conditions), in
/// bond lengths.
const GAP: f32 = 0.75;
const ARROW: f32 = 3.0;
/// The least room between the scheme and what else is on the page.
const CLEAR: f32 = 1.0;
/// A reaction table takes a structure so far off its arrow's line for one of the reaction.
const ON_LINE: f32 = 1.5;
/// How far under a structure a text may start and still be its caption, as for the reaction
/// clean-up (`Ctrl+Shift+K`).
const CAPTION: f32 = 1.5;
/// How far past a structure a symbol or shape that is on it reaches, in the editor's units.
const BESIDE: f32 = 1.4;

/// Why there is no scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Fewer than two structures.
    TooFew,
    /// There is an arrow among them.
    HasArrow,
    /// A layout frame has the say over where one of them is.
    InLayout,
}

impl Refused {
    /// For the status bar.
    pub fn message(self) -> &'static str {
        match self {
            Refused::TooFew => t!("scheme.too_few"),
            Refused::HasArrow => t!("scheme.has_arrow"),
            Refused::InLayout => t!("scheme.in_layout"),
        }
    }
}

/// Put the selected structures, or all of them when none is selected, together as a reaction
/// scheme, as one undo step, and select its table. Returns how many reactants there are.
pub fn arrange(editor: &mut ChemStructEditor) -> Result<usize, Refused> {
    let mol = &editor.molecule;
    let bonds = mol.bonds.iter();
    let mut selected: HashSet<u32> = bonds
        .filter(|b| editor.selected_bonds.contains(&b.id))
        .flat_map(|b| [b.begin, b.end])
        .collect();
    selected.extend(&editor.selected_atoms);
    let mut structures = mol.structures();
    // What is placed over or under an arrow is that arrow's.
    let on_arrows = arrows_of(mol)
        .flat_map(|a| mol.on_arrow(a.id))
        .flat_map(|on| &on.what.atoms);
    let on_arrows: HashSet<u32> = on_arrows.copied().collect();
    structures.retain(|s| !on_arrows.contains(&s[0]));
    if !selected.is_empty() {
        structures.retain(|s| s.iter().any(|a| selected.contains(a)));
    }
    let laid_out = mol.layouts.iter().flat_map(|f| &f.cells);
    let laid_out: HashSet<u32> = laid_out.flat_map(|c| c.atoms.iter().copied()).collect();

    let page = Page::measured(mol, &editor.config.style);
    let parts: Vec<Part> = structures.iter().map(|s| page.part(mol, s)).collect();
    let arrows = arrows_of(mol).filter_map(|a| Some((a.id, page.object(a.id)?)));
    let arrows: Vec<(u32, Bounds)> = arrows.collect();
    let around = parts.iter().map(|p| p.bounds).reduce(Bounds::union);
    if arrows.into_iter().any(|(id, arrow)| {
        selected.is_empty()
            || editor.selected_objects.contains(&id)
            || around.is_some_and(|around| around.overlaps(&arrow))
    }) {
        return Err(Refused::HasArrow);
    }
    if structures.len() < 2 {
        return Err(Refused::TooFew);
    }
    if structures.iter().flatten().any(|a| laid_out.contains(a)) {
        return Err(Refused::InLayout);
    }

    // A "+" put between them by hand is used.
    let texts = mol.objects.iter().filter_map(PageObject::as_text);
    let pluses = texts.filter(|t| t.text == "+").filter(|t| {
        let among = page.object(t.id).zip(around);
        editor.selected_objects.contains(&t.id) || among.is_some_and(|(t, all)| all.overlaps(&t))
    });
    let pluses: Vec<u32> = pluses.map(|t| t.id).take(structures.len() - 2).collect();

    let mut parts = in_reading_order(parts);
    let reactants = parts.len() - 1;
    // The product lies as the first reactant does and the others as their parts of it, before they
    // are given their room.
    let mut turned = mol.clone();
    let mut sides: Vec<Vec<u32>> = parts
        .iter()
        .map(|p| p.atoms.iter().copied().collect())
        .collect();
    let product = sides.pop().into_iter().collect::<Vec<_>>();
    turned.align_reaction(&sides, &product, &HashSet::new(), Some(&page.extents()));
    let page = Page::measured(&turned, &editor.config.style);
    for part in &mut parts {
        page.measure_again(&turned, part);
    }
    let (arranged, table) = in_a_row(&turned, &editor.config.style, &page, parts, pluses);
    editor.cancel_cleanup();
    editor.push_undo();
    editor.molecule = arranged;
    editor.selected_atoms.clear();
    editor.selected_bonds.clear();
    editor.selected_objects = table.into_iter().collect();
    Ok(reactants)
}

fn arrows_of(mol: &Molecule) -> impl Iterator<Item = &PageArrow> {
    mol.objects.iter().filter_map(PageObject::as_arrow)
}

/// A structure, and what goes along with it.
struct Part {
    atoms: HashSet<u32>,
    /// Its brackets, the curly arrows on it alone, its caption, and the symbols and shapes on it.
    objects: HashSet<u32>,
    /// The room it takes, with those.
    bounds: Bounds,
    /// Its middle, without them.
    center: [f32; 2],
    height: f32,
}

impl Part {
    fn shift(&self, mol: &mut Molecule, d: [f32; 2]) {
        for atom in &mut mol.atoms {
            if self.atoms.contains(&atom.id) {
                atom.pos = [atom.pos[0] + d[0], atom.pos[1] + d[1]];
            }
        }
        for object in &mut mol.objects {
            if self.objects.contains(&object.id()) {
                object.translate(d);
            }
        }
    }
}

/// The room everything on the page takes, as drawn.
struct Page {
    labels: Vec<(u32, Bounds)>,
    objects: Vec<(u32, Bounds)>,
}

impl Page {
    fn measured(mol: &Molecule, style: &StyleConfig) -> Self {
        let mut fonts = fonts::standalone_fonts();
        let mut view = fonts.with_pixels_per_point(1.0);
        let xf = RenderTransform {
            coord_scale: SCALE_FACTOR,
            offset: egui::Vec2::ZERO,
            visual_scale: 1.0,
        };
        let scene = MoleculeScene::build(mol, style, xf, |job| view.layout_job(job));
        let bounds = |r: egui::Rect| {
            let corner = |p: egui::Pos2| [p.x / SCALE_FACTOR, p.y / SCALE_FACTOR];
            Bounds::new(corner(r.min), corner(r.max))
        };
        let labels = scene.labels.iter().map(|(&id, l)| (id, bounds(l.rect)));
        let objects = scene.objects.iter().filter(|o| o.rect.is_finite());
        Self {
            labels: labels.collect(),
            objects: objects.map(|o| (o.object_id, bounds(o.rect))).collect(),
        }
    }

    fn object(&self, id: u32) -> Option<Bounds> {
        let mut objects = self.objects.iter();
        objects.find(|(object, _)| *object == id).map(|(_, b)| *b)
    }

    /// The same, as the editor's own functions take it.
    fn extents(&self) -> Extents {
        Extents {
            atoms: self.labels.iter().copied().collect(),
            objects: self.objects.iter().copied().collect(),
        }
    }

    /// Give `part`, turned, the room it takes now, with the same things on it.
    fn measure_again(&self, mol: &Molecule, part: &mut Part) {
        let own = self.structure(mol, &part.atoms);
        let objects = part.objects.iter().filter_map(|id| self.object(*id));
        part.bounds = objects.fold(own, Bounds::union);
        part.center = own.center();
        part.height = own.max[1] - own.min[1];
    }

    fn part(&self, mol: &Molecule, structure: &[u32]) -> Part {
        let atoms: HashSet<u32> = structure.iter().copied().collect();
        let own = self.structure(mol, &atoms);
        let mut part = Part {
            objects: HashSet::new(),
            bounds: own,
            center: own.center(),
            height: own.max[1] - own.min[1],
            atoms,
        };
        for object in &mol.objects {
            let on = match object {
                PageObject::Bracket(b) => b.atoms.clone(),
                PageObject::Curly(c) => c.atoms(mol),
                PageObject::Text(_) | PageObject::Shape(_) => Vec::new(),
                PageObject::Arrow(_) | PageObject::Table(_) => continue,
            };
            let Some(room) = self.object(object.id()) else {
                continue;
            };
            let along = match object {
                PageObject::Text(t) => {
                    let (x, below) = (room.center()[0], room.min[1] - own.max[1]);
                    t.text != "+"
                        && (own.min[0]..=own.max[0]).contains(&x)
                        && (-0.1..=CAPTION).contains(&below)
                }
                // A lone pair beside one of its atoms, an orbital on one, a box round it.
                PageObject::Shape(_) => (0..2).all(|k| {
                    room.min[k] >= own.min[k] - BESIDE && room.max[k] <= own.max[k] + BESIDE
                }),
                _ => !on.is_empty() && on.iter().all(|a| part.atoms.contains(a)),
            };
            if along {
                part.objects.insert(object.id());
                part.bounds = part.bounds.union(room);
            }
        }
        part
    }

    /// The room the atoms and their labels take.
    fn structure(&self, mol: &Molecule, atoms: &HashSet<u32>) -> Bounds {
        let places = mol.atoms.iter().filter(|a| atoms.contains(&a.id));
        let places = places.map(|a| Bounds::new(a.pos, a.pos));
        let labels = self.labels.iter().filter(|(id, _)| atoms.contains(id));
        let all = places.chain(labels.map(|(_, b)| *b));
        all.reduce(Bounds::union)
            .unwrap_or(Bounds::new([0.0; 2], [0.0; 2]))
    }
}

/// `parts` as they are read: the rows from the top, and each from the left. In a row are those
/// beside its first, the highest: the middle of one is no higher or lower than the other reaches.
fn in_reading_order(mut parts: Vec<Part>) -> Vec<Part> {
    parts.sort_by(|a, b| a.center[1].total_cmp(&b.center[1]));
    let mut rows: Vec<Vec<Part>> = Vec::new();
    for part in parts {
        let beside = |first: &Part| {
            let apart = part.center[1] - first.center[1];
            apart <= first.height.max(part.height) / 2.0
        };
        match rows.last_mut() {
            Some(row) if beside(&row[0]) => row.push(part),
            _ => rows.push(vec![part]),
        }
    }
    for row in &mut rows {
        row.sort_by(|a, b| a.center[0].total_cmp(&b.center[0]));
    }
    rows.into_iter().flatten().collect()
}

/// `mol` with `parts` in a row, the "+" and the arrow between them and the table below; and the
/// table's id. The first "+" are `pluses`, on the page already. The row begins at the left of where they were, at their middle height, or as far
/// below that as there is nothing in its way.
fn in_a_row(
    mol: &Molecule,
    style: &StyleConfig,
    page: &Page,
    parts: Vec<Part>,
    pluses: Vec<u32>,
) -> (Molecule, Option<u32>) {
    let mut out = mol.clone();
    let bond = mol.bond_length();
    let (gap, clear) = (GAP * bond, CLEAR * bond);
    let was = parts.iter().map(|p| p.bounds).reduce(Bounds::union);
    let was = was.unwrap_or(Bounds::new([0.0; 2], [0.0; 2]));
    let line = was.center()[1];

    // What stays where it is.
    let ours: HashSet<u32> = parts.iter().flat_map(|p| p.atoms.iter().copied()).collect();
    let along: HashSet<u32> = parts
        .iter()
        .flat_map(|p| p.objects.iter().copied())
        .collect();
    let others = mol
        .structures()
        .into_iter()
        .filter(|s| !ours.contains(&s[0]));
    let others: Vec<Bounds> = others
        .map(|s| page.structure(mol, &s.into_iter().collect()))
        .collect();
    let arrow_ids = mol.objects.iter().filter_map(PageObject::as_arrow);
    let arrow_ids: HashSet<u32> = arrow_ids.map(|a| a.id).collect();
    let (arrows, things): (Vec<_>, Vec<_>) = page
        .objects
        .iter()
        .filter(|(id, _)| !along.contains(id) && !pluses.contains(id))
        .partition(|(id, _)| arrow_ids.contains(id));
    // Another reaction's arrow and structures may not be on this one's line, however far.
    let off_line: Vec<Bounds> = others
        .iter()
        .copied()
        .chain(arrows.iter().map(|(_, b)| *b))
        .collect();
    let mut in_the_way: Vec<Bounds> = things.iter().map(|(_, b)| *b).collect();
    in_the_way.extend(&off_line);

    let mut pluses = pluses.into_iter();
    let mut x = was.min[0];
    let mut added = HashSet::new();
    let last = parts.len() - 1;
    let mut row: Option<Bounds> = None;
    let mut arrow = None;
    for (k, part) in parts.iter().enumerate() {
        if k == last {
            let head = x + ARROW * bond;
            arrow = Some(out.add_arrow([x, line], [head, line], ArrowKind::Reaction));
            added.extend(arrow);
            x = head + gap;
        } else if k > 0 {
            let plus = pluses.next();
            let plus = plus.unwrap_or_else(|| out.add_text([x, line], "+"));
            let drawn = Page::measured(&out, style).object(plus);
            if let (Some(drawn), Some(text)) = (drawn, out.object_by_id_mut(plus)) {
                text.translate([x - drawn.min[0], line - drawn.center()[1]]);
                x += drawn.width() + gap;
            }
            added.insert(plus);
        }
        let d = [x - part.bounds.min[0], line - part.center[1]];
        part.shift(&mut out, d);
        let place = part.bounds.translate(d);
        row = Some(row.map_or(place, |r| r.union(place)));
        x = place.max[0] + gap;
    }
    let table = new_table(&out, arrow).map(|table| out.push_object(PageObject::Table(table)));
    added.extend(table);

    // Down past what is in the way, one after the other.
    let row = row.unwrap_or(was);
    let drawn = table.and_then(|id| Page::measured(&out, style).object(id));
    let all = drawn.map_or(row, |table| row.union(table));
    let grown = |b: &Bounds, by: f32| {
        Bounds::new(
            [b.min[0] - by, b.min[1] - by],
            [b.max[0] + by, b.max[1] + by],
        )
    };
    let mut down = 0.0;
    loop {
        let (row, all) = (row.translate([0.0, down]), all.translate([0.0, down]));
        let covered = in_the_way
            .iter()
            .filter(|b| grown(b, clear / 2.0).overlaps(&all));
        let on_line = off_line
            .iter()
            .filter(|b| b.min[1] - ON_LINE < row.max[1] && row.min[1] < b.max[1] + ON_LINE);
        let lowest = covered.chain(on_line).map(|b| b.max[1]).reduce(f32::max);
        let Some(lowest) = lowest else { break };
        // Past it by more than either test asks, so that each time there is one less.
        down += lowest + clear.max(ON_LINE) + 0.01 - all.min[1];
    }
    if down > 0.0 {
        for part in &parts {
            part.shift(&mut out, [0.0, down]);
        }
        for object in out.objects.iter_mut().filter(|o| added.contains(&o.id())) {
            object.translate([0.0, down]);
        }
    }
    (out, table)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chembuider_rs::BondOrder;
    use chembuider_rs::molecule::reaction_table::TableState;
    use chembuider_rs::molecule::{CurlyArrow, CurlyEnd, CurlyKind, LayoutKind};

    const BOND: f32 = 1.5;
    const RING: f32 = BOND * 0.866_025_4;

    /// Draws the atoms at `at`, places of a grid half a bond wide and half a ring high, and the
    /// bonds between them, the double ones by themselves. Returns the atoms' ids.
    fn draw(
        mol: &mut Molecule,
        at: [f32; 2],
        atoms: &[(&str, f32, f32)],
        single: &[(usize, usize)],
        double: &[(usize, usize)],
    ) -> Vec<u32> {
        let place = |x: f32, y: f32| [at[0] + x * BOND / 2.0, at[1] + y * RING];
        let atoms = atoms.iter();
        let ids: Vec<u32> = atoms
            .map(|&(e, x, y)| mol.add_atom(e.to_owned(), place(x, y), 0))
            .collect();
        for (bonds, order) in [(single, BondOrder::Single), (double, BondOrder::Double)] {
            for &(a, b) in bonds {
                mol.add_bond(ids[a], ids[b], order.clone());
            }
        }
        ids
    }

    const BENZENE: [(&str, f32, f32); 6] = [
        ("C", 1.0, -1.0),
        ("C", 2.0, 0.0),
        ("C", 1.0, 1.0),
        ("C", -1.0, 1.0),
        ("C", -2.0, 0.0),
        ("C", -1.0, -1.0),
    ];

    /// 2-Aminobenzoic acid, the middle of its ring at `at`.
    fn acid(mol: &mut Molecule, at: [f32; 2]) -> Vec<u32> {
        let mut atoms = BENZENE.to_vec();
        atoms.extend([
            ("N", 4.0, 0.0),
            ("C", 2.0, -2.0),
            ("O", 1.0, -3.0),
            ("O", 4.0, -2.0),
        ]);
        let single = [(1, 2), (3, 4), (5, 0), (1, 6), (0, 7), (7, 9)];
        draw(mol, at, &atoms, &single, &[(0, 1), (2, 3), (4, 5), (7, 8)])
    }

    /// Urea, its carbon at `at`.
    fn urea(mol: &mut Molecule, at: [f32; 2]) -> Vec<u32> {
        let atoms = [
            ("C", 0.0, 0.0),
            ("O", 0.0, -1.15),
            ("N", -1.7, 0.6),
            ("N", 1.7, 0.6),
        ];
        draw(mol, at, &atoms, &[(0, 2), (0, 3)], &[(0, 1)])
    }

    /// Quinazoline-2,4(1H,3H)-dione, the middle of its benzene ring at `at`.
    fn dione(mol: &mut Molecule, at: [f32; 2]) -> Vec<u32> {
        let mut atoms = BENZENE.to_vec();
        atoms.extend([
            ("N", 4.0, 0.0),
            ("C", 5.0, -1.0),
            ("N", 4.0, -2.0),
            ("C", 2.0, -2.0),
            ("O", 7.0, -1.0),
            ("O", 1.0, -3.0),
        ]);
        let single = [
            (1, 2),
            (3, 4),
            (5, 0),
            (1, 6),
            (6, 7),
            (7, 8),
            (8, 9),
            (9, 0),
        ];
        let double = [(0, 1), (2, 3), (4, 5), (7, 10), (9, 11)];
        draw(mol, at, &atoms, &single, &double)
    }

    fn arrow(mol: &Molecule) -> &chembuider_rs::molecule::PageArrow {
        let mut arrows = mol.objects.iter().filter_map(PageObject::as_arrow);
        let arrow = arrows.next().expect("an arrow");
        assert!(arrows.next().is_none(), "one arrow");
        arrow
    }

    fn table(mol: &Molecule) -> &chembuider_rs::molecule::ReactionTable {
        let mut tables = mol.objects.iter().filter_map(PageObject::as_table);
        let table = tables.next().expect("a table");
        assert!(tables.next().is_none(), "one table");
        table
    }

    fn sorted(mut ids: Vec<u32>) -> Vec<u32> {
        ids.sort_unstable();
        ids
    }

    /// Whether `after` has `atoms` as `before` has them, but for where they are as a whole.
    fn assert_only_moved(before: &Molecule, after: &Molecule, atoms: &[u32]) {
        let shift = |id: u32| {
            let pos = |mol: &Molecule| mol.atom_by_id(id).unwrap().pos;
            let (p, q) = (pos(before), pos(after));
            [q[0] - p[0], q[1] - p[1]]
        };
        let first = shift(atoms[0]);
        for &id in atoms {
            let d = shift(id);
            let off = (d[0] - first[0]).hypot(d[1] - first[1]);
            assert!(
                off < 1e-3,
                "atom {id} moved by {d:?}, the first by {first:?}"
            );
        }
    }

    /// Where `p` is as seen from atom `a`, with atom `b` straight ahead.
    fn seen_from(mol: &Molecule, a: u32, b: u32, p: [f32; 2]) -> [f32; 2] {
        let [a, b] = [a, b].map(|id| mol.atom_by_id(id).unwrap().pos);
        let ahead = [b[0] - a[0], b[1] - a[1]];
        let length = ahead[0].hypot(ahead[1]);
        let (x, y) = (p[0] - a[0], p[1] - a[1]);
        let along = (x * ahead[0] + y * ahead[1]) / length;
        [along, (y * ahead[0] - x * ahead[1]) / length]
    }

    /// Whether `after` has `atoms` as `before` has them, but for where they are and which way they
    /// lie as a whole; not in a mirror.
    fn assert_turned_whole(before: &Molecule, after: &Molecule, atoms: &[u32]) {
        for &id in atoms {
            let seen = |mol: &Molecule| {
                let at = mol.atom_by_id(id).unwrap().pos;
                seen_from(mol, atoms[0], atoms[1], at)
            };
            let (p, q) = (seen(before), seen(after));
            let off = (p[0] - q[0]).hypot(p[1] - q[1]);
            assert!(off < 1e-3, "atom {id}: {p:?}, {q:?}");
        }
    }

    /// No two of the structures and page objects over each other.
    fn assert_apart(mol: &Molecule) {
        let page = Page::measured(mol, &StyleConfig::default());
        let structures = mol.structures().into_iter();
        let mut all: Vec<Bounds> = structures
            .map(|s| page.structure(mol, &s.into_iter().collect()))
            .collect();
        all.extend(page.objects.iter().map(|(_, b)| *b));
        for (i, a) in all.iter().enumerate() {
            for b in &all[..i] {
                assert!(!a.overlaps(b), "{a:?} over {b:?}");
            }
        }
    }

    /// The scheme of `reactants` and `product` as it should be: in a row, level with the arrow,
    /// and in its table.
    fn assert_scheme(mol: &Molecule, reactants: &[Vec<u32>], product: &[u32]) {
        let arrow = arrow(mol);
        assert_eq!(arrow.kind, ArrowKind::Reaction);
        assert_eq!(arrow.tail[1], arrow.head[1]);
        let page = Page::measured(mol, &StyleConfig::default());
        let place = |s: &[u32]| page.structure(mol, &s.iter().copied().collect());
        let mut x = f32::MIN;
        for s in reactants {
            let place = place(s);
            assert!((place.center()[1] - arrow.tail[1]).abs() < 1e-2);
            assert!(place.min[0] > x);
            x = place.max[0];
        }
        assert!(arrow.tail[0] > x && arrow.head[0] < place(product).min[0]);
        assert!((place(product).center()[1] - arrow.tail[1]).abs() < 1e-2);
        let pluses = mol.objects.iter().filter_map(PageObject::as_text);
        let pluses: Vec<u32> = pluses.filter(|t| t.text == "+").map(|t| t.id).collect();
        assert_eq!(pluses.len(), reactants.len() - 1);
        for (plus, pair) in pluses.iter().zip(reactants.windows(2)) {
            let plus = page.object(*plus).unwrap();
            assert!(plus.min[0] > place(&pair[0]).max[0]);
            assert!(plus.max[0] < place(&pair[1]).min[0]);
            assert!((plus.center()[1] - arrow.tail[1]).abs() < 1e-2);
        }
        let table = table(mol);
        assert_eq!(table.arrow, Some(arrow.id));
        let columns = mol.reaction_table_columns(table);
        let reactants: Vec<_> = reactants.iter().cloned().map(sorted).collect();
        assert_eq!(columns.reactants, reactants);
        assert_eq!(columns.products, [sorted(product.to_vec())]);
        assert_apart(mol);
    }

    /// The product drawn at an angle lies as the acid does, whose ring and carbonyl it has, and the
    /// urea as its carbonyl in the product: both are turned as a whole.
    #[test]
    fn the_structures_are_laid_alike() {
        let mut editor = ChemStructEditor::default();
        let mol = &mut editor.molecule;
        let acid = acid(mol, [0.0, 0.0]);
        let urea = urea(mol, [8.0, 0.0]);
        let dione = dione(mol, [0.0, 0.0]);
        let (sin, cos) = 40.0_f32.to_radians().sin_cos();
        for id in &dione {
            let atom = mol.atom_by_id_mut(*id).unwrap();
            let [x, y] = atom.pos;
            atom.pos = [16.0 + x * cos - y * sin, x * sin + y * cos];
        }
        let before = mol.clone();
        assert_eq!(arrange(&mut editor), Ok(2));
        let after = &editor.molecule;
        let way = |mol: &Molecule, a: u32, b: u32| {
            let [p, q] = [a, b].map(|id| mol.atom_by_id(id).unwrap().pos);
            [q[0] - p[0], q[1] - p[1]]
        };
        let alike = |[a, b]: [u32; 2], [c, d]: [u32; 2]| {
            let (p, q) = (way(after, a, b), way(after, c, d));
            (p[0] - q[0]).hypot(p[1] - q[1])
        };
        // The nitrogen from the corner across the ring; the oxygens from their carbons.
        assert!(alike([acid[4], acid[6]], [dione[4], dione[6]]) < 0.02);
        assert!(alike([urea[0], urea[1]], [dione[7], dione[10]]) < 0.3);
        assert_eq!(way(after, acid[0], acid[9]), way(&before, acid[0], acid[9]));
        assert_scheme(after, &[acid, urea], &dione);
        assert_eq!(editor.undo_stack.len(), 1);
    }

    /// The molecular weights in the table, the reactants' and the products'.
    fn weights(mol: &Molecule) -> Vec<String> {
        let state = TableState::of(mol, table(mol));
        let row = |block: chembuider_rs::reaction::table::TableBlock| {
            let row = block.row_labels.iter().position(|l| l == "MW");
            let row = row.unwrap_or_else(|| panic!("{:?}", block.row_labels));
            let cells = block.columns.iter().map(|c| c[row].plain());
            cells.collect::<Vec<_>>()
        };
        state.blocks().into_iter().flat_map(row).collect()
    }

    #[test]
    fn untidy_structures_become_a_scheme() {
        for [a, u, d] in [
            // Beside each other, not level.
            [[0.0, 0.0], [7.0, -2.0], [14.0, 1.5]],
            // One under the other, the last to the left.
            [[3.0, 0.0], [5.0, 6.0], [-4.0, 13.0]],
            // Two above, and the product between them below.
            [[0.0, 1.0], [9.0, 0.0], [4.0, 9.0]],
            // Close together.
            [[0.0, 0.0], [3.5, 2.0], [7.0, 3.0]],
        ] {
            let mut editor = ChemStructEditor::default();
            let mol = &mut editor.molecule;
            // Drawn last to first: the order of drawing says nothing.
            let product = dione(mol, d);
            let reactants = [acid(mol, a), urea(mol, u)];
            let before = mol.clone();
            assert_eq!(arrange(&mut editor), Ok(2));
            let mol = &editor.molecule;
            assert_scheme(mol, &reactants, &product);
            assert_only_moved(&before, mol, &reactants[0]);
            // The dione is drawn as the acid is already; the urea is turned to lie as in it.
            assert_only_moved(&before, mol, &product);
            assert_turned_whole(&before, mol, &reactants[1]);
            assert_eq!(mol.bonds, before.bonds);
            assert_eq!(weights(mol), ["137.14", "60.06", "162.15"]);
            assert_eq!(editor.selected_objects, HashSet::from([table(mol).id]));

            let after = mol.clone();
            assert!(editor.undo());
            assert_eq!(editor.molecule, before, "one step");
            assert!(!editor.undo());
            assert!(editor.redo());
            assert_eq!(editor.molecule, after);
        }
    }

    #[test]
    fn one_reactant_needs_no_plus() {
        let mut editor = ChemStructEditor::default();
        let reactant = acid(&mut editor.molecule, [0.0, 0.0]);
        let product = dione(&mut editor.molecule, [2.0, 8.0]);
        assert_eq!(arrange(&mut editor), Ok(1));
        assert_scheme(&editor.molecule, &[reactant], &product);
    }

    /// The rest of the page stays, is not covered, and does not get into the table; a second
    /// scheme does not get into the first one's.
    #[test]
    fn the_selected_structures_alone_are_arranged() {
        let mut editor = ChemStructEditor::default();
        let mol = &mut editor.molecule;
        let reactant = acid(mol, [0.0, 0.0]);
        let product = dione(mol, [12.0, 0.0]);
        // In the row's way, far off on its line, and where the table would go.
        let rest = [
            urea(mol, [6.0, 0.0]),
            urea(mol, [60.0, 1.0]),
            urea(mol, [4.0, 7.0]),
        ];
        let note = mol.add_text([2.0, 12.0], "note");
        let before = mol.clone();
        // One atom of the one, one bond of the other.
        editor.selected_atoms = HashSet::from([reactant[3]]);
        let bond = editor.molecule.bonds.iter().find(|b| b.begin == product[0]);
        editor.selected_bonds = HashSet::from([bond.unwrap().id]);
        assert_eq!(arrange(&mut editor), Ok(1));
        assert_scheme(&editor.molecule, std::slice::from_ref(&reactant), &product);
        for id in rest.iter().flatten() {
            assert_eq!(
                editor.molecule.atom_by_id(*id),
                before.atom_by_id(*id),
                "stays"
            );
        }
        assert_eq!(
            editor.molecule.object_by_id(note),
            before.object_by_id(note)
        );

        // Two of the others next, with the first scheme on the page.
        let first = table(&editor.molecule).clone();
        editor.selected_objects.clear();
        editor.selected_atoms = HashSet::from([rest[1][0], rest[2][0]]);
        assert_eq!(arrange(&mut editor), Ok(1));
        let mol = &editor.molecule;
        assert_apart(mol);
        let columns = mol.reaction_table_columns(&first);
        assert_eq!(columns.reactants, [sorted(reactant)]);
        assert_eq!(columns.products, [sorted(product)]);
        let mut tables = mol.objects.iter().filter_map(PageObject::as_table);
        let second = tables.next_back().unwrap();
        let columns = mol.reaction_table_columns(second);
        assert_eq!((columns.reactants.len(), columns.products.len()), (1, 1));
    }

    /// Nothing changes, and there is no step to undo.
    #[test]
    fn what_makes_no_scheme_is_left() {
        let refused = |editor: &mut ChemStructEditor, why| {
            let before = editor.molecule.clone();
            assert_eq!(arrange(editor), Err(why));
            assert_eq!(editor.molecule, before);
            assert!(!editor.undo());
            assert!(!why.message().is_empty());
        };
        let mut editor = ChemStructEditor::default();
        refused(&mut editor, Refused::TooFew);
        let a = acid(&mut editor.molecule, [0.0, 0.0]);
        refused(&mut editor, Refused::TooFew);
        let d = dione(&mut editor.molecule, [12.0, 0.0]);
        editor.selected_atoms = a.iter().copied().collect();
        refused(&mut editor, Refused::TooFew);

        let mol = &mut editor.molecule;
        mol.add_arrow([5.0, 0.0], [8.0, 0.0], ArrowKind::Equilibrium);
        editor.selected_atoms.clear();
        refused(&mut editor, Refused::HasArrow);
        editor.selected_atoms = HashSet::from([a[0], d[0]]);
        refused(&mut editor, Refused::HasArrow);

        let mut editor = ChemStructEditor::default();
        acid(&mut editor.molecule, [0.0, 0.0]);
        dione(&mut editor.molecule, [12.0, 0.0]);
        editor.selected_atoms = editor.molecule.atoms.iter().map(|a| a.id).collect();
        editor.add_layout(LayoutKind::Column).expect("a frame");
        editor.selected_atoms.clear();
        editor.selected_objects.clear();
        let before = editor.molecule.clone();
        assert_eq!(arrange(&mut editor), Err(Refused::InLayout));
        assert_eq!(editor.molecule, before);
    }

    /// A caption and a curly arrow go with their structure, and a "+" already there
    /// between two is used.
    #[test]
    fn what_is_on_a_structure_goes_along() {
        let mut editor = ChemStructEditor::default();
        let mol = &mut editor.molecule;
        let reactants = [acid(mol, [0.0, 0.0]), urea(mol, [9.0, -3.0])];
        let product = dione(mol, [3.0, 10.0]);
        let caption = mol.add_text([-0.3, 2.5], "1");
        let plus = mol.add_text([5.0, -1.0], "+");
        let curly = mol.push_object(PageObject::Curly(CurlyArrow::new(
            CurlyEnd::Atom(reactants[1][2]),
            CurlyEnd::Point([9.0, -1.0]),
            CurlyKind::Pair,
        )));
        let end = |mol: &Molecule| match mol.object_by_id(curly) {
            Some(PageObject::Curly(c)) => match c.to {
                CurlyEnd::Point(p) => p,
                _ => unreachable!(),
            },
            _ => unreachable!(),
        };
        let from = |mol: &Molecule, id: u32, p: [f32; 2]| {
            let q = mol.atom_by_id(id).unwrap().pos;
            [p[0] - q[0], p[1] - q[1]]
        };
        let near = |a: [f32; 2], b: [f32; 2]| {
            assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1e-3, "{a:?} {b:?}");
        };
        let text = |mol: &Molecule| mol.object_by_id(caption).unwrap().as_text().unwrap().pos;
        let before = mol.clone();
        assert_eq!(arrange(&mut editor), Ok(2));
        let mol = &editor.molecule;
        assert!(mol.object_by_id(plus).is_some());
        assert_scheme_with_curly(mol, &reactants, &product, curly);
        let a = reactants[0][0];
        near(from(mol, a, text(mol)), from(&before, a, text(&before)));
        // The urea is turned to lie as in the product, and the free end with it.
        let [u, v] = [reactants[1][0], reactants[1][1]];
        near(
            seen_from(mol, u, v, end(mol)),
            seen_from(&before, u, v, end(&before)),
        );
    }

    /// [`assert_scheme`] of a drawing with a curly arrow, which lies over its structure.
    fn assert_scheme_with_curly(mol: &Molecule, reactants: &[Vec<u32>], product: &[u32], id: u32) {
        let mut without = mol.clone();
        without.remove_object(id);
        assert_scheme(&without, reactants, product);
    }

    /// A lone pair beside an atom and an orbital on one go with their structure; a frame round all
    /// of the page and what is drawn elsewhere stay.
    #[test]
    fn the_symbols_and_shapes_on_a_structure_go_along() {
        use chembuider_rs::molecule::{OrbitalKind, PageShape, ShapeKind, SymbolKind};
        let mut editor = ChemStructEditor::default();
        let mol = &mut editor.molecule;
        acid(mol, [0.0, 0.0]);
        let urea = urea(mol, [14.0, 9.0]);
        let at = mol.atom_by_id(urea[0]).unwrap().pos;
        let mut add = |kind, from: [f32; 2], to: [f32; 2]| {
            let shape = PageShape::new(kind, from, to, mol);
            mol.push_object(PageObject::Shape(shape))
        };
        let beside = [at[0], at[1] - 0.95];
        let pair = add(ShapeKind::Symbol(SymbolKind::LonePair), beside, beside);
        let orbital = add(
            ShapeKind::Orbital(OrbitalKind::Lobe),
            at,
            [at[0], at[1] - 1.0],
        );
        let frame = add(ShapeKind::Rectangle, [-20.0, -20.0], [40.0, 40.0]);
        let place = |mol: &Molecule, id: u32| match mol.object_by_id(id) {
            Some(PageObject::Shape(s)) => s.bounds().unwrap()[0],
            _ => panic!("the shape is kept"),
        };
        let before = editor.molecule.clone();
        arrange(&mut editor).unwrap();
        let after = &editor.molecule;
        let now = after.atom_by_id(urea[0]).unwrap().pos;
        let moved = [now[0] - at[0], now[1] - at[1]];
        assert!(moved[0].abs() + moved[1].abs() > 1.0, "{moved:?}");
        for (id, by) in [(pair, moved), (orbital, moved), (frame, [0.0, 0.0])] {
            let (was, is) = (place(&before, id), place(after, id));
            let off = (0..2).map(|k| (is[k] - was[k] - by[k]).abs()).sum::<f32>();
            assert!(off < 0.01, "{id}: {was:?} {is:?}");
        }
    }

    #[test]
    fn a_single_atom_is_a_structure() {
        let mut editor = ChemStructEditor::default();
        let mol = &mut editor.molecule;
        let water = vec![mol.add_atom("O".to_owned(), [0.0, 0.0], 0)];
        let product = urea(mol, [4.0, 0.5]);
        assert_eq!(arrange(&mut editor), Ok(1));
        assert_scheme(&editor.molecule, &[water], &product);
    }
}
