//! The デザイン tab of the right panel: a preset design to start from, then every setting of
//! a design, finely, for the structures the selection touches (every structure when nothing is
//! selected):
//!
//! - プリセット: the preset designs, as in the 書式 → デザイン menu;
//! - 線: the line style, the line width, the values the style is tuned by (its wobble, grain,
//!   density, …, [`LineStyle::params`]) and another of its random variations;
//! - 色: the lines' colour, each element's label colour, a gradient across the structure, and
//!   a marker's band under the lines;
//! - 影・グロー: the structure's shadow (a glow when it is not moved), as in the 書式 menu;
//! - ラベル: bold and the font.
//!
//! Each control opens on the structures' own value (or the last one chosen where theirs differ)
//! and changes them as it is changed: a click is one undo step, and a drag one undo step however
//! many frames it changes the drawing in (`super::live`). The changes are
//! [`Command::Design`]s, carried out by [`DesignChange::apply`].

use std::collections::BTreeMap;

use chembuider_rs::ChemStructEditor;
use chembuider_rs::molecule::design::{Accent, paint};
use chembuider_rs::molecule::elements::{atomic_number, symbol};
use chembuider_rs::molecule::{Bond, LineParams, LineStyle, Param};
use chembuider_rs::widget::fonts::FontName;

use super::Command;
use super::appearance::{Appearance, Selection, shadow_items};
use super::color_edit::ColorChoice;
use super::eyedropper::ColorTarget;
use super::format_bar::Value;
use super::hover_slider::HoverSlider;
use crate::widgets::button::Button;

/// The fonts offered for the labels, after the document's own.
const FONTS: [&str; 8] = [
    "Arial",
    "Helvetica",
    "Segoe UI",
    "Calibri",
    "Times New Roman",
    "Georgia",
    "Yu Gothic",
    "Meiryo",
];

/// The width of a number field.
const FIELD: f32 = 110.0;

/// One change the デザイン tab makes to the structures the selection touches.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DesignChange {
    /// The bonds' line width, in points.
    Width(f32),
    /// The values the bonds' line style is tuned by.
    Params(LineParams),
    /// The bonds' colour.
    Ink([u8; 4]),
    /// The colour of the labels of this element.
    LabelColor(&'static str, [u8; 4]),
    /// The bonds' and labels' colours, from the first (left) to the second (right).
    Gradient([u8; 4], [u8; 4]),
    /// A marker's band under the bonds, or none.
    Underlay(Option<[u8; 4]>),
    /// The labels bold or not.
    Bold(bool),
    /// The labels' font (`None`: the document's).
    Font(Option<&'static str>),
}

/// Which colour of the デザイン tab the eyedropper picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DesignColor {
    Ink,
    Label(&'static str),
    GradientFrom,
    GradientTo,
    Underlay,
}

impl DesignChange {
    /// Make this change to the structures the selection touches (or every structure), as one
    /// undo step. Returns whether anything changed.
    pub fn apply(self, editor: &mut ChemStructEditor) -> bool {
        let inside = |atoms: &std::collections::HashSet<u32>, b: &Bond| {
            atoms.contains(&b.begin) && atoms.contains(&b.end)
        };
        editor.format_structures(|mol, atoms| {
            let before = (mol.atoms.clone(), mol.bonds.clone());
            match self {
                DesignChange::Width(w) => {
                    let range = Bond::WIDTH_RANGE;
                    let w = w.clamp(*range.start(), *range.end());
                    mol.bonds
                        .iter_mut()
                        .filter(|b| inside(atoms, b))
                        .for_each(|b| b.width = Some(w));
                }
                DesignChange::Params(p) => {
                    mol.bonds
                        .iter_mut()
                        .filter(|b| inside(atoms, b))
                        .for_each(|b| b.line_params = p);
                }
                DesignChange::Ink(c) => {
                    mol.bonds
                        .iter_mut()
                        .filter(|b| inside(atoms, b))
                        .for_each(|b| b.color = Some(c));
                }
                DesignChange::LabelColor(element, c) => {
                    for a in mol
                        .atoms
                        .iter_mut()
                        .filter(|a| atoms.contains(&a.id) && a.element == element)
                    {
                        a.color = Some(c);
                    }
                }
                DesignChange::Gradient(from, to) => {
                    paint(mol, atoms, from, Accent::Gradient { from, to });
                }
                DesignChange::Underlay(u) => {
                    mol.bonds
                        .iter_mut()
                        .filter(|b| inside(atoms, b))
                        .for_each(|b| b.underlay = u);
                }
                DesignChange::Bold(bold) => {
                    mol.atoms
                        .iter_mut()
                        .filter(|a| atoms.contains(&a.id))
                        .for_each(|a| a.label_style.bold = bold);
                }
                DesignChange::Font(font) => {
                    let font = font.map(FontName::new);
                    mol.atoms
                        .iter_mut()
                        .filter(|a| atoms.contains(&a.id))
                        .for_each(|a| a.label_style.font = font);
                }
            }
            (mol.atoms.as_slice(), mol.bonds.as_slice())
                != (before.0.as_slice(), before.1.as_slice())
        })
    }
}

/// The design settings of the structures the selection touches, each the same throughout
/// them or differing.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignState {
    pub line_style: Value<LineStyle>,
    pub width: Value<f32>,
    pub params: Value<LineParams>,
    pub ink: Value<[u8; 4]>,
    /// Each element other than carbon and hydrogen, by its symbol: its labels' colour.
    pub labels: BTreeMap<&'static str, Value<[u8; 4]>>,
    pub underlay: Value<Option<[u8; 4]>>,
    pub bold: Value<bool>,
    pub font: Value<Option<FontName>>,
}

