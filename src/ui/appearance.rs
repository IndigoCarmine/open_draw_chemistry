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
//! to, the colour or width is only remembered, for the next time. Each submenu opens on the
//! selection's own colour, width or shadow; where the selection has none, or several (混在, said
//! so under the colour), on the one last chosen. A ring is filled or cleared
//! only through a selection, never through the atom last drawn or hovered (the editor's
//! hotspot), so both menus offer it only while atoms or bonds are selected. Line and text
//! colours are opaque: CDX and CDXML keep no opacity for them, so a translucent one would not
//! survive saving.

use chembuider_rs::ChemStructEditor;
use chembuider_rs::molecule::design::{ColorStyle, PresetDesign};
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
use super::page_objects;

/// The line widths offered next to the number, in points: ChemDraw's (ACS) 0.6 and wider ones.
const WIDTHS: [f32; 4] = [Bond::DEFAULT_WIDTH, 1.0, 1.5, 2.0];

/// The width of a number field in the submenus.
const FIELD: f32 = 110.0;

/// The line widths the width slider spans, in points: the useful ones (ChemDraw's 0.6 and the
/// usual bold widths), about 0.025 pt per point of the pointer across the field. A width outside
/// it, within [`Bond::WIDTH_RANGE`], can still be typed. A straight span rather than a curved
/// one, so the slider's middle is the middle of the widths.
pub const WIDTH_SLIDER: std::ops::RangeInclusive<f32> = 0.3..=3.0;

/// The colour of a line or label with none of its own (the style's black).
const INK: [u8; 4] = [0, 0, 0, 255];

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
    /// What the submenus last took from the selection.
    #[serde(skip)]
    follow: Following,
    /// The controls of the right panel's デザイン tab.
    #[serde(skip)]
    pub(crate) design: super::design_panel::DesignDraft,
}

/// What a control shows: the selection's value where it has one, else the value last chosen.
#[derive(Debug, Clone, Default, PartialEq)]
struct Follow<T> {
    /// The selection's value the control last followed (`None` before it is first shown).
    seen: Option<Option<Value<T>>>,
    /// The value last chosen in the control, for a selection without one.
    used: Option<T>,
}

impl<T: Copy + PartialEq> Follow<T> {
    /// What the control showing `shown` is to show now that the selection's value is
    /// `current`: on a change of it, the selection's value, or with none (or mixed) the value
    /// last chosen. `None` to leave it as it is.
    fn next(&mut self, current: Option<Value<T>>, shown: T) -> Option<T> {
        let used = *self.used.get_or_insert(shown);
        if self.seen == Some(current) {
            return None;
        }
        self.seen = Some(current);
        let next = match current {
            Some(Value::Same(value)) => value,
            _ => used,
        };
        (next != shown).then_some(next)
    }

    /// `value` was chosen in the control.
    fn chose(&mut self, value: T) {
        self.used = Some(value);
    }
}

/// What each submenu follows.
#[derive(Debug, Clone, Default, PartialEq)]
struct Following {
    ring_fill: Follow<[u8; 4]>,
    line: Follow<[u8; 4]>,
    text: Follow<[u8; 4]>,
    width: Follow<f32>,
}

/// The colour `choice` shows, following the selection's `current` (see [`Follow::next`]).
/// Returns whether the selection's colours are mixed.
fn follow_color(
    choice: &mut ColorChoice,
    follow: &mut Follow<[u8; 4]>,
    current: Option<Value<[u8; 4]>>,
) -> bool {
    if let Some(rgba) = follow.next(current, choice.rgba) {
        *choice = rgba.into();
    }
    matches!(current, Some(Value::Mixed))
}

/// The colour of a line or label as shown: its own, or the style's black.
fn inked(value: Option<Value<Option<[u8; 4]>>>) -> Option<Value<[u8; 4]>> {
    value.map(|v| v.map(|c| c.unwrap_or(INK)))
}

