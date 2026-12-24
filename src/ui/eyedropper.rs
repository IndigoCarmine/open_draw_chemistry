//! The eyedropper (スポイト) of the colour controls: a click on its button and the canvas
//! takes its next click for the colour drawn there, which goes to the colour being edited (and
//! so, applied as it is, to the selection). The canvas draws nothing and selects nothing with
//! that click. The pointer is a crosshair over the canvas meanwhile, with the colour under it
//! beside it; Escape, a second click on the button or the closing of its popover gives up.
//!
//! The colour is what is drawn at the point, read from the drawing rather than from the
//! screen's pixels, so a thin line gives its own colour, not one blended with the paper's: a
//! text on the page, an atom's label, a bond, a ring's fill, or else the white of the page.
//! Shadows are not picked (the page's white is). Colours outside the window are not picked.

use chembuider_rs::ChemStructEditor;
use egui::{Color32, Pos2, Sense, Stroke, Ui, vec2};

use super::Command;
use super::appearance::{Appearance, Selection};

/// What a picked colour is for: the colour control the eyedropper was started from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorTarget {
    /// A colour of the right panel's デザイン tab.
    Design(super::design_panel::DesignColor),
    RingFill,
    Line,
    Text,
    Shadow,
}

/// Whether, and for what, a colour is being picked from the canvas.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Eyedropper {
    target: Option<ColorTarget>,
    /// The last frame its control was shown in.
    seen: u64,
}

impl Eyedropper {
    /// What the colour being picked is for, while one is.
    pub fn target(&self) -> Option<ColorTarget> {
        self.target
    }

    /// Start picking a colour for `target`, or stop if that is under way.
    pub fn toggle(&mut self, ctx: &egui::Context, target: ColorTarget) {
        if self.target == Some(target) {
            self.target = None;
        } else {
            self.target = Some(target);
            self.seen = ctx.cumulative_frame_nr();
        }
    }

    pub fn cancel(&mut self) {
        self.target = None;
    }

    /// Its control is shown this frame.
    pub fn mark_shown(&mut self, ctx: &egui::Context) {
        self.seen = ctx.cumulative_frame_nr();
    }

    /// At the start of a frame, before the popovers and the canvas: Escape gives up picking
    /// (taken here, so it neither closes the popover nor reaches the drawing), and so does its
    /// control being gone (its popover closed) since the last frame.
    pub fn begin_frame(&mut self, ctx: &egui::Context) {
        if self.target.is_none() {
            return;
        }
        let gone = self.seen + 1 < ctx.cumulative_frame_nr();
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if gone || escape {
            self.target = None;
        }
    }
}

const INK: [u8; 4] = [0, 0, 0, 255];
const PAPER: [u8; 4] = [255, 255, 255, 255];

/// The colour drawn at `screen` on the canvas centred at `center`, topmost first: a text on
/// the page, an atom's label, a bond, a ring's fill, or the page's white. What has no colour of
/// its own is drawn in the style's black.
pub fn color_at(editor: &ChemStructEditor, screen: Pos2, center: Pos2) -> [u8; 4] {
    let mol = &editor.molecule;
    if let Some(id) = editor.hit_test_object(screen, center)
        && let Some(object) = mol.object_by_id(id)
    {
        return object.as_text().and_then(|t| t.color).unwrap_or(INK);
    }
    // Only a label that is drawn: a carbon without one is where its bonds meet.
    if let Some(id) = editor.hit_test_atom(screen, center)
        && editor.label_rects().contains_key(&id)
        && let Some(atom) = mol.atom_by_id(id)
    {
        return atom.color.unwrap_or(INK);
    }
    if let Some(id) = editor.hit_test_bond(screen, center)
        && let Some(bond) = mol.bond_by_id(id)
    {
        return bond.color.unwrap_or(INK);
    }
    let inside = |polygon: &[Pos2]| {
        // Even–odd crossings of a ray to the right.
        let mut inside = false;
        for (k, a) in polygon.iter().enumerate() {
            let b = polygon[(k + 1) % polygon.len()];
            if (a.y > screen.y) != (b.y > screen.y) {
                let x = a.x + (screen.y - a.y) / (b.y - a.y) * (b.x - a.x);
                if screen.x < x {
                    inside = !inside;
                }
            }
        }
        inside
    };
    for fill in mol.ring_fills.iter().rev() {
        let polygon: Vec<Pos2> = fill
            .atoms
            .iter()
            .filter_map(|&id| mol.atom_by_id(id))
            .map(|a| editor.mol_to_screen(a.pos, center))
            .collect();
        if polygon.len() >= 3 && inside(&polygon) {
            return fill.color;
        }
    }
    PAPER
}