impl DesignState {
    /// The settings of the structures the selection touches; `None` when there are none (an
    /// empty drawing, or only page objects selected).
    pub fn of(editor: &ChemStructEditor) -> Option<Self> {
        let atoms = editor.styled_atoms();
        let mol = &editor.molecule;
        let bonds: Vec<&Bond> = mol
            .bonds
            .iter()
            .filter(|b| atoms.contains(&b.begin) && atoms.contains(&b.end))
            .collect();
        let in_scope: Vec<_> = mol.atoms.iter().filter(|a| atoms.contains(&a.id)).collect();
        if in_scope.is_empty() {
            return None;
        }
        const BLACK: [u8; 4] = [0, 0, 0, 255];
        let mut labels: BTreeMap<&'static str, Vec<[u8; 4]>> = BTreeMap::new();
        for a in &in_scope {
            if a.element == "C" || a.element == "H" {
                continue;
            }
            if let Some(element) = atomic_number(&a.element).and_then(symbol) {
                labels
                    .entry(element)
                    .or_default()
                    .push(a.color.unwrap_or(BLACK));
            }
        }
        // A drawing of one atom has no bonds: its line settings are the defaults.
        Some(Self {
            line_style: Value::of(bonds.iter().map(|b| b.line_style))
                .unwrap_or(Value::Same(LineStyle::Plain)),
            width: Value::of(bonds.iter().map(|b| b.width.unwrap_or(Bond::DEFAULT_WIDTH)))
                .unwrap_or(Value::Same(Bond::DEFAULT_WIDTH)),
            params: Value::of(bonds.iter().map(|b| b.line_params))
                .unwrap_or(Value::Same(LineParams::default())),
            ink: Value::of(bonds.iter().map(|b| b.color.unwrap_or(BLACK)))
                .unwrap_or(Value::Same(BLACK)),
            labels: labels
                .into_iter()
                .filter_map(|(e, colours)| Some((e, Value::of(colours)?)))
                .collect(),
            underlay: Value::of(bonds.iter().map(|b| b.underlay)).unwrap_or(Value::Same(None)),
            bold: Value::of(in_scope.iter().map(|a| a.label_style.bold))
                .unwrap_or(Value::Same(false)),
            font: Value::of(in_scope.iter().map(|a| a.label_style.font))
                .unwrap_or(Value::Same(None)),
        })
    }
}

/// What the controls of the デザイン tab hold between frames: each value as last shown, and
/// the structures' value it last took (a control takes the structures' value when theirs
/// changes, and keeps its own while they differ).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DesignDraft {
    width: f32,
    params: LineParams,
    ink: ColorChoice,
    labels: BTreeMap<&'static str, ColorChoice>,
    from: ColorChoice,
    to: ColorChoice,
    underlay: ColorChoice,
    seen: Option<DesignState>,
}

