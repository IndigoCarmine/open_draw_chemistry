//! 書式 of the structures: ring fills, line and text colours, line widths and drop shadows.
//!
//! The same items are in the menu bar's 書式 menu, the canvas's right-click menu and behind
//! the buttons of the toolbar's format section ([`super::format_bar`]). Each colour is picked
//! inside its submenu ([`super::color_edit`]: common colours, a colour square and hue bar, the
//! colour's code and the eyedropper) and every number is a [`HoverSlider`]. A change applies to
//! the selection as it is made, with no button to press: a click is one undo step, and a drag
//! or the typing in a field is one undo step however many frames it changes the drawing in
//! ([`super::live`]). The editor makes each change (`ChemStructEditor::fill_selected_ring` and
//! its siblings).
//!
//! What each change applies to is the editor's business: the selected ring atoms or bonds, the
//! selected bonds, the selected labels and texts, and for a shadow the structures the
//! selection touches (every structure when nothing is selected). With nothing a change applies
//! to, the colour or width is only remembered, for the next time. A ring is filled or cleared
//! only through a selection, never through the atom last drawn or hovered (the editor's
//! hotspot), so both menus offer it only while atoms or bonds are selected. Line and text
//! colours are opaque: CDX and CDXML keep no opacity for them, so a translucent one would not
//! survive saving.

use chembuider_rs::ChemStructEditor;
use chembuider_rs::molecule::{Bond, Shadow};
use egui::PopupCloseBehavior;
use egui::containers::menu::{MenuConfig, SubMenuButton};
use serde::{Deserialize, Serialize};

use super::Command;
pub use super::color_edit::{ColorChoice, hex};
use super::eyedropper::{ColorTarget, Eyedropper};
use super::format_bar::Value;
use super::hover_slider::HoverSlider;
use super::live::Change;

/// The line widths offered next to the number, in points: ChemDraw's (ACS) 0.6 and wider ones.
const WIDTHS: [f32; 4] = [Bond::DEFAULT_WIDTH, 1.0, 1.5, 2.0];

/// The width of a number field in the submenus.
const FIELD: f32 = 110.0;

/// A line width in points as it is shown: `0.6 pt`, `1 pt`, `1.25 pt`.
pub fn points(width: f32) -> String {
    format!("{} pt", (width * 100.0).round() / 100.0)
}

/// The colours last chosen (remembered with the app), the shadow being edited and the
/// eyedropper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub ring_fill: ColorChoice,
    pub line: ColorChoice,
    pub text: ColorChoice,
    /// The line width being chosen, in points.
    pub line_width: f32,
    #[serde(skip)]
    shadow: ShadowDraft,
    #[serde(skip)]
    pub(crate) eyedropper: Eyedropper,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            // A light blue the bonds still show through.
            ring_fill: [66, 133, 244, 90].into(),
            line: [220, 38, 38, 255].into(),
            text: [37, 99, 235, 255].into(),
            line_width: 1.0,
            shadow: ShadowDraft::default(),
            eyedropper: Eyedropper::default(),
        }
    }
}

impl Appearance {
    /// At the start of a frame, before the bars: see [`Eyedropper::begin_frame`].
    pub fn begin_frame(&mut self, ctx: &egui::Context) {
        self.eyedropper.begin_frame(ctx);
    }

    /// Whether a colour is being picked from the canvas: the submenus then stay open when the
    /// canvas is clicked.
    pub fn picking(&self) -> bool {
        self.eyedropper.target().is_some()
    }

    /// The colour `rgb` picked from the canvas for `target`: it becomes that control's colour
    /// (keeping a ring fill's or a shadow's opacity) and applies as a step of its own, as a
    /// click on a common colour would.
    pub fn picked(
        &mut self,
        target: ColorTarget,
        rgb: [u8; 3],
        selection: Selection,
        out: &mut Vec<Command>,
    ) {
        let [r, g, b] = rgb;
        match target {
            ColorTarget::RingFill => {
                self.ring_fill.set_rgb(rgb);
                out.push(Command::FillRing(self.ring_fill.rgba));
            }
            ColorTarget::Line => {
                self.line.rgba = [r, g, b, 255];
                self.line.set_rgb(rgb);
                out.push(Command::LineColor(Some(self.line.rgba)));
            }
            ColorTarget::Text => {
                self.text.rgba = [r, g, b, 255];
                self.text.set_rgb(rgb);
                out.push(Command::TextColor(Some(self.text.rgba)));
            }
            ColorTarget::Shadow => {
                let draft = &mut self.shadow;
                draft.color.set_rgb(rgb);
                draft.shadow.color = [r, g, b, draft.shadow.color[3]];
                if selection.everything || selection.structure {
                    out.push(Command::Shadow(Some(draft.shadow)));
                }
            }
        }
    }
}