/// While a colour is being picked, the canvas (`rect`, where `editor` was just drawn) takes
/// the pointer: a crosshair with the colour under it, and a click gives that colour to what it
/// is being picked for. Over the canvas's own response, so the drawing tools see no click.
pub fn canvas(
    ui: &mut Ui,
    rect: egui::Rect,
    editor: &ChemStructEditor,
    appearance: &mut Appearance,
    out: &mut Vec<Command>,
) {
    let Some(target) = appearance.eyedropper.target() else {
        return;
    };
    let response = ui.interact(rect, ui.scope_id().with("odc_eyedropper"), Sense::click());
    let Some(at) = response.hover_pos() else {
        return;
    };
    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    let [r, g, b, a] = color_at(editor, at, rect.center());
    // The colour under the pointer, beside it.
    let chip = egui::Rect::from_min_size(at + vec2(14.0, 14.0), vec2(16.0, 16.0));
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("odc_eyedropper_chip"),
    ));
    painter.rect(
        chip,
        3.0,
        Color32::from_rgba_unmultiplied(r, g, b, a),
        Stroke::new(1.0, Color32::from_gray(90)),
        egui::StrokeKind::Outside,
    );
    if response.clicked() {
        appearance.eyedropper.cancel();
        appearance.picked(target, [r, g, b], Selection::of(editor), out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::appearance::tests::{Harness, phenol};

    /// A frame of the editor on a headless canvas, so the labels it draws are known.
    fn draw(editor: &mut ChemStructEditor, h: &mut Harness) -> egui::Rect {
        let mut rect = egui::Rect::NOTHING;
        h.frame(Vec::new(), |ui| rect = editor.show(ui).response.rect);
        rect
    }

    #[test]
    fn the_colour_is_that_of_what_is_drawn_there() {
        let mut editor = ChemStructEditor::default();
        let (ring, o, text) = phenol(&mut editor);
        let mut h = Harness::new();
        let rect = draw(&mut editor, &mut h);
        let center = rect.center();
        let at = |editor: &ChemStructEditor, pos: [f32; 2]| editor.mol_to_screen(pos, center);
        let mol = editor.molecule.clone();
        let pos = |id: u32| mol.atom_by_id(id).unwrap().pos;
        let midpoint = |a: u32, b: u32| {
            let (p, q) = (pos(a), pos(b));
            [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0]
        };
        let bond_mid = midpoint(ring[1], ring[2]);
        let o_pos = pos(o);
        let text_pos = mol.object_by_id(text).unwrap().as_text().unwrap().pos;

        // Nothing coloured: black ink on white paper.
        assert_eq!(color_at(&editor, at(&editor, bond_mid), center), INK);
        assert_eq!(color_at(&editor, at(&editor, [0.0, 0.0]), center), PAPER);
        assert_eq!(color_at(&editor, at(&editor, [20.0, 20.0]), center), PAPER);

        let red = [220, 38, 38, 255];
        let blue = [37, 99, 235, 255];
        let green = [22, 163, 74, 90];
        let purple = [147, 51, 234, 255];
        let bond = editor
            .molecule
            .bonds
            .iter()
            .position(|b| {
                [b.begin, b.end] == [ring[1], ring[2]] || [b.begin, b.end] == [ring[2], ring[1]]
            })
            .unwrap();
        editor.molecule.bonds[bond].color = Some(red);
        editor.molecule.atom_by_id_mut(o).unwrap().color = Some(blue);
        editor.molecule.set_ring_fill(ring.clone(), green);
        if let Some(chembuider_rs::molecule::PageObject::Text(t)) =
            editor.molecule.object_by_id_mut(text)
        {
            t.color = Some(purple);
        }
        draw(&mut editor, &mut h);
        assert_eq!(color_at(&editor, at(&editor, bond_mid), center), red);
        assert_eq!(color_at(&editor, at(&editor, o_pos), center), blue);
        assert_eq!(color_at(&editor, at(&editor, [0.0, 0.0]), center), green);
        assert_eq!(color_at(&editor, at(&editor, text_pos), center), purple);
        // A carbon has no label: its bonds are what is drawn there.
        let carbon = pos(ring[2]);
        assert_eq!(color_at(&editor, at(&editor, carbon), center), red);
    }

    #[test]
    fn escape_or_a_closed_popover_gives_up_picking() {
        let ctx = egui::Context::default();
        let frame = |events: Vec<egui::Event>, picker: &mut Eyedropper, shown: bool| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                picker.begin_frame(ui.ctx());
                if shown && picker.target().is_some() {
                    picker.mark_shown(ui.ctx());
                }
            });
            output.textures_delta.clear();
        };
        let mut picker = Eyedropper::default();
        picker.toggle(&ctx, ColorTarget::Line);
        for _ in 0..3 {
            frame(Vec::new(), &mut picker, true);
        }
        assert_eq!(picker.target(), Some(ColorTarget::Line));
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![escape], &mut picker, true);
        assert_eq!(picker.target(), None);

        picker.toggle(&ctx, ColorTarget::Shadow);
        frame(Vec::new(), &mut picker, true);
        frame(Vec::new(), &mut picker, false);
        frame(Vec::new(), &mut picker, false);
        assert_eq!(picker.target(), None, "the popover closed");
        picker.toggle(&ctx, ColorTarget::Shadow);
        picker.toggle(&ctx, ColorTarget::Shadow);
        assert_eq!(picker.target(), None, "a second click on the button");
    }
}