/// `draft` taking `current` when it differs from `seen`'s and is the same throughout.
fn follow<T: Copy + PartialEq>(draft: &mut T, seen: Option<Value<T>>, current: Value<T>) {
    if seen != Some(current)
        && let Value::Same(v) = current
    {
        *draft = v;
    }
}

/// [`follow`] for a colour control.
fn follow_colour(draft: &mut ColorChoice, seen: Option<Value<[u8; 4]>>, current: Value<[u8; 4]>) {
    if seen != Some(current)
        && let Value::Same(v) = current
        && draft.rgba != v
    {
        *draft = v.into();
    }
}

impl DesignDraft {
    /// The controls take the structures' values that have changed since the last frame.
    fn follow(&mut self, state: &DesignState) {
        let seen = self.seen.take();
        follow(&mut self.width, seen.as_ref().map(|s| s.width), state.width);
        follow(
            &mut self.params,
            seen.as_ref().map(|s| s.params),
            state.params,
        );
        follow_colour(&mut self.ink, seen.as_ref().map(|s| s.ink), state.ink);
        for (&element, &value) in &state.labels {
            let choice = self
                .labels
                .entry(element)
                .or_insert_with(|| [0, 0, 0, 255].into());
            follow_colour(
                choice,
                seen.as_ref().and_then(|s| s.labels.get(element).copied()),
                value,
            );
        }
        if seen.as_ref().map(|s| s.underlay) != Some(state.underlay)
            && let Value::Same(Some(u)) = state.underlay
        {
            self.underlay = u.into();
        }
        if self.underlay.rgba == [0, 0, 0, 0] {
            self.underlay = [110, 206, 186, 110].into();
        }
        if self.from.rgba == [0, 0, 0, 0] {
            self.from = [16, 38, 102, 255].into();
            self.to = [32, 170, 214, 255].into();
        }
        self.seen = Some(state.clone());
    }

    /// A colour picked from the canvas for `target`: the control takes it, and the structures
    /// do too (but for a gradient's ends, which wait for 適用).
    pub fn picked(&mut self, target: DesignColor, rgb: [u8; 3], out: &mut Vec<Command>) {
        let [r, g, b] = rgb;
        let opaque = [r, g, b, 255];
        match target {
            DesignColor::Ink => {
                self.ink = opaque.into();
                out.push(Command::Design(DesignChange::Ink(opaque)));
            }
            DesignColor::Label(element) => {
                self.labels.insert(element, opaque.into());
                out.push(Command::Design(DesignChange::LabelColor(element, opaque)));
            }
            DesignColor::GradientFrom => self.from = opaque.into(),
            DesignColor::GradientTo => self.to = opaque.into(),
            DesignColor::Underlay => {
                self.underlay.set_rgb(rgb);
                out.push(Command::Design(DesignChange::Underlay(Some(
                    self.underlay.rgba,
                ))));
            }
        }
    }
}

/// The デザイン tab: what it applies to, and its sections (the tab is its heading).
pub fn panel(
    ui: &mut egui::Ui,
    editor: &ChemStructEditor,
    appearance: &mut Appearance,
    out: &mut Vec<Command>,
) {
    let Some(state) = DesignState::of(editor) else {
        ui.weak(t!("design_panel.nothing"));
        return;
    };
    let selection = Selection::of(editor);
    ui.weak(if selection.everything {
        t!("format.design_scope_all")
    } else {
        t!("format.design_scope_selection")
    });
    ui.add_space(4.0);

    egui::CollapsingHeader::new(t!("design_panel.presets"))
        .default_open(true)
        .show(ui, |ui| {
            ui.weak(t!("design_panel.presets_hint"));
            // As many to a row as the panel's width takes.
            let size = egui::vec2(84.0, 64.0);
            let columns = ((ui.available_width() + 6.0) / (size.x + 6.0))
                .floor()
                .max(1.0) as usize;
            super::designs::presets(ui, "panel_presets", size, columns, out);
        });
    let draft = &mut appearance.design;
    draft.follow(&state);

    egui::CollapsingHeader::new(t!("design_panel.line"))
        .default_open(true)
        .show(ui, |ui| {
            line_section(ui, &state, draft, out);
        });
    egui::CollapsingHeader::new(t!("design_panel.colors"))
        .default_open(true)
        .show(ui, |ui| {
            colour_section(ui, &state, appearance, out);
        });
    egui::CollapsingHeader::new(t!("design_panel.shadow"))
        .default_open(false)
        .show(ui, |ui| {
            shadow_items(ui, appearance, Some(selection), out);
        });
    egui::CollapsingHeader::new(t!("design_panel.labels"))
        .default_open(false)
        .show(ui, |ui| {
            label_section(ui, &state, out);
        });
}