/// The shadow the 影 submenu edits: the selection's own, followed as the selection's shadow
/// changes (another selection, an undo, a change made here).
#[derive(Debug, Clone, Default, PartialEq)]
struct ShadowDraft {
    shadow: Shadow,
    color: ColorChoice,
    /// The selection's shadow `shadow` was taken from.
    of: Option<Option<Shadow>>,
}

impl ShadowDraft {
    fn follow(&mut self, current: Option<Shadow>) {
        if self.of != Some(current) {
            self.shadow = current.unwrap_or_default();
            let [r, g, b, _] = self.shadow.color;
            // The same colour keeps the hue the colour controls hold for it (a grey's).
            if self.color.rgba != [r, g, b, 255] {
                self.color = [r, g, b, 255].into();
            }
            self.of = Some(current);
        }
    }
}

/// What the items need to know about the active editor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Selection {
    /// The shadow of the structures a shadow would be given (`selected_shadow`).
    pub shadow: Option<Shadow>,
    /// Nothing is selected, so a shadow goes to every structure.
    pub everything: bool,
    /// Atoms or bonds are selected: there is a ring to fill or clear, and structures for a
    /// shadow.
    pub structure: bool,
}

impl Selection {
    pub fn of(editor: &ChemStructEditor) -> Self {
        Self {
            shadow: editor.selected_shadow(),
            everything: editor.selected_atoms.is_empty()
                && editor.selected_bonds.is_empty()
                && editor.selected_objects.is_empty(),
            structure: structure_selected(editor),
        }
    }
}

/// The line and text colours of what the selection would colour (`None` for the style's), for
/// the toolbar: no value where nothing selected takes that colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colors {
    /// Of the bonds [`ChemStructEditor::set_selected_bond_color`] colours.
    pub line: Option<Value<Option<[u8; 4]>>>,
    /// The line widths of those bonds, in points (`None` for the style's).
    pub width: Option<Value<Option<f32>>>,
    /// Of the atom labels and texts [`ChemStructEditor::set_selected_text_color`] colours.
    pub text: Option<Value<Option<[u8; 4]>>>,
}

impl Colors {
    pub fn of(editor: &ChemStructEditor) -> Self {
        let atoms = &editor.selected_atoms;
        let bonds: Vec<&Bond> = editor
            .molecule
            .bonds
            .iter()
            .filter(|b| {
                editor.selected_bonds.contains(&b.id)
                    || (atoms.contains(&b.begin) && atoms.contains(&b.end))
            })
            .collect();
        let labels = editor
            .molecule
            .atoms
            .iter()
            .filter(|a| atoms.contains(&a.id))
            .map(|a| a.color);
        let texts = editor
            .molecule
            .objects
            .iter()
            .filter(|o| editor.selected_objects.contains(&o.id()))
            .filter_map(|o| o.as_text())
            .map(|t| t.color);
        Self {
            line: Value::of(bonds.iter().map(|b| b.color)),
            width: Value::of(bonds.iter().map(|b| b.width)),
            text: Value::of(labels.chain(texts)),
        }
    }
}

/// Whether atoms or bonds are selected.
fn structure_selected(editor: &ChemStructEditor) -> bool {
    !editor.selected_atoms.is_empty() || !editor.selected_bonds.is_empty()
}

/// Run `change` on the ring the selection picks out: false, doing nothing, when no atom or bond
/// is selected, and the hotspot (which only follows the cursor) set aside while it runs, so a
/// lone selected atom is not passed over for it.
fn on_selected_ring(
    editor: &mut ChemStructEditor,
    change: impl FnOnce(&mut ChemStructEditor) -> bool,
) -> bool {
    if !structure_selected(editor) {
        return false;
    }
    let hotspot = editor.hotspot_atom.take();
    let changed = change(editor);
    editor.hotspot_atom = hotspot;
    changed
}

/// How a popover of these items closes: on a click outside it, but not while a colour is being
/// picked from the canvas (`picking`), whose click is the eyedropper's.
pub fn close_behavior(picking: bool) -> PopupCloseBehavior {
    if picking {
        PopupCloseBehavior::IgnoreClicks
    } else {
        PopupCloseBehavior::CloseOnClickOutside
    }
}

/// A submenu that stays open while its controls are clicked and dragged.
pub fn submenu(ui: &mut egui::Ui, label: &str, content: impl FnOnce(&mut egui::Ui)) {
    submenu_picking(ui, label, false, content);
}

/// A [`submenu`] that also stays open (`picking`) while the canvas is clicked for a colour.
pub fn submenu_picking(
    ui: &mut egui::Ui,
    label: &str,
    picking: bool,
    content: impl FnOnce(&mut egui::Ui),
) {
    let config = MenuConfig::new().close_behavior(close_behavior(picking));
    SubMenuButton::new(label).config(config).ui(ui, content);
}

/// A menu button that runs `command` and closes the menu.
fn action(ui: &mut egui::Ui, label: &str, command: Command, out: &mut Vec<Command>) {
    if ui.button(label).clicked() {
        out.push(command);
        ui.close();
    }
}