/// Under a colour whose selection's colours differ.
fn mixed_hint(ui: &mut egui::Ui, mixed: bool) {
    if mixed {
        ui.weak(t!("format.mixed_hint"));
    }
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
            follow: Following::default(),
            design: Default::default(),
        }
    }
}

impl Appearance {
    /// The デザイン tab's controls and the eyedropper, together (its colour controls pick
    /// with it).
    pub(crate) fn design_and_eyedropper(
        &mut self,
    ) -> (&mut super::design_panel::DesignDraft, &mut Eyedropper) {
        (&mut self.design, &mut self.eyedropper)
    }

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
            ColorTarget::Design(target) => self.design.picked(target, rgb, out),
            ColorTarget::RingFill => {
                self.ring_fill.set_rgb(rgb);
                self.follow.ring_fill.chose(self.ring_fill.rgba);
                out.push(Command::FillRing(self.ring_fill.rgba));
            }
            ColorTarget::Line => {
                self.line.rgba = [r, g, b, 255];
                self.line.set_rgb(rgb);
                self.follow.line.chose(self.line.rgba);
                out.push(Command::LineColor(Some(self.line.rgba)));
            }
            ColorTarget::Text => {
                self.text.rgba = [r, g, b, 255];
                self.text.set_rgb(rgb);
                self.follow.text.chose(self.text.rgba);
                out.push(Command::TextColor(Some(self.text.rgba)));
            }
            ColorTarget::Shadow => {
                let draft = &mut self.shadow;
                draft.color.set_rgb(rgb);
                draft.shadow.color = [r, g, b, draft.shadow.color[3]];
                if selection.has_structures() {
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
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Selection {
    /// The shadow of the structures a shadow would be given (`selected_shadow`).
    pub shadow: Option<Shadow>,
    /// Nothing is selected, so a shadow goes to every structure.
    pub everything: bool,
    /// Atoms or bonds are selected: there is a ring to fill or clear, and structures for a
    /// shadow.
    pub structure: bool,
    /// A layout frame is selected: a shadow or a design goes to the structures in it.
    pub frame: bool,
    /// The colours and widths of what the submenus would change, which they open on.
    pub colors: Colors,
    /// The arrows, shapes and texts selected on the page.
    pub objects: page_objects::Chosen,
}

impl Selection {
    pub fn of(editor: &ChemStructEditor) -> Self {
        Self {
            shadow: editor.selected_shadow(),
            everything: nothing_selected(editor),
            structure: structure_selected(editor),
            frame: editor
                .selected_layout()
                .is_some_and(|f| f.cells.iter().any(|c| !c.atoms.is_empty())),
            colors: Colors::of(editor),
            objects: page_objects::Chosen::of(editor),
        }
    }

    /// Whether there are structures a shadow or a design would go to.
    pub fn has_structures(self) -> bool {
        self.everything || self.structure || self.frame
    }
}

/// The line and text colours of what the selection would colour (`None` for the style's), for
/// the toolbar and the submenus: no value where nothing selected takes that colour.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Colors {
    /// Of the bonds and shapes [`ChemStructEditor::set_selected_bond_color`] colours.
    pub line: Option<Value<Option<[u8; 4]>>>,
    /// The line widths of those bonds, in points (`None` for the style's).
    pub width: Option<Value<Option<f32>>>,
    /// Of the atom labels and texts [`ChemStructEditor::set_selected_text_color`] colours.
    pub text: Option<Value<Option<[u8; 4]>>>,
    /// Of the ring fills [`ChemStructEditor::clear_selected_ring_fill`] would take away: those
    /// within the selected atoms (a selected bond counts as its two), else those holding all
    /// of them.
    pub fill: Option<Value<[u8; 4]>>,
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
        // Black is a shape's style's, as it is a bond's.
        let shapes = editor
            .selected_shapes()
            .map(|s| Some(s.color()).filter(|c| *c != [0, 0, 0, 255]));
        let mut sel: Vec<u32> = atoms.iter().copied().collect();
        for b in editor.molecule.bonds.iter() {
            if editor.selected_bonds.contains(&b.id) {
                sel.extend([b.begin, b.end]);
            }
        }
        sel.sort_unstable();
        sel.dedup();
        let fills = &editor.molecule.ring_fills;
        let inside = |ring: &[u32]| ring.iter().all(|a| sel.binary_search(a).is_ok());
        let holds = |ring: &[u32]| sel.iter().all(|a| ring.contains(a));
        let within = sel.len() >= 2 && fills.iter().any(|f| inside(&f.atoms));
        let fill = fills
            .iter()
            .filter(|f| {
                !sel.is_empty()
                    && if within {
                        inside(&f.atoms)
                    } else {
                        holds(&f.atoms)
                    }
            })
            .map(|f| f.color);
        Self {
            line: Value::of(bonds.iter().map(|b| b.color).chain(shapes)),
            width: Value::of(bonds.iter().map(|b| b.width)),
            text: Value::of(labels.chain(texts)),
            fill: Value::of(fill),
        }
    }
}

/// Whether nothing at all is selected, a layout frame neither: what a command for the selection
/// takes as the whole drawing.
pub fn nothing_selected(editor: &ChemStructEditor) -> bool {
    editor.selected_atoms.is_empty()
        && editor.selected_bonds.is_empty()
        && editor.selected_objects.is_empty()
        && editor.selected_layout().is_none()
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
                fill_ring_items(ui, appearance, selection, out)
            });
            clear_fill_item(ui, out);
        });
        ui.separator();
        submenu_picking(ui, t!("format.line_color"), picking, |ui| {
            line_color_items(ui, appearance, selection, out)
        });
        submenu_picking(ui, t!("format.line_width"), picking, |ui| {
            line_width_items(ui, appearance, selection, out)
        });
        submenu_picking(ui, t!("format.text_color"), picking, |ui| {
            text_color_items(ui, appearance, selection, out)
        });
        ui.separator();
        submenu_picking(ui, t!("format.shadow"), picking, |ui| {
            shadow_items(ui, appearance, selection, out);
        });
        submenu(ui, t!("format.design"), |ui| {
            super::designs::items(ui, selection, out)
        });
        ui.separator();
        page_objects::items(ui, selection.map(|s| s.objects), out);
    });
}