/// A mixed value's hint under its control.
fn mixed<T>(ui: &mut egui::Ui, value: Value<T>) {
    if matches!(value, Value::Mixed) {
        ui.weak(t!("format.mixed_hint"));
    }
}

/// 線: the style, the width, the style's values and its variation.
fn line_section(
    ui: &mut egui::Ui,
    state: &DesignState,
    draft: &mut DesignDraft,
    out: &mut Vec<Command>,
) {
    let shown = match state.line_style {
        Value::Same(style) => style.title(),
        Value::Mixed => t!("format_bar.mixed"),
    };
    egui::ComboBox::from_label(t!("format.line_style"))
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for style in LineStyle::ALL {
                let chosen = state.line_style == Value::Same(style);
                if ui.selectable_label(chosen, style.title()).clicked() && !chosen {
                    out.push(Command::ApplyLineStyle(style));
                }
            }
        });

    let range = *Bond::WIDTH_RANGE.start()..=*Bond::WIDTH_RANGE.end();
    let (_, change) = HoverSlider::new(t!("format.width"), &mut draft.width, range)
        .slider_range(0.3..=4.0)
        .decimals(2)
        .suffix(" pt")
        .width(FIELD)
        .show(ui);
    if let Some(change) = change {
        out.push(change.command(Command::Design(DesignChange::Width(draft.width))));
    }
    mixed(ui, state.width);

    let Value::Same(style) = state.line_style else {
        return;
    };
    if !style.params().is_empty() || style.varies() {
        ui.add_space(4.0);
        ui.weak(t!("design_panel.tuning", style = style.title()));
    }
    for &param in style.params() {
        let mut value = param.get(&draft.params);
        let (suffix, decimals) = if param == Param::NibAngle {
            ("°", 0)
        } else {
            (" ×", 2)
        };
        let (_, change) = HoverSlider::new(param_name(param), &mut value, param.range())
            .decimals(decimals)
            .suffix(suffix)
            .width(FIELD)
            .show(ui);
        if let Some(change) = change {
            param.set(&mut draft.params, value);
            out.push(change.command(Command::Design(DesignChange::Params(draft.params))));
        }
    }
    ui.horizontal(|ui| {
        if style.varies() {
            ui.label(t!("design_panel.variation", n = draft.params.variation + 1));
            if ui
                .add(Button::new(t!("design_panel.reroll")))
                .on_hover_text(t!("design_panel.reroll_tip"))
                .clicked()
            {
                draft.params.variation = draft.params.variation.wrapping_add(1);
                out.push(Command::Design(DesignChange::Params(draft.params)));
            }
        }
        if !draft.params.is_default() && ui.add(Button::new(t!("design_panel.reset"))).clicked() {
            draft.params = LineParams::default();
            out.push(Command::Design(DesignChange::Params(draft.params)));
        }
    });
    mixed(ui, state.params);
}

