//! デザイン: the designs of chembuider-rs ([`DESIGNS`]), offered as a grid of small pictures of
//! one structure drawn in each, for slides and graphical abstracts. A click gives the
//! structures the selection touches (every structure with nothing selected) that design, as
//! one undo step ([`Command::ApplyDesign`]).
//!
//! The pictures are drawn as the fragment palette's are ([`super::fragments::thumbnail_scene`])
//! and the canvas paints a structure, so each shows the design as it will look. Their names
//! are the designs' own, in English, in every language: they name a style, as a font's name
//! does.

use std::collections::HashSet;
use std::sync::OnceLock;

use chembuider_rs::config::StyleConfig;
use chembuider_rs::molecule::design::{DESIGNS, Design};
use chembuider_rs::molecule::{BondOrder, Molecule};
use chembuider_rs::render::{DisplayList, RenderOpts};
use egui::{Color32, Rect, Sense, vec2};

use super::Command;
use super::appearance::Selection;

/// The size of one design's picture.
const PICTURE: egui::Vec2 = vec2(118.0, 92.0);
/// How many designs a row of the grid holds.
const COLUMNS: usize = 4;

/// What the デザイン submenu shows: what a design applies to, then the designs.
pub fn items(ui: &mut egui::Ui, selection: Option<Selection>, out: &mut Vec<Command>) {
    let applies = match selection {
        Some(s) if s.everything => Some(t!("format.design_scope_all")),
        Some(s) if s.structure => Some(t!("format.design_scope_selection")),
        _ => None,
    };
    ui.weak(applies.unwrap_or(t!("format.shadow_scope_none")));
    ui.weak(t!("format.design_hint"));
    ui.add_enabled_ui(applies.is_some(), |ui| {
        egui::Grid::new("designs")
            .spacing(vec2(6.0, 6.0))
            .show(ui, |ui| {
                for (i, design) in DESIGNS.iter().enumerate() {
                    if tile(ui, design).clicked() {
                        out.push(Command::ApplyDesign(design.id));
                        ui.close();
                    }
                    if (i + 1) % COLUMNS == 0 {
                        ui.end_row();
                    }
                }
            });
    });
}

/// One design: its picture over its number and name, as a button.
fn tile(ui: &mut egui::Ui, design: &Design) -> egui::Response {
    let caption = format!("{:02} {}", design.number, design.name);
    let height = PICTURE.y + ui.text_style_height(&egui::TextStyle::Small) + 6.0;
    let (rect, response) = ui.allocate_exact_size(vec2(PICTURE.x, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        let picture = Rect::from_min_size(rect.min, PICTURE);
        picture_of(ui, picture, design);
        let stroke = if response.hovered() {
            visuals.bg_stroke
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke
        };
        ui.painter()
            .rect_stroke(picture, 4.0, stroke, egui::StrokeKind::Inside);
        ui.painter().text(
            egui::pos2(rect.center().x, picture.max.y + 3.0),
            egui::Align2::CENTER_TOP,
            caption,
            egui::TextStyle::Small.resolve(ui.style()),
            visuals.text_color(),
        );
    }
    response.on_hover_text(design.name)
}

/// [`sample`] in `design`, drawn in `rect` on white.
fn picture_of(ui: &egui::Ui, rect: Rect, design: &Design) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, Color32::WHITE);
    let mut mol = sample().clone();
    let atoms: HashSet<u32> = mol.atoms.iter().map(|a| a.id).collect();
    design.apply(&mut mol, &atoms, true);
    let style = StyleConfig::default();
    let Some((_, scene)) = super::fragments::thumbnail_scene(&mol, rect, &style, &painter) else {
        return;
    };
    let list = DisplayList::from_scene(&scene, &RenderOpts::default());
    chembuider_rs::render::egui::paint(&painter, &list, |_| None);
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
    use chembuider_rs::molecule::StrokeLook;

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
                .all(|b| b.look == StrokeLook::Chalk)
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
                .all(|b| b.look == StrokeLook::Plain)
        );
        let unknown = appearance::run(&mut editor, &Command::ApplyDesign("no_such_design"));
        assert_eq!(unknown, Some(t!("format.status.design_unchanged")));
    }

    /// Every design's picture is drawn without a panic, in a menu as it opens.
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