/// What 環を塗りつぶす shows: the colour, which fills the selected rings as it is chosen, and
/// the button that fills them with it as it is.
pub fn fill_ring_items(
    ui: &mut egui::Ui,
    appearance: &mut Appearance,
    selection: Option<Selection>,
    out: &mut Vec<Command>,
) {
    ui.weak(t!("format.fill_ring_hint"));
    let choice = &mut appearance.ring_fill;
    let follow = &mut appearance.follow.ring_fill;
    let current = selection.and_then(|s| s.colors.fill);
    let mixed = follow_color(choice, follow, current);
    if let Some(change) = choice.ui(ui, true, ColorTarget::RingFill, &mut appearance.eyedropper) {
        follow.chose(choice.rgba);
        out.push(change.command(Command::FillRing(choice.rgba)));
    }
    mixed_hint(ui, mixed);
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
pub fn line_color_items(
    ui: &mut egui::Ui,
    appearance: &mut Appearance,
    selection: Option<Selection>,
    out: &mut Vec<Command>,
) {
    ui.weak(t!("format.line_color_hint"));
    let choice = &mut appearance.line;
    let follow = &mut appearance.follow.line;
    let mixed = follow_color(choice, follow, inked(selection.and_then(|s| s.colors.line)));
    if let Some(change) = choice.ui(ui, false, ColorTarget::Line, &mut appearance.eyedropper) {
        follow.chose(choice.rgba);
        out.push(change.command(Command::LineColor(Some(choice.rgba))));
    }
    mixed_hint(ui, mixed);
    action(
        ui,
        t!("format.default_color"),
        Command::LineColor(None),
        out,
    );
}

/// What 線の太さ shows: common widths and the width in points, applied to the selected bonds as
/// they are chosen, or the style's width.
pub fn line_width_items(
    ui: &mut egui::Ui,
    appearance: &mut Appearance,
    selection: Option<Selection>,
    out: &mut Vec<Command>,
) {
    ui.weak(t!("format.line_width_hint"));
    let follow = &mut appearance.follow.width;
    let current = selection
        .and_then(|s| s.colors.width)
        .map(|v| v.map(|w| w.unwrap_or(Bond::DEFAULT_WIDTH)));
    if let Some(width) = follow.next(current, appearance.line_width) {
        appearance.line_width = width;
    }
    ui.horizontal(|ui| {
        for width in WIDTHS {
            let chosen = (appearance.line_width - width).abs() < 1e-3;
            if ui.selectable_label(chosen, points(width)).clicked() {
                appearance.line_width = width;
                follow.chose(width);
                out.push(Command::LineWidth(Some(width)));
            }
        }
    });
    let range = *Bond::WIDTH_RANGE.start()..=*Bond::WIDTH_RANGE.end();
    let (_, change) = HoverSlider::new(t!("format.width"), &mut appearance.line_width, range)
        .slider_range(WIDTH_SLIDER)
        .decimals(2)
        .suffix(" pt")
        .width(FIELD)
        .show(ui);
    if let Some(change) = change {
        follow.chose(appearance.line_width);
        out.push(change.command(Command::LineWidth(Some(appearance.line_width))));
    }
    if matches!(current, Some(Value::Mixed)) {
        ui.weak(t!("format.mixed_hint"));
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
pub fn text_color_items(
    ui: &mut egui::Ui,
    appearance: &mut Appearance,
    selection: Option<Selection>,
    out: &mut Vec<Command>,
) {
    ui.weak(t!("format.text_color_hint"));
    let choice = &mut appearance.text;
    let follow = &mut appearance.follow.text;
    let mixed = follow_color(choice, follow, inked(selection.and_then(|s| s.colors.text)));
    if let Some(change) = choice.ui(ui, false, ColorTarget::Text, &mut appearance.eyedropper) {
        follow.chose(choice.rgba);
        out.push(change.command(Command::TextColor(Some(choice.rgba))));
    }
    mixed_hint(ui, mixed);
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
    let structures = selection.is_some_and(Selection::has_structures);
    ui.weak(match selection {
        Some(s) if s.everything => t!("format.shadow_scope_all"),
        Some(s) if s.has_structures() => t!("format.shadow_scope_selection"),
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
        Command::ApplyDesign(id) => match PresetDesign::by_id(id) {
            Some(design) if editor.apply_design(design) => t!("format.status.design_applied"),
            _ => t!("format.status.design_unchanged"),
        },
        Command::ApplyLineStyle(style) => match editor.apply_line_style(style) {
            true => t!("format.status.line_style_applied"),
            false => t!("format.status.style_unchanged"),
        },
        Command::Design(change) => super::design_panel::run(editor, change),
        Command::Layout(id, change) => super::layout_panel::run(editor, id, change),
        Command::ArrowGap(points) => match editor.set_arrow_gap(points) {
            true => t!("layout_panel.status.changed"),
            false => t!("layout_panel.status.unchanged"),
        },
        Command::ApplyColorStyle(id) => match ColorStyle::by_id(id) {
            Some(style) if editor.apply_color_style(style) => {
                t!("format.status.color_style_applied")
            }
            _ => t!("format.status.style_unchanged"),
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
            // Shortcuts are named as on Windows and Linux, whatever the tests run on.
            ctx.set_os(egui::os::OperatingSystem::Nix);
            Self {
                ctx,
                last: None,
                // As wide as the app's window opens: room for the whole format section.
                size: vec2(1280.0, 900.0),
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

        /// Where the last frame's widgets labelled `label` are, in layout order.
        pub fn all_pos(&self, label: &str) -> Vec<egui::Pos2> {
            let of = self.nodes().into_iter();
            of.filter(|n| n.label() == Some(label))
                .filter_map(|n| n.bounds())
                .map(|b| egui::pos2((b.x0 + b.x1) as f32 * 0.5, (b.y0 + b.y1) as f32 * 0.5))
                .collect()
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

        /// Where the first widget labelled `text`, or label showing it, is.
        pub fn text_pos(&self, text: &str) -> egui::Pos2 {
            self.pos_where(&format!("widget or label {text:?}"), |n| {
                n.label() == Some(text) || n.value() == Some(text)
            })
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

        /// The last frame's tabs (those of [`crate::ui::panel::tabs`]) in layout order: each
        /// one's label, whether it is the current one and whether it can be clicked.
        pub fn tabs(&self) -> Vec<(String, bool, bool)> {
            self.nodes()
                .into_iter()
                .filter(|n| n.role() == egui::accesskit::Role::Tab)
                .map(|n| {
                    (
                        n.label().unwrap_or_default().to_owned(),
                        n.toggled() == Some(egui::accesskit::Toggled::True),
                        !n.is_disabled(),
                    )
                })
                .collect()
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

    /// A selected layout frame is a selection: a shadow goes to the structures in it, and there is
    /// no ring to fill.
    #[test]
    fn a_selected_frame_is_not_nothing() {
        use chembuider_rs::molecule::LayoutKind;
        let (mut editor, id) = crate::ui::layout_panel::tests::framed(2, LayoutKind::Row);
        let selection = Selection::of(&editor);
        assert!(!selection.everything && !selection.structure);
        assert!(selection.frame && selection.has_structures());
        editor.remove_layout(id);
        let selection = Selection::of(&editor);
        assert!(selection.everything && !selection.frame);
    }

    /// A click on a swatch in the 環を塗りつぶす submenu fills at once with that colour, the
    /// opacity chosen staying, and leaves the submenu open; its button fills with the colour as
    /// it is.
    #[test]
    fn the_fill_ring_submenu_fills_with_the_chosen_colour() {
        let mut appearance = Appearance::default();
        let out = std::cell::RefCell::new(Vec::new());
        let selection = Some(Selection {
            objects: page_objects::Chosen::default(),
            shadow: None,
            everything: false,
            structure: true,
            frame: false,
            colors: Colors::default(),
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
            objects: page_objects::Chosen::default(),
            shadow: None,
            everything: true,
            structure: false,
            frame: false,
            colors: Colors::default(),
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
            objects: page_objects::Chosen::default(),
            structure: true,
            frame: false,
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
            objects: page_objects::Chosen::default(),
            shadow: None,
            everything: false,
            structure: false,
            frame: false,
            colors: Colors::default(),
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
            objects: page_objects::Chosen::default(),
            structure: true,
            frame: false,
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
            objects: page_objects::Chosen::default(),
            shadow: None,
            everything: false,
            structure: true,
            frame: false,
            colors: Colors::default(),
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
            objects: page_objects::Chosen::default(),
            shadow: None,
            everything: false,
            structure: true,
            frame: false,
            colors: Colors::default(),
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

    /// The menu with the 書式 items as `selection` has them, `submenu` hovered open, then
    /// `click`ed on if given: the commands, and the labels shown before the click.
    fn open(
        appearance: &mut Appearance,
        selection: Selection,
        submenu: &str,
        click: Option<&str>,
    ) -> (Vec<Command>, Vec<String>) {
        let mut out = Vec::new();
        let mut h = Harness::new();
        // In a block: `show` borrows `out`.
        let labels = {
            let mut show = |ui: &mut egui::Ui| {
                ui.menu_button("Format", |ui| {
                    items(ui, appearance, Some(selection), &mut out)
                });
            };
            h.frame(Vec::new(), &mut show);
            h.click("Format", &mut show);
            h.hover(submenu, &mut show);
            let labels = h.labels();
            if let Some(label) = click {
                h.click(label, &mut show);
            }
            labels
        };
        (out, labels)
    }

    /// Each submenu opens on the selection's colour or width (the style's where it has none
    /// of its own); with nothing to take one from, or several (said so), on the one last
    /// chosen.
    #[test]
    fn the_submenus_open_on_the_selection_s_values() {
        let line = t!("format.line_color");
        let with = |colors: Colors| Selection {
            structure: true,
            frame: false,
            colors,
            ..Selection::default()
        };
        let lines = |v| {
            with(Colors {
                line: v,
                ..Colors::default()
            })
        };
        let green = [22, 163, 74, 255];
        let red = Appearance::default().line.rgba;
        let mut appearance = Appearance::default();

        open(
            &mut appearance,
            lines(Some(Value::Same(Some(green)))),
            line,
            None,
        );
        assert_eq!(appearance.line.rgba, green, "the selection's colour");
        open(&mut appearance, lines(Some(Value::Same(None))), line, None);
        assert_eq!(appearance.line.rgba, [0, 0, 0, 255], "the style's black");
        open(&mut appearance, lines(None), line, None);
        assert_eq!(
            appearance.line.rgba, red,
            "nothing to colour: the one last chosen"
        );
        let (_, labels) = open(&mut appearance, lines(Some(Value::Mixed)), line, None);
        assert_eq!(appearance.line.rgba, red, "mixed: the one last chosen");
        assert!(labels.iter().any(|l| l == t!("format.mixed_hint")));

        // A colour chosen for a green selection is the one shown for none afterwards.
        let purple = [147, 51, 234, 255];
        let (out, labels) = open(
            &mut appearance,
            lines(Some(Value::Same(Some(green)))),
            line,
            Some("#9333EA"),
        );
        assert_eq!(out, [Command::LineColor(Some(purple))]);
        assert!(!labels.iter().any(|l| l == t!("format.mixed_hint")));
        open(&mut appearance, lines(None), line, None);
        assert_eq!(appearance.line.rgba, purple);

        // Text colours alike; widths, the style's 0.6 pt for none of their own.
        let texts = with(Colors {
            text: Some(Value::Same(Some(green))),
            ..Colors::default()
        });
        open(&mut appearance, texts, t!("format.text_color"), None);
        assert_eq!(appearance.text.rgba, green);
        let width = t!("format.line_width");
        let widths = |v| {
            with(Colors {
                width: v,
                ..Colors::default()
            })
        };
        open(
            &mut appearance,
            widths(Some(Value::Same(Some(1.5)))),
            width,
            None,
        );
        assert_eq!(appearance.line_width, 1.5);
        open(
            &mut appearance,
            widths(Some(Value::Same(None))),
            width,
            None,
        );
        assert_eq!(appearance.line_width, Bond::DEFAULT_WIDTH);
        open(&mut appearance, widths(None), width, None);
        assert_eq!(appearance.line_width, Appearance::default().line_width);

        // A ring fill, with its opacity.
        let fill = [1, 2, 3, 40];
        let filled = with(Colors {
            fill: Some(Value::Same(fill)),
            ..Colors::default()
        });
        open(&mut appearance, filled, t!("format.fill_ring"), None);
        assert_eq!(appearance.ring_fill.rgba, fill);
    }

    /// The width slider spans the useful widths finely; typing reaches the library's range.
    #[test]
    fn the_width_slider_spans_the_useful_widths() {
        assert!(WIDTH_SLIDER.contains(&Bond::DEFAULT_WIDTH));
        assert!(Bond::WIDTH_RANGE.contains(WIDTH_SLIDER.start()));
        assert!(Bond::WIDTH_RANGE.contains(WIDTH_SLIDER.end()));
        let per_point = (WIDTH_SLIDER.end() - WIDTH_SLIDER.start()) / FIELD;
        assert!(
            per_point <= 0.025,
            "{per_point} pt per point of the pointer"
        );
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