/// 色: the lines' colour, each element's labels, a gradient and a marker's band.
fn colour_section(
    ui: &mut egui::Ui,
    state: &DesignState,
    appearance: &mut Appearance,
    out: &mut Vec<Command>,
) {
    let (draft, eyedropper) = appearance.design_and_eyedropper();
    egui::CollapsingHeader::new(t!("design_panel.ink"))
        .default_open(true)
        .show(ui, |ui| {
            if let Some(change) =
                draft
                    .ink
                    .ui(ui, false, ColorTarget::Design(DesignColor::Ink), eyedropper)
            {
                out.push(change.command(Command::Design(DesignChange::Ink(draft.ink.rgba))));
            }
            mixed(ui, state.ink);
        });
    for (&element, &value) in &state.labels {
        let header = t!("design_panel.label_color", element = element);
        egui::CollapsingHeader::new(header)
            .id_salt(("design_label", element))
            .show(ui, |ui| {
                let choice = draft
                    .labels
                    .entry(element)
                    .or_insert_with(|| [0, 0, 0, 255].into());
                if let Some(change) = choice.ui(
                    ui,
                    false,
                    ColorTarget::Design(DesignColor::Label(element)),
                    eyedropper,
                ) {
                    out.push(change.command(Command::Design(DesignChange::LabelColor(
                        element,
                        choice.rgba,
                    ))));
                }
                mixed(ui, value);
            });
    }
    egui::CollapsingHeader::new(t!("design_panel.gradient")).show(ui, |ui| {
        ui.weak(t!("design_panel.gradient_hint"));
        ui.label(t!("design_panel.gradient_from"));
        let from = draft.from.ui(
            ui,
            false,
            ColorTarget::Design(DesignColor::GradientFrom),
            eyedropper,
        );
        ui.label(t!("design_panel.gradient_to"));
        let to = draft.to.ui(
            ui,
            false,
            ColorTarget::Design(DesignColor::GradientTo),
            eyedropper,
        );
        let _ = (from, to);
        if ui
            .add(Button::new(t!("design_panel.gradient_apply")))
            .clicked()
        {
            out.push(Command::Design(DesignChange::Gradient(
                draft.from.rgba,
                draft.to.rgba,
            )));
        }
    });
    egui::CollapsingHeader::new(t!("design_panel.underlay")).show(ui, |ui| {
        let current = match state.underlay {
            Value::Same(u) => u.is_some(),
            Value::Mixed => false,
        };
        let mut on = current;
        if ui
            .checkbox(&mut on, t!("design_panel.underlay_on"))
            .changed()
        {
            out.push(Command::Design(DesignChange::Underlay(
                on.then_some(draft.underlay.rgba),
            )));
        }
        if let Some(change) = draft.underlay.ui(
            ui,
            true,
            ColorTarget::Design(DesignColor::Underlay),
            eyedropper,
        ) {
            out.push(change.command(Command::Design(DesignChange::Underlay(Some(
                draft.underlay.rgba,
            )))));
        }
        mixed(ui, state.underlay);
    });
}

/// ラベル: bold and the font.
fn label_section(ui: &mut egui::Ui, state: &DesignState, out: &mut Vec<Command>) {
    let mut bold = matches!(state.bold, Value::Same(true));
    if ui.checkbox(&mut bold, t!("design_panel.bold")).changed() {
        out.push(Command::Design(DesignChange::Bold(bold)));
    }
    mixed(ui, state.bold);
    let shown = match state.font {
        Value::Same(Some(font)) => font.as_str(),
        Value::Same(None) => t!("design_panel.font_default"),
        Value::Mixed => t!("format_bar.mixed"),
    };
    egui::ComboBox::from_label(t!("design_panel.font"))
        .selected_text(shown)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(
                    state.font == Value::Same(None),
                    t!("design_panel.font_default"),
                )
                .clicked()
            {
                out.push(Command::Design(DesignChange::Font(None)));
            }
            for font in FONTS {
                let chosen = state.font == Value::Same(Some(FontName::new(font)));
                if ui.selectable_label(chosen, font).clicked() {
                    out.push(Command::Design(DesignChange::Font(Some(font))));
                }
            }
        });
}

/// A tuning value's name.
pub fn param_name(param: Param) -> &'static str {
    match param {
        Param::Wobble => t!("design_panel.param.wobble"),
        Param::Roughness => t!("design_panel.param.roughness"),
        Param::Grain => t!("design_panel.param.grain"),
        Param::Density => t!("design_panel.param.density"),
        Param::Dryness => t!("design_panel.param.dryness"),
        Param::Taper => t!("design_panel.param.taper"),
        Param::NibAngle => t!("design_panel.param.nib_angle"),
        Param::Contrast => t!("design_panel.param.contrast"),
    }
}

