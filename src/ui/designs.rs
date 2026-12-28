//! デザイン: chembuider-rs's designs for slides and graphical abstracts, each offered as a
//! grid of small pictures of one structure drawn in it:
//!
//! - the preset designs ([`PRESETS`]): a line style and a colour style together, with a width
//!   and a label face ([`Command::ApplyDesign`]);
//! - in its 線のスタイル submenu, the line styles alone ([`LineStyle`]): how the lines are
//!   drawn, the colours and widths left as they are ([`Command::ApplyLineStyle`]);
//! - in its 配色 submenu, the colour styles alone ([`COLOR_STYLES`]): the colours, the line
//!   styles and widths left as they are ([`Command::ApplyColorStyle`]).
//!
//! A click gives the structures the selection touches (every structure with nothing selected)
//! what was clicked, as one undo step. The menu stays open, so one design after another can be
//! tried on the drawing and compared; a click outside it closes it. The pictures are drawn as the fragment palette's are
//! ([`super::fragments::thumbnail_scene`]) and the canvas paints a structure, so each shows
//! what it will look like. Their names are chembuider-rs's own, in English, in every language:
//! they name a style, as a font's name does.

use std::collections::HashSet;
use std::sync::OnceLock;

use chembuider_rs::config::StyleConfig;
use chembuider_rs::molecule::design::{COLOR_STYLES, ColorStyle, PRESETS};
use chembuider_rs::molecule::{BondOrder, LineStyle, Molecule};
use chembuider_rs::render::{DisplayList, RenderOpts};
use egui::{Color32, Rect, Sense, vec2};

use super::Command;
use super::appearance::{Selection, submenu};

/// The size of one picture.
const PICTURE: egui::Vec2 = vec2(118.0, 92.0);
/// How many pictures a row of a grid holds.
const COLUMNS: usize = 5;

/// What the デザイン submenu shows: what a design applies to, the line style and colour style
/// submenus, then the preset designs.
pub fn items(ui: &mut egui::Ui, selection: Option<Selection>, out: &mut Vec<Command>) {
    let applies = match selection {
        Some(s) if s.everything => Some(t!("format.design_scope_all")),
        Some(s) if s.has_structures() => Some(t!("format.design_scope_selection")),
        _ => None,
    };
    ui.weak(applies.unwrap_or(t!("format.shadow_scope_none")));
    ui.weak(t!("format.design_hint"));
    ui.add_enabled_ui(applies.is_some(), |ui| {
        submenu(ui, t!("format.line_style"), |ui| {
            ui.weak(t!("format.line_style_hint"));
            grid(
                ui,
                "line_styles",
                COLUMNS,
                LineStyle::ALL.iter(),
                |ui, &style| {
                    tile(ui, style.title(), |ui, rect| {
                        picture(ui, rect, |mol, atoms| line_style_sample(style, mol, atoms))
                    })
                    .clicked()
                    .then_some(Command::ApplyLineStyle(style))
                },
                out,
            );
        });
        submenu(ui, t!("format.color_style"), |ui| {
            ui.weak(t!("format.color_style_hint"));
            grid(
                ui,
                "color_styles",
                COLUMNS,
                COLOR_STYLES.iter(),
                |ui, &style| {
                    tile(ui, style.name, |ui, rect| {
                        picture(ui, rect, |mol, atoms| color_style_sample(style, mol, atoms))
                    })
                    .clicked()
                    .then_some(Command::ApplyColorStyle(style.id))
                },
                out,
            );
        });
        ui.separator();
        presets(ui, "designs", PICTURE, COLUMNS, out);
    });
}

/// The preset designs as a grid of `columns` pictures of `size` a row (the menu's, or the
/// right panel's smaller ones), each applying its design when clicked.
pub fn presets(
    ui: &mut egui::Ui,
    id: &str,
    size: egui::Vec2,
    columns: usize,
    out: &mut Vec<Command>,
) {
    grid(
        ui,
        id,
        columns,
        PRESETS.iter(),
        |ui, design| {
            let caption = format!("{:02} {}", design.number, design.name);
            tile_sized(ui, &caption, size, |ui, rect| {
                picture(ui, rect, |mol, atoms| {
                    design.apply(mol, atoms, true);
                })
            })
            .clicked()
            .then_some(Command::ApplyDesign(design.id))
        },
        out,
    );
}