/// The 書式 items, for the menu bar's 書式 menu and the canvas's menu; greyed out without a
/// document (`selection` is `None`). The toolbar's format section ([`super::format_bar`])
/// shows the same items behind its buttons.
pub fn items(
    ui: &mut egui::Ui,
    appearance: &mut Appearance,
    selection: Option<Selection>,
    out: &mut Vec<Command>,
) {
    let picking = appearance.picking();
    ui.add_enabled_ui(selection.is_some(), |ui| {
        let ring = selection.is_some_and(|s| s.structure);
        if selection.is_some() && !ring {
            ui.weak(t!("format.ring_needs_selection"));
        }
        ui.add_enabled_ui(ring, |ui| {
            submenu_picking(ui, t!("format.fill_ring"), picking, |ui| {
                fill_ring_items(ui, appearance, out)
            });
            clear_fill_item(ui, out);
        });
        ui.separator();
        submenu_picking(ui, t!("format.line_color"), picking, |ui| {
            line_color_items(ui, appearance, out)
        });
        submenu_picking(ui, t!("format.line_width"), picking, |ui| {
            line_width_items(ui, appearance, out)
        });
        submenu_picking(ui, t!("format.text_color"), picking, |ui| {
            text_color_items(ui, appearance, out)
        });
        ui.separator();
        submenu_picking(ui, t!("format.shadow"), picking, |ui| {
            shadow_items(ui, appearance, selection, out);
        });
    });
}

/// What 環を塗りつぶす shows: the colour, which fills the selected rings as it is chosen, and
/// the button that fills them with it as it is.
pub fn fill_ring_items(ui: &mut egui::Ui, appearance: &mut Appearance, out: &mut Vec<Command>) {
    ui.weak(t!("format.fill_ring_hint"));
    let choice = &mut appearance.ring_fill;
    if let Some(change) = choice.ui(ui, true, ColorTarget::RingFill, &mut appearance.eyedropper) {
        out.push(change.command(Command::FillRing(choice.rgba)));
    }
    action(
        ui,
        t!("format.fill"),
        Command::FillRing(appearance.ring_fill.rgba),
        out,
    );
}

/// 塗りつぶしを解除.
pub fn clear_fill_item(ui: &mut egui::Ui, out: &mut Vec<Command>) {
    action(ui, t!("format.clear_fill"), Command::ClearRingFill, out);
}

/// What 線の色 shows: the colour (opaque), applied to the selected bonds as it is chosen, or
/// the style's.
pub fn line_color_items(ui: &mut egui::Ui, appearance: &mut Appearance, out: &mut Vec<Command>) {
    ui.weak(t!("format.line_color_hint"));
    let choice = &mut appearance.line;
    if let Some(change) = choice.ui(ui, false, ColorTarget::Line, &mut appearance.eyedropper) {
        out.push(change.command(Command::LineColor(Some(choice.rgba))));
    }
    action(
        ui,
        t!("format.default_color"),
        Command::LineColor(None),
        out,
    );
}

/// What 線の太さ shows: common widths and the width in points, applied to the selected bonds as
/// they are chosen, or the style's width.
pub fn line_width_items(ui: &mut egui::Ui, appearance: &mut Appearance, out: &mut Vec<Command>) {
    ui.weak(t!("format.line_width_hint"));
    ui.horizontal(|ui| {
        for width in WIDTHS {
            let chosen = (appearance.line_width - width).abs() < 1e-3;
            if ui.selectable_label(chosen, points(width)).clicked() {
                appearance.line_width = width;
                out.push(Command::LineWidth(Some(width)));
            }
        }
    });
    let range = *Bond::WIDTH_RANGE.start()..=*Bond::WIDTH_RANGE.end();
    let (_, change) = HoverSlider::new(t!("format.width"), &mut appearance.line_width, range)
        .decimals(2)
        .suffix(" pt")
        .width(FIELD)
        .show(ui);
    if let Some(change) = change {
        out.push(change.command(Command::LineWidth(Some(appearance.line_width))));
    }
    action(
        ui,
        t!("format.default_width"),
        Command::LineWidth(None),
        out,
    );
}

/// What 文字の色 shows: the colour (opaque), applied to the selected labels and texts as it is
/// chosen, or the style's.
pub fn text_color_items(ui: &mut egui::Ui, appearance: &mut Appearance, out: &mut Vec<Command>) {
    ui.weak(t!("format.text_color_hint"));
    let choice = &mut appearance.text;
    if let Some(change) = choice.ui(ui, false, ColorTarget::Text, &mut appearance.eyedropper) {
        out.push(change.command(Command::TextColor(Some(choice.rgba))));
    }
    action(
        ui,
        t!("format.default_color"),
        Command::TextColor(None),
        out,
    );
}