/// Carry out a デザイン tab change on `editor`: the status-bar message.
pub fn run(editor: &mut ChemStructEditor, change: DesignChange) -> &'static str {
    if change.apply(editor) {
        t!("design_panel.status.changed")
    } else {
        t!("design_panel.status.unchanged")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::appearance;

    /// Each change reaches the structures the selection touches, as one undo step.
    #[test]
    fn changes_format_the_structures_one_undo_step_each() {
        let mut editor = ChemStructEditor::default();
        let (_, oh, _) = appearance::tests::phenol(&mut editor);
        let state = DesignState::of(&editor).unwrap();
        assert_eq!(state.line_style, Value::Same(LineStyle::Plain));
        assert!(state.labels.contains_key("O"), "{:?}", state.labels);

        assert!(DesignChange::Width(1.5).apply(&mut editor));
        assert!(editor.molecule.bonds.iter().all(|b| b.width == Some(1.5)));
        let tuned = LineParams {
            wobble: 2.0,
            ..Default::default()
        };
        assert!(DesignChange::Params(tuned).apply(&mut editor));
        assert!(editor.molecule.bonds.iter().all(|b| b.line_params == tuned));
        assert!(DesignChange::LabelColor("O", [200, 0, 0, 255]).apply(&mut editor));
        assert_eq!(
            editor.molecule.atom_by_id(oh).unwrap().color,
            Some([200, 0, 0, 255])
        );
        assert!(
            editor
                .molecule
                .atoms
                .iter()
                .filter(|a| a.element == "C")
                .all(|a| a.color.is_none())
        );
        assert!(DesignChange::Underlay(Some([1, 2, 3, 100])).apply(&mut editor));
        assert!(DesignChange::Bold(true).apply(&mut editor));
        assert!(DesignChange::Font(Some("Georgia")).apply(&mut editor));
        assert!(
            !DesignChange::Font(Some("Georgia")).apply(&mut editor),
            "nothing more to change"
        );

        let state = DesignState::of(&editor).unwrap();
        assert_eq!(state.width, Value::Same(1.5));
        assert_eq!(state.params, Value::Same(tuned));
        assert_eq!(state.underlay, Value::Same(Some([1, 2, 3, 100])));
        assert_eq!(state.bold, Value::Same(true));
        assert_eq!(state.labels["O"], Value::Same([200, 0, 0, 255]));

        editor.undo();
        assert!(
            editor
                .molecule
                .atoms
                .iter()
                .all(|a| a.label_style.font.is_none()),
            "the font taken back alone"
        );
        assert!(editor.molecule.atoms.iter().any(|a| a.label_style.bold));

        assert!(DesignChange::Gradient([0, 0, 0, 255], [0, 0, 255, 255]).apply(&mut editor));
        let blues: std::collections::HashSet<u8> = editor
            .molecule
            .bonds
            .iter()
            .map(|b| b.color.unwrap()[2])
            .collect();
        assert!(blues.len() > 2, "a gradient: {blues:?}");
        assert!(
            editor
                .molecule
                .bonds
                .iter()
                .all(|b| b.underlay == Some([1, 2, 3, 100])),
            "the band stays"
        );
    }

    /// The controls take the structures' values when those change, and keep their own while
    /// they differ.
    #[test]
    fn the_controls_follow_the_structures() {
        let mut editor = ChemStructEditor::default();
        appearance::tests::phenol(&mut editor);
        let mut draft = DesignDraft::default();
        draft.follow(&DesignState::of(&editor).unwrap());
        assert_eq!(draft.width, Bond::DEFAULT_WIDTH);
        DesignChange::Width(2.0).apply(&mut editor);
        draft.follow(&DesignState::of(&editor).unwrap());
        assert_eq!(draft.width, 2.0);
        // Mixed: the control keeps what it had.
        let first = editor.molecule.bonds[0].id;
        editor.molecule.bond_by_id_mut(first).unwrap().width = Some(0.6);
        draft.follow(&DesignState::of(&editor).unwrap());
        assert_eq!(draft.width, 2.0);
    }

    /// The panel draws for a drawing, and for none, without a panic.
    #[test]
    fn the_panel_draws() {
        let ctx = egui::Context::default();
        let mut appearance = Appearance::default();
        let mut out = Vec::new();
        for drawn in [false, true] {
            let mut editor = ChemStructEditor::default();
            if drawn {
                appearance::tests::phenol(&mut editor);
                DesignChange::Params(LineParams::default()).apply(&mut editor);
                editor.apply_line_style(LineStyle::Pencil);
            }
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                panel(ui, &editor, &mut appearance, &mut out)
            });
            output.textures_delta.clear();
        }
        assert!(out.is_empty(), "nothing changes without a click");
    }
}