/// `items` as a grid of [`COLUMNS`] a row, each drawn by `cell`, whose command (when it was
/// clicked) goes into `out`. The menu is left open, for the next one to be tried.
fn grid<'a, T: 'a>(
    ui: &mut egui::Ui,
    id: &str,
    columns: usize,
    items: impl Iterator<Item = &'a T>,
    mut cell: impl FnMut(&mut egui::Ui, &'a T) -> Option<Command>,
    out: &mut Vec<Command>,
) {
    egui::Grid::new(id).spacing(vec2(6.0, 6.0)).show(ui, |ui| {
        for (i, item) in items.enumerate() {
            if let Some(command) = cell(ui, item) {
                out.push(command);
            }
            if (i + 1) % columns.max(1) == 0 {
                ui.end_row();
            }
        }
    });
}

/// One choice: its picture (drawn by `draw` in the picture's rect) over its caption, as a
/// button.
fn tile(ui: &mut egui::Ui, caption: &str, draw: impl FnOnce(&egui::Ui, Rect)) -> egui::Response {
    tile_sized(ui, caption, PICTURE, draw)
}

/// [`tile`] with a picture of `size`; a caption longer than the picture is cut at its edges
/// (the whole of it is the tile's tooltip).
fn tile_sized(
    ui: &mut egui::Ui,
    caption: &str,
    size: egui::Vec2,
    draw: impl FnOnce(&egui::Ui, Rect),
) -> egui::Response {
    let height = size.y + ui.text_style_height(&egui::TextStyle::Small) + 6.0;
    let (rect, response) = ui.allocate_exact_size(vec2(size.x, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        let picture = Rect::from_min_size(rect.min, size);
        draw(ui, picture);
        let stroke = if response.hovered() {
            visuals.bg_stroke
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke
        };
        ui.painter()
            .rect_stroke(picture, 4.0, stroke, egui::StrokeKind::Inside);
        ui.painter()
            .with_clip_rect(rect.intersect(ui.clip_rect()))
            .text(
                egui::pos2(rect.center().x, picture.max.y + 3.0),
                egui::Align2::CENTER_TOP,
                caption,
                egui::TextStyle::Small.resolve(ui.style()),
                visuals.text_color(),
            );
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, caption));
    response.on_hover_text(caption)
}

/// [`sample`] formatted by `format` (given all its atoms), drawn in `rect` on white.
fn picture(ui: &egui::Ui, rect: Rect, format: impl FnOnce(&mut Molecule, &HashSet<u32>)) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, Color32::WHITE);
    let mut mol = sample().clone();
    let atoms: HashSet<u32> = mol.atoms.iter().map(|a| a.id).collect();
    format(&mut mol, &atoms);
    let style = StyleConfig::default();
    let Some((_, scene)) = super::fragments::thumbnail_scene(&mol, rect, &style, &painter) else {
        return;
    };
    let list = DisplayList::from_scene(&scene, &RenderOpts::default());
    chembuider_rs::render::egui::paint(&painter, &list, |_| None);
}

/// How a line style is shown on its own: in black, as wide as the first preset in it draws
/// (a brush or a crayon needs a broader line than ChemDraw's to show).
fn line_style_sample(style: LineStyle, mol: &mut Molecule, atoms: &HashSet<u32>) {
    let width = PRESETS
        .iter()
        .find(|p| p.line == style)
        .map_or(1.0, |p| p.width);
    style.apply(mol, atoms);
    for bond in &mut mol.bonds {
        bond.width = Some(width);
    }
}

/// How a colour style is shown on its own: on plain lines a little heavier than ChemDraw's.
fn color_style_sample(style: &ColorStyle, mol: &mut Molecule, atoms: &HashSet<u32>) {
    style.apply(mol, atoms);
    for bond in &mut mol.bonds {
        bond.width = Some(0.9);
    }
}

/// The structure the designs are shown on: caffeine, two rings with N and O labels, double
/// bonds and methyls, so every part of a design shows.
fn sample() -> &'static Molecule {
    static SAMPLE: OnceLock<Molecule> = OnceLock::new();
    SAMPLE.get_or_init(caffeine)
}