/// What 影 shows; see [`shadow_draft_items`].
pub fn shadow_items(
    ui: &mut egui::Ui,
    appearance: &mut Appearance,
    selection: Option<Selection>,
    out: &mut Vec<Command>,
) {
    shadow_draft_items(
        ui,
        &mut appearance.shadow,
        &mut appearance.eyedropper,
        selection,
        out,
    );
}

/// The 影 submenu: on/off for the structures the selection touches, and the shadow's colour,
/// opacity, offset and blur, which start as theirs and apply to them as they are changed
/// (turning their shadow on).
fn shadow_draft_items(
    ui: &mut egui::Ui,
    draft: &mut ShadowDraft,
    eyedropper: &mut Eyedropper,
    selection: Option<Selection>,
    out: &mut Vec<Command>,
) {
    let current = selection.and_then(|s| s.shadow);
    draft.follow(current);
    // Page objects alone (texts, arrows) belong to no structure, so a shadow would change
    // nothing.
    let structures = selection.is_some_and(|s| s.everything || s.structure);
    ui.weak(match selection {
        Some(s) if s.everything => t!("format.shadow_scope_all"),
        Some(s) if s.structure => t!("format.shadow_scope_selection"),
        _ => t!("format.shadow_scope_none"),
    });
    let mut on = current.is_some();
    let checkbox = ui.add_enabled(
        structures,
        egui::Checkbox::new(&mut on, t!("format.shadow_on")),
    );
    if checkbox.changed() {
        out.push(Command::Shadow(on.then_some(draft.shadow)));
    }
    ui.separator();
    ui.add_enabled_ui(structures, |ui| {
        let mut change: Option<Change> = None;
        if let Some(c) = draft.color.ui(ui, false, ColorTarget::Shadow, eyedropper) {
            let [r, g, b, _] = draft.color.rgba;
            draft.shadow.color = [r, g, b, draft.shadow.color[3]];
            change = Some(c);
        }
        egui::Grid::new("odc_shadow_grid")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label(t!("format.shadow_opacity"));
                let mut opacity = draft.shadow.color[3] as f32 / 2.55;
                let label = t!("format.shadow_opacity");
                let (_, c) = HoverSlider::new(label, &mut opacity, 0.0..=100.0)
                    .decimals(0)
                    .suffix(" %")
                    .width(FIELD)
                    .show(ui);
                if let Some(c) = c {
                    draft.shadow.color[3] = (opacity * 2.55).round() as u8;
                    change = Some(c);
                }
                ui.end_row();
                let mut length = |ui: &mut egui::Ui, label: &str, value: &mut f32, range| {
                    ui.label(label);
                    let (_, c) = HoverSlider::new(label, value, range)
                        .decimals(2)
                        .width(FIELD)
                        .tip(t!("format.shadow_length_tip"))
                        .show(ui);
                    if c.is_some() {
                        change = c;
                    }
                    ui.end_row();
                };
                let [x, y] = &mut draft.shadow.offset;
                length(ui, t!("format.shadow_offset_x"), x, -3.0..=3.0);
                length(ui, t!("format.shadow_offset_y"), y, -3.0..=3.0);
                length(
                    ui,
                    t!("format.shadow_blur"),
                    &mut draft.shadow.blur,
                    0.0..=3.0,
                );
            });
        if let Some(change) = change {
            out.push(change.command(Command::Shadow(Some(draft.shadow))));
        }
    });
}

/// Carry out a 書式 command on `editor`. Returns the status-bar message, or `None` for a
/// command that is not a 書式 one.
pub fn run(editor: &mut ChemStructEditor, command: &Command) -> Option<&'static str> {
    let message = match *command {
        Command::FillRing(rgba) => {
            if on_selected_ring(editor, |e| e.fill_selected_ring(rgba)) {
                t!("format.status.ring_filled")
            } else {
                t!("format.status.no_ring")
            }
        }
        Command::ClearRingFill => {
            if on_selected_ring(editor, |e| e.clear_selected_ring_fill()) {
                t!("format.status.fill_cleared")
            } else {
                t!("format.status.no_fill")
            }
        }
        Command::LineColor(color) => {
            if editor.set_selected_bond_color(color) {
                t!("format.status.line_color_set")
            } else {
                t!("format.status.no_bonds")
            }
        }
        Command::LineWidth(width) => {
            if editor.set_selected_bond_width(width) {
                t!("format.status.line_width_set")
            } else {
                t!("format.status.no_bonds_width")
            }
        }
        Command::TextColor(color) => {
            if editor.set_selected_text_color(color) {
                t!("format.status.text_color_set")
            } else {
                t!("format.status.no_texts")
            }
        }
        Command::Shadow(shadow) => match (editor.set_shadow(shadow), shadow) {
            (true, Some(_)) => t!("format.status.shadow_set"),
            (true, None) => t!("format.status.shadow_removed"),
            (false, _) => t!("format.status.shadow_unchanged"),
        },
        _ => return None,
    };
    Some(message)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use chembuider_rs::BondOrder;
    use egui::vec2;

    /// Benzene with an OH on its first carbon, and a text.
    pub fn phenol(editor: &mut ChemStructEditor) -> (Vec<u32>, u32, u32) {
        let mol = &mut editor.molecule;
        let ring: Vec<u32> = (0..6)
            .map(|k| {
                let angle = k as f32 * std::f32::consts::TAU / 6.0;
                mol.add_atom("C".into(), [1.5 * angle.cos(), 1.5 * angle.sin()], 0)
            })
            .collect();
        for k in 0..6 {
            let order = if k % 2 == 0 {
                BondOrder::Double
            } else {
                BondOrder::Single
            };
            mol.add_bond(ring[k], ring[(k + 1) % 6], order);
        }
        let o = mol.add_atom("O".into(), [3.0, 0.0], 0);
        mol.add_bond(ring[0], o, BondOrder::Single);
        let text = mol.add_text([0.0, 4.0], "phenol");
        (ring, o, text)
    }

    /// The last frame's accessibility nodes in the order their widgets were laid out: depth
    /// first from the root, each node's children in the order they were added.
    ///
    /// The update's own list follows a hash map keyed by widget Ids, which egui hashes with
    /// `ahash`, so its order changes with the `ahash` version and with Ids that depend on the
    /// machine (such as the place of an installed font in the font list). Where two widgets
    /// share a label (a font among the recent ones and among all of them), the first in this
    /// order is the one laid out first, whatever the hasher.
    fn nodes_in_order(output: &egui::FullOutput) -> Vec<&egui::accesskit::Node> {
        let Some(update) = output.platform_output.accesskit_update.as_ref() else {
            return Vec::new();
        };
        let by_id: std::collections::HashMap<_, _> =
            update.nodes.iter().map(|(id, n)| (*id, n)).collect();
        let mut seen = std::collections::HashSet::new();
        let mut order = Vec::with_capacity(update.nodes.len());
        let mut stack: Vec<_> = update.tree.as_ref().map(|t| t.root).into_iter().collect();
        while let Some(id) = stack.pop() {
            let Some(node) = by_id.get(&id) else { continue };
            if seen.insert(id) {
                order.push(*node);
                stack.extend(node.children().iter().rev());
            }
        }
        // Any node the root does not reach, after the others.
        order.extend(
            update
                .nodes
                .iter()
                .filter(|(id, _)| !seen.contains(id))
                .map(|(_, n)| n),
        );
        order
    }

    fn center(node: &egui::accesskit::Node) -> Option<egui::Pos2> {
        let b = node.bounds()?;
        Some(egui::pos2(
            ((b.x0 + b.x1) / 2.0) as f32,
            ((b.y0 + b.y1) / 2.0) as f32,
        ))
    }

    /// Where the widget labelled `label` is in the last frame's accessibility tree: the first
    /// one laid out, if several are (see [`nodes_in_order`]).
    pub fn find(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        nodes_in_order(output)
            .into_iter()
            .find(|n| n.label() == Some(label))
            .and_then(center)
    }

    /// A headless egui context, clicked by the accessible labels of its widgets.
    pub struct Harness {
        pub ctx: egui::Context,
        pub last: Option<egui::FullOutput>,
        /// The screen's size.
        pub size: egui::Vec2,
    }

    impl Harness {
        pub fn new() -> Self {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            Self {
                ctx,
                last: None,
                size: vec2(1200.0, 900.0),
            }
        }

        /// One frame with `events`, drawing `content`.
        pub fn frame(&mut self, events: Vec<egui::Event>, content: impl FnMut(&mut egui::Ui)) {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, self.size);
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut output = self.ctx.run_ui(input, content);
            output.textures_delta.clear();
            self.last = Some(output);
        }

        pub fn pos(&self, label: &str) -> egui::Pos2 {
            self.last
                .as_ref()
                .and_then(|o| find(o, label))
                .unwrap_or_else(|| panic!("no widget labelled {label:?} in {:?}", self.labels()))
        }

        /// The last frame's nodes, in layout order (see [`nodes_in_order`]).
        fn nodes(&self) -> Vec<&egui::accesskit::Node> {
            self.last.as_ref().map(nodes_in_order).unwrap_or_default()
        }

        /// The last frame's (first) node labelled `label`.
        fn node(&self, label: &str) -> Option<&egui::accesskit::Node> {
            self.nodes().into_iter().find(|n| n.label() == Some(label))
        }

        /// The state of the toggle labelled `label`.
        pub fn toggled(&self, label: &str) -> Option<egui::accesskit::Toggled> {
            self.node(label)?.toggled()
        }

        /// Whether the widget labelled `label` is enabled.
        pub fn enabled(&self, label: &str) -> bool {
            !self
                .node(label)
                .unwrap_or_else(|| panic!("no widget labelled {label:?}"))
                .is_disabled()
        }

        /// Where the first widget `pred` picks (`what` it is, for the panic) is.
        fn pos_where(
            &self,
            what: &str,
            pred: impl Fn(&egui::accesskit::Node) -> bool,
        ) -> egui::Pos2 {
            self.nodes()
                .into_iter()
                .find(|n| pred(n))
                .and_then(center)
                .unwrap_or_else(|| panic!("no {what} in {:?}", self.labels()))
        }

        /// Where the combo box showing `value` is.
        pub fn value_pos(&self, value: &str) -> egui::Pos2 {
            self.pos_where(&format!("combo box showing {value:?}"), |n| {
                n.role() == egui::accesskit::Role::ComboBox && n.value() == Some(value)
            })
        }

        /// Where the text box with the placeholder `hint` is.
        pub fn hint_pos(&self, hint: &str) -> egui::Pos2 {
            self.pos_where(&format!("text box {hint:?}"), |n| {
                n.placeholder() == Some(hint)
            })
        }

        /// Type `text` into the focused widget and press Enter.
        pub fn type_text(&mut self, text: &str, mut content: impl FnMut(&mut egui::Ui)) {
            self.frame(vec![egui::Event::Text(text.to_owned())], &mut content);
            let enter = |pressed| egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![enter(true)], &mut content);
            self.frame(vec![enter(false)], &mut content);
            self.frame(Vec::new(), &mut content);
        }

        /// The labels of the last frame's widgets, and the texts of its labels.
        pub fn labels(&self) -> Vec<String> {
            self.nodes()
                .into_iter()
                // A label's text is its value.
                .filter_map(|n| n.label().or(n.value()).map(str::to_owned))
                .collect()
        }

        /// Hover the widget labelled `label` (opening a submenu) for a few frames.
        pub fn hover(&mut self, label: &str, mut content: impl FnMut(&mut egui::Ui)) {
            let pos = self.pos(label);
            for _ in 0..3 {
                self.frame(vec![egui::Event::PointerMoved(pos)], &mut content);
            }
        }

        /// Click the widget labelled `label`.
        pub fn click(&mut self, label: &str, content: impl FnMut(&mut egui::Ui)) {
            let pos = self.pos(label);
            self.click_at(pos, egui::PointerButton::Primary, content);
        }

        /// Click `button` at `pos`.
        pub fn click_at(
            &mut self,
            pos: egui::Pos2,
            button: egui::PointerButton,
            mut content: impl FnMut(&mut egui::Ui),
        ) {
            let press = |pressed| egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(pos)], &mut content);
            self.frame(vec![press(true)], &mut content);
            self.frame(vec![press(false)], &mut content);
            self.frame(Vec::new(), &mut content);
        }
    }

    /// A click on a swatch in the 環を塗りつぶす submenu fills at once with that colour, the
    /// opacity chosen staying, and leaves the submenu open; its button fills with the colour as
    /// it is.
    #[test]
    fn the_fill_ring_submenu_fills_with_the_chosen_colour() {
        let mut appearance = Appearance::default();
        let out = std::cell::RefCell::new(Vec::new());
        let selection = Some(Selection {
            shadow: None,
            everything: false,
            structure: true,
        });
        let mut h = Harness::new();
        let mut show = |ui: &mut egui::Ui| {
            ui.menu_button("Format", |ui| {
                items(ui, &mut appearance, selection, &mut out.borrow_mut())
            });
        };
        h.frame(Vec::new(), &mut show);
        h.click("Format", &mut show);
        h.hover(t!("format.fill_ring"), &mut show);
        h.click("#16A34A", &mut show);
        let green = Command::FillRing([22, 163, 74, 90]);
        assert_eq!(*out.borrow(), std::slice::from_ref(&green));
        h.click(t!("format.fill"), &mut show);
        assert_eq!(*out.borrow(), [green.clone(), green]);
        assert_eq!(appearance.ring_fill.rgba, [22, 163, 74, 90]);
    }

    /// The commands act on the editor as one undo step each, and say so in the status bar.
    #[test]
    fn the_commands_reach_the_editor() {
        let mut editor = ChemStructEditor::default();
        let (ring, o, text) = phenol(&mut editor);
        // Nothing selected: no ring to fill, no bonds or texts to colour.
        assert_eq!(
            run(&mut editor, &Command::FillRing([1, 2, 3, 4])),
            Some(t!("format.status.no_ring"))
        );
        assert_eq!(
            run(&mut editor, &Command::LineColor(Some([1, 2, 3, 255]))),
            Some(t!("format.status.no_bonds"))
        );
        assert!(editor.undo_stack.is_empty());

        editor.selected_atoms.extend(ring.iter().copied());
        assert_eq!(
            run(&mut editor, &Command::FillRing([1, 2, 3, 4])),
            Some(t!("format.status.ring_filled"))
        );
        assert_eq!(editor.molecule.ring_fills.len(), 1);
        assert_eq!(
            run(&mut editor, &Command::LineColor(Some([9, 9, 9, 255]))),
            Some(t!("format.status.line_color_set"))
        );
        assert_eq!(
            editor
                .molecule
                .bonds
                .iter()
                .filter(|b| b.color.is_some())
                .count(),
            6
        );
        editor.selected_atoms = [o].into();
        editor.selected_objects = [text].into();
        assert_eq!(
            run(&mut editor, &Command::TextColor(Some([0, 0, 255, 255]))),
            Some(t!("format.status.text_color_set"))
        );
        // The O's label is coloured, its bond is not.
        let atom = editor.molecule.atom_by_id(o).unwrap();
        assert_eq!(atom.color, Some([0, 0, 255, 255]));
        assert_eq!(
            editor
                .molecule
                .bonds
                .iter()
                .filter(|b| b.color.is_some())
                .count(),
            6
        );
        let shadow = Shadow::default();
        assert_eq!(
            run(&mut editor, &Command::Shadow(Some(shadow))),
            Some(t!("format.status.shadow_set"))
        );
        assert_eq!(editor.molecule.shadow_of(ring[3]), Some(shadow));
        assert_eq!(editor.undo_stack.len(), 4);
        assert_eq!(run(&mut editor, &Command::Undo), None);
    }

    /// A menu with the 書式 items as `selection` has them, and the commands a walk through it
    /// gives.
    fn walk(
        appearance: &mut Appearance,
        selection: Selection,
        steps: &[&str],
    ) -> (Vec<Command>, Vec<String>) {
        let mut out = Vec::new();
        let mut h = Harness::new();
        let mut show = |ui: &mut egui::Ui| {
            ui.menu_button("Format", |ui| {
                items(ui, appearance, Some(selection), &mut out)
            });
        };
        h.frame(Vec::new(), &mut show);
        h.click("Format", &mut show);
        let (last, through) = steps.split_last().unwrap();
        for step in through {
            h.hover(step, &mut show);
        }
        let labels = h.labels();
        h.click(last, &mut show);
        (out, labels)
    }

    /// A ring is filled or cleared only through a selection: with none the items are greyed out
    /// with a hint, and the commands leave the ring under the hotspot (the atom last drawn or
    /// hovered) alone; a lone selected atom wins over the hotspot.
    #[test]
    fn the_ring_items_need_a_selection() {
        let nothing = Selection {
            shadow: None,
            everything: true,
            structure: false,
        };
        let mut appearance = Appearance::default();
        let (out, labels) = walk(&mut appearance, nothing, &[t!("format.clear_fill")]);
        assert!(out.is_empty(), "{out:?}");
        assert!(
            labels
                .iter()
                .any(|l| l == t!("format.ring_needs_selection"))
        );
        let (out, _) = walk(&mut appearance, nothing, &[t!("format.fill_ring")]);
        assert!(out.is_empty(), "{out:?}");
        let ring = Selection {
            structure: true,
            everything: false,
            ..nothing
        };
        let (out, labels) = walk(&mut appearance, ring, &[t!("format.clear_fill")]);
        assert_eq!(out, [Command::ClearRingFill]);
        assert!(
            !labels
                .iter()
                .any(|l| l == t!("format.ring_needs_selection"))
        );

        let mut editor = ChemStructEditor::default();
        let (ring, o, _) = phenol(&mut editor);
        editor.hotspot_atom = Some(ring[2]);
        assert_eq!(
            run(&mut editor, &Command::FillRing([1, 2, 3, 4])),
            Some(t!("format.status.no_ring"))
        );
        assert!(editor.molecule.ring_fills.is_empty());
        editor.molecule.set_ring_fill(ring.clone(), [1, 2, 3, 4]);
        assert_eq!(
            run(&mut editor, &Command::ClearRingFill),
            Some(t!("format.status.no_fill"))
        );
        assert_eq!(editor.molecule.ring_fills.len(), 1);
        assert!(editor.undo_stack.is_empty());
        assert_eq!(editor.hotspot_atom, Some(ring[2]));

        // The hotspot on the O (on no ring) does not hide the selected ring atom.
        editor.hotspot_atom = Some(o);
        editor.selected_atoms = [ring[0]].into();
        assert_eq!(
            run(&mut editor, &Command::ClearRingFill),
            Some(t!("format.status.fill_cleared"))
        );
        assert!(editor.molecule.ring_fills.is_empty());
        assert_eq!(editor.hotspot_atom, Some(o));
    }

    /// With only texts selected the shadow submenu says what it needs, and offers nothing that
    /// would change nothing. With atoms selected, a colour chosen gives them a shadow at once.
    #[test]
    fn the_shadow_submenu_says_texts_cast_none() {
        let texts = Selection {
            shadow: None,
            everything: false,
            structure: false,
        };
        let mut appearance = Appearance::default();
        for item in [t!("format.shadow_on"), "#DC2626"] {
            let (out, labels) = walk(&mut appearance, texts, &[t!("format.shadow"), item]);
            assert!(out.is_empty(), "{item}: {out:?}");
            assert!(labels.iter().any(|l| l == t!("format.shadow_scope_none")));
            assert!(
                !labels
                    .iter()
                    .any(|l| l == t!("format.shadow_scope_selection"))
            );
        }
        let atoms = Selection {
            structure: true,
            ..texts
        };
        let (out, labels) = walk(&mut appearance, atoms, &[t!("format.shadow"), "#DC2626"]);
        let alpha = Shadow::default().color[3];
        let red = Shadow {
            color: [220, 38, 38, alpha],
            ..Shadow::default()
        };
        assert_eq!(out, [Command::Shadow(Some(red))]);
        assert!(
            labels
                .iter()
                .any(|l| l == t!("format.shadow_scope_selection"))
        );
    }

    /// Line and text colours are applied opaque, even with an opacity remembered.
    #[test]
    fn line_and_text_colours_are_opaque() {
        let selection = Selection {
            shadow: None,
            everything: false,
            structure: true,
        };
        let mut appearance = Appearance {
            line: [1, 2, 3, 100].into(),
            text: [4, 5, 6, 0].into(),
            ..Default::default()
        };
        let (line, _) = walk(
            &mut appearance,
            selection,
            &[t!("format.line_color"), "#16A34A"],
        );
        assert_eq!(line, [Command::LineColor(Some([22, 163, 74, 255]))]);
        let (text, _) = walk(
            &mut appearance,
            selection,
            &[t!("format.text_color"), "#9333EA"],
        );
        assert_eq!(text, [Command::TextColor(Some([147, 51, 234, 255]))]);
    }

    /// 線の太さ: a common width applies with a click; the button goes back to the style's
    /// width.
    #[test]
    fn a_line_width_applies_as_it_is_chosen() {
        let selection = Selection {
            shadow: None,
            everything: false,
            structure: true,
        };
        let mut appearance = Appearance::default();
        let (out, _) = walk(
            &mut appearance,
            selection,
            &[t!("format.line_width"), "1.5 pt"],
        );
        assert_eq!(out, [Command::LineWidth(Some(1.5))]);
        assert_eq!(appearance.line_width, 1.5);
        let (out, _) = walk(
            &mut appearance,
            selection,
            &[t!("format.line_width"), t!("format.default_width")],
        );
        assert_eq!(out, [Command::LineWidth(None)]);
    }

    /// The width goes to the selected bonds, as one undo step, and says so.
    #[test]
    fn a_line_width_reaches_the_selected_bonds() {
        let mut editor = ChemStructEditor::default();
        let (ring, ..) = phenol(&mut editor);
        assert_eq!(
            run(&mut editor, &Command::LineWidth(Some(1.5))),
            Some(t!("format.status.no_bonds_width"))
        );
        editor.selected_atoms = [ring[0], ring[1]].into();
        assert_eq!(
            run(&mut editor, &Command::LineWidth(Some(1.5))),
            Some(t!("format.status.line_width_set"))
        );
        let widths: Vec<Option<f32>> = editor.molecule.bonds.iter().map(|b| b.width).collect();
        assert_eq!(widths.iter().filter(|w| **w == Some(1.5)).count(), 1);
        assert_eq!(editor.undo_stack.len(), 1);
        assert_eq!(points(0.6), "0.6 pt");
        assert_eq!(points(1.0), "1 pt");
    }

    #[test]
    fn the_chosen_colours_are_remembered() {
        let appearance = Appearance {
            line: [1, 2, 3, 4].into(),
            ..Default::default()
        };
        let text = serde_json::to_string(&appearance).unwrap();
        let back: Appearance = serde_json::from_str(&text).unwrap();
        assert_eq!(back.line.rgba, [1, 2, 3, 4]);
        assert_eq!(back.ring_fill, Appearance::default().ring_fill);
        // An older save without them gets the defaults.
        let old: Appearance = serde_json::from_str("{}").unwrap();
        assert_eq!(old, Appearance::default());
    }

    /// The shadow controls start as the selection's shadow, and follow it when it changes.
    #[test]
    fn the_shadow_draft_follows_the_selection() {
        let mut draft = ShadowDraft::default();
        draft.follow(None);
        assert_eq!(draft.shadow, Shadow::default());
        draft.shadow.blur = 0.7;
        // The same selection keeps what the user is editing.
        draft.follow(None);
        assert_eq!(draft.shadow.blur, 0.7);
        let theirs = Shadow {
            color: [200, 0, 0, 50],
            offset: [0.5, -0.5],
            blur: 0.0,
        };
        draft.follow(Some(theirs));
        assert_eq!(draft.shadow, theirs);
        assert_eq!(draft.color.rgba, [200, 0, 0, 255]);
    }
}