/// Caffeine, its six-membered ring pointing up and the five-membered one on its right.
fn caffeine() -> Molecule {
    const BOND: f32 = 1.5;
    let at = |c: [f32; 2], r: f32, deg: f32| {
        let a = f32::to_radians(deg);
        [c[0] + r * a.cos(), c[1] + r * a.sin()]
    };
    let mut m = Molecule::default();
    let hex = [0.0, 0.0];
    // y grows downward: -90° is the top.
    let c6 = m.add_atom("C".into(), at(hex, BOND, -90.0), 0);
    let c5 = m.add_atom("C".into(), at(hex, BOND, -30.0), 0);
    let c4 = m.add_atom("C".into(), at(hex, BOND, 30.0), 0);
    let n3 = m.add_atom("N".into(), at(hex, BOND, 90.0), 0);
    let c2 = m.add_atom("C".into(), at(hex, BOND, 150.0), 0);
    let n1 = m.add_atom("N".into(), at(hex, BOND, 210.0), 0);
    // The pentagon on the C5–C4 edge, outward to the right.
    let r5 = BOND / (2.0 * f32::to_radians(36.0).sin());
    let apothem = BOND / (2.0 * f32::to_radians(36.0).tan());
    let pent = [BOND * f32::to_radians(30.0).cos() + apothem, 0.0];
    let n7 = m.add_atom("N".into(), at(pent, r5, 288.0), 0);
    let c8 = m.add_atom("C".into(), at(pent, r5, 0.0), 0);
    let n9 = m.add_atom("N".into(), at(pent, r5, 72.0), 0);
    for (a, b) in [
        (n1, c2),
        (c2, n3),
        (n3, c4),
        (c5, c6),
        (c6, n1),
        (c5, n7),
        (n7, c8),
        (n9, c4),
    ] {
        m.add_bond(a, b, BondOrder::Single);
    }
    m.add_bond(c4, c5, BondOrder::Double);
    m.add_bond(c8, n9, BondOrder::Double);
    let mut out = |atom: u32, element: &str, centre: [f32; 2], order: BondOrder| {
        let p = m.atom_by_id(atom).map_or([0.0; 2], |a| a.pos);
        let (dx, dy) = (p[0] - centre[0], p[1] - centre[1]);
        let len = (dx * dx + dy * dy).sqrt();
        let sub = m.add_atom(
            element.into(),
            [p[0] + BOND * dx / len, p[1] + BOND * dy / len],
            0,
        );
        m.add_bond(atom, sub, order);
    };
    out(c6, "O", hex, BondOrder::Double);
    out(c2, "O", hex, BondOrder::Double);
    out(n1, "C", hex, BondOrder::Single);
    out(n3, "C", hex, BondOrder::Single);
    out(n7, "C", pent, BondOrder::Single);
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::appearance;
    use chembuider_rs::ChemStructEditor;
    use chembuider_rs::molecule::LineStyle;

    #[test]
    fn the_sample_is_caffeine() {
        let m = sample();
        assert_eq!(m.atoms.len(), 14);
        assert_eq!(m.bonds.len(), 15);
        let count = |e: &str| m.atoms.iter().filter(|a| a.element == e).count();
        assert_eq!((count("C"), count("N"), count("O")), (8, 4, 2));
        // Every bond is a bond's length: the rings are regular.
        for b in &m.bonds {
            let (p, q) = (
                m.atom_by_id(b.begin).unwrap().pos,
                m.atom_by_id(b.end).unwrap().pos,
            );
            let len = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
            assert!((len - 1.5).abs() < 1e-4, "{len}");
        }
    }

    /// A design command gives the drawing the design, as one undo step, and says so.
    #[test]
    fn a_design_command_formats_the_drawing_in_one_undo_step() {
        let mut editor = ChemStructEditor::default();
        appearance::tests::phenol(&mut editor);
        let command = Command::ApplyDesign("chalk");
        let said = appearance::run(&mut editor, &command);
        assert_eq!(said, Some(t!("format.status.design_applied")));
        assert!(
            editor
                .molecule
                .bonds
                .iter()
                .all(|b| b.line_style == LineStyle::Chalk)
        );
        assert_eq!(
            appearance::run(&mut editor, &command),
            Some(t!("format.status.design_unchanged"))
        );
        editor.undo();
        assert!(
            editor
                .molecule
                .bonds
                .iter()
                .all(|b| b.line_style == LineStyle::Plain)
        );
        let unknown = appearance::run(&mut editor, &Command::ApplyDesign("no_such_design"));
        assert_eq!(unknown, Some(t!("format.status.design_unchanged")));
    }

    /// A line style and a colour style each apply on their own, as one undo step, and say so.
    #[test]
    fn line_style_and_colour_style_commands_apply_on_their_own() {
        let mut editor = ChemStructEditor::default();
        appearance::tests::phenol(&mut editor);
        let line = Command::ApplyLineStyle(LineStyle::Pencil);
        assert_eq!(
            appearance::run(&mut editor, &line),
            Some(t!("format.status.line_style_applied"))
        );
        assert!(
            editor
                .molecule
                .bonds
                .iter()
                .all(|b| b.line_style == LineStyle::Pencil && b.color.is_none())
        );
        assert_eq!(
            appearance::run(&mut editor, &line),
            Some(t!("format.status.style_unchanged"))
        );

        let colour = Command::ApplyColorStyle("navy");
        assert_eq!(
            appearance::run(&mut editor, &colour),
            Some(t!("format.status.color_style_applied"))
        );
        let navy = ColorStyle::by_id("navy").unwrap();
        assert!(
            editor
                .molecule
                .bonds
                .iter()
                .all(|b| b.line_style == LineStyle::Pencil && b.color == Some(navy.ink))
        );
        editor.undo();
        assert!(
            editor
                .molecule
                .bonds
                .iter()
                .all(|b| b.line_style == LineStyle::Pencil && b.color.is_none())
        );
        let unknown = appearance::run(&mut editor, &Command::ApplyColorStyle("no_such_style"));
        assert_eq!(unknown, Some(t!("format.status.style_unchanged")));
    }

    /// Every picture is drawn without a panic, in a menu as it opens.
    #[test]
    fn every_design_is_pictured() {
        let ctx = egui::Context::default();
        let mut out = Vec::new();
        let selection = Selection {
            everything: true,
            ..Selection::default()
        };
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            items(ui, Some(selection), &mut out)
        });
        output.textures_delta.clear();
        assert!(out.is_empty(), "nothing is applied without a click");
    }
}
