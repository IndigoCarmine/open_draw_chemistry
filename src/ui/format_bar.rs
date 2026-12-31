//! The toolbar's format section (書式), right of クリーンアップ: font, size, bold/italic,
//! sub/superscript and Symbol for texts, their alignment, then text and line colours, line width, ring fill and
//! shadow.
//!
//! It shows only with the drawing, always, its items greyed out (with the reason on hover)
//! where the selection has nothing they apply to. Each shows the selection's value, or
//! 混在 (mixed) where the selection differs. The text controls are [`super::text_format`]'s and
//! act through the editor as before: with nothing selected they set the format of new texts.
//! The colour, width, fill and shadow buttons open the items of the 書式 menu ([`super::appearance`]),
//! so they change exactly what the menu does.
//!
//! What does not fit the toolbar's width goes, whole groups from the right, into a "…" menu.
//! Each group's width is measured when it is drawn in the toolbar, so the fit follows the
//! language and the fonts.

use chembuider_rs::ChemStructEditor;
use chembuider_rs::widget::text_format::FormatChange;
use egui::{Color32, PopupCloseBehavior, Rect, Ui, vec2};

use super::Command;
use super::appearance::{self, Appearance, Colors, Selection};
use super::page_objects;
use super::text_format::{self, LabelState, TextFormatBar, TextSummary};
use crate::widgets::icons::{self, Frame, Icon, State};

/// One value over the selection: the same throughout it, or differing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value<T> {
    Same(T),
    Mixed,
}

impl<T> Value<T> {
    /// The value made by `f`, or still mixed.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Value<U> {
        match self {
            Value::Same(value) => Value::Same(f(value)),
            Value::Mixed => Value::Mixed,
        }
    }
}

impl<T: PartialEq> Value<T> {
    /// The value `values` share (`None` when there are none).
    pub fn of(values: impl IntoIterator<Item = T>) -> Option<Self> {
        let mut values = values.into_iter();
        let first = values.next()?;
        Some(if values.all(|v| v == first) {
            Value::Same(first)
        } else {
            Value::Mixed
        })
    }
}

/// What the section shows of the active editor.
#[derive(Debug, Clone, PartialEq)]
pub struct FormatState {
    pub text: TextSummary,
    pub label: LabelState,
    pub colors: Colors,
    pub selection: Selection,
}

impl FormatState {
    pub fn of(editor: &ChemStructEditor) -> Self {
        Self {
            text: TextSummary::of(editor),
            label: LabelState::of(editor),
            colors: Colors::of(editor),
            selection: Selection::of(editor),
        }
    }
}

/// The section's groups, in toolbar order; the last ones go into "…" first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    Font,
    Size,
    Style,
    Align,
    Colors,
    Structure,
}

const GROUPS: [Group; 6] = [
    Group::Font,
    Group::Size,
    Group::Style,
    Group::Align,
    Group::Colors,
    Group::Structure,
];

impl Group {
    /// A width to go by until the group has been drawn.
    fn estimate(self) -> f32 {
        match self {
            Group::Font => 176.0,
            Group::Size => 96.0,
            Group::Style => 164.0,
            Group::Align => 34.0,
            Group::Colors => 126.0,
            Group::Structure => 84.0,
        }
    }
}

/// The side of the "…" button.
pub(super) const MORE: f32 = 32.0;
/// A colour, fill or shadow button.
const BUTTON: egui::Vec2 = vec2(34.0, 32.0);
/// The side of the section's icons.
pub(super) const GLYPH: f32 = 18.0;

/// How many of the groups, `widths` wide in order with `spacing` between them, fit in
/// `available`: all, or as many as leave room for the "…" button.
fn fitting(widths: &[f32], available: f32, spacing: f32) -> usize {
    let total: f32 = widths.iter().map(|w| w + spacing).sum();
    if total <= available {
        return widths.len();
    }
    let room = available - MORE - spacing;
    let mut used = 0.0;
    widths
        .iter()
        .take_while(|w| {
            used += *w + spacing;
            used <= room
        })
        .count()
}

/// The section, for the active editor's `state` (`None` without a document, everything greyed
/// out). Text format changes become [`Command::TextFormat`]; the rest are the 書式 menu's.
/// Returns where it is in the toolbar, the "…" button included (not its popups).
pub fn show(
    ui: &mut Ui,
    state: Option<&FormatState>,
    bar: &mut TextFormatBar,
    appearance: &mut Appearance,
    out: &mut Vec<Command>,
) -> Rect {
    let enabled = state.is_some();
    let blank;
    let state = match state {
        Some(state) => state,
        None => {
            blank = FormatState::of(&ChemStructEditor::default());
            &blank
        }
    };
    let id = egui::Id::unique("odc_format_bar_widths");
    let mut widths: [f32; GROUPS.len()] = ui
        .data(|d| d.get_temp(id))
        .unwrap_or(GROUPS.map(Group::estimate));
    let shown = fitting(&widths, ui.available_width(), ui.spacing().item_spacing.x);
    let mut changes = Vec::new();
    let rect = ui
        .add_enabled_ui(enabled, |ui| {
            // The rows of buttons as high as the toolbar's own, or they would hang below it.
            let line = ui.spacing().interact_size.y;
            for (k, &group) in GROUPS[..shown].iter().enumerate() {
                let buttons = matches!(group, Group::Align | Group::Colors | Group::Structure);
                ui.spacing_mut().interact_size.y = if buttons { BUTTON.y } else { line };
                let response = ui
                    .horizontal(|ui| {
                        group_ui(ui, group, false, state, bar, appearance, &mut changes, out)
                    })
                    .response;
                widths[k] = response.rect.width();
            }
            if shown < GROUPS.len() {
                let more = icons::icon_button(
                    ui,
                    Icon::More,
                    vec2(MORE, MORE),
                    Frame::Flat,
                    false,
                    true,
                    t!("format_bar.more"),
                );
                let label = t!("format_bar.more");
                more.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
                egui::Popup::menu(&more)
                    .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        for &group in &GROUPS[shown..] {
                            ui.horizontal(|ui| {
                                group_ui(ui, group, true, state, bar, appearance, &mut changes, out)
                            });
                        }
                    });
            }
        })
        .response
        .on_disabled_hover_text(t!("format_bar.no_document"))
        .rect;
    ui.data_mut(|d| d.insert_temp(id, widths));
    out.extend(changes.into_iter().map(Command::TextFormat));
    rect
}

/// One group, in the toolbar or (`in_menu`) in the "…" menu.
#[allow(clippy::too_many_arguments)]
fn group_ui(
    ui: &mut Ui,
    group: Group,
    in_menu: bool,
    state: &FormatState,
    bar: &mut TextFormatBar,
    appearance: &mut Appearance,
    changes: &mut Vec<FormatChange>,
    out: &mut Vec<Command>,
) {
    // While a colour is picked from the canvas, the click there leaves the popover open.
    let picking = appearance.picking();
    let separate = |ui: &mut Ui| {
        if !in_menu {
            ui.separator();
        }
    };
    match group {
        Group::Font => {
            separate(ui);
            text_format::font_menu(ui, in_menu, &state.text, bar, changes);
        }
        Group::Size => text_format::size_menu(ui, in_menu, &state.text, bar, changes),
        Group::Style => {
            ui.spacing_mut().item_spacing.x = 2.0;
            text_format::style_toggles(ui, &state.text, changes);
            text_format::label_button(ui, in_menu, &state.label, changes, out);
        }
        Group::Align => {
            let align = state.selection.objects.align;
            let labels_only = state.text.only_labels();
            dropdown(
                ui,
                (in_menu, picking),
                t!("objects.align"),
                None,
                labels_only.then(|| t!("objects.align_not_for_labels")),
                page_objects::align_icon(align),
                |ui| page_objects::align_items(ui, align, out),
            );
        }
        Group::Colors => {
            separate(ui);
            let colors = state.colors;
            dropdown(
                ui,
                (in_menu, picking),
                t!("format.text_color"),
                colors.text.map(Shown::Color),
                (colors.text.is_none()).then(|| t!("format_bar.text_color_needs")),
                Icon::TextColor,
                |ui| appearance::text_color_items(ui, appearance, Some(state.selection), out),
            );
            dropdown(
                ui,
                (in_menu, picking),
                t!("format.line_color"),
                colors.line.map(Shown::Color),
                (colors.line.is_none()).then(|| t!("format_bar.line_color_needs")),
                Icon::LineColor,
                |ui| appearance::line_color_items(ui, appearance, Some(state.selection), out),
            );
            dropdown(
                ui,
                (in_menu, picking),
                t!("format.line_width"),
                colors.width.map(Shown::Width),
                (colors.width.is_none()).then(|| t!("format_bar.line_width_needs")),
                Icon::LineWidth,
                |ui| appearance::line_width_items(ui, appearance, Some(state.selection), out),
            );
        }
        Group::Structure => {
            let selection = state.selection;
            dropdown(
                ui,
                (in_menu, picking),
                t!("format.fill_ring"),
                None,
                (!selection.structure).then(|| t!("format.ring_needs_selection")),
                Icon::RingFill,
                |ui| {
                    appearance::fill_ring_items(ui, appearance, Some(state.selection), out);
                    appearance::clear_fill_item(ui, out);
                },
            );
            dropdown(
                ui,
                (in_menu, picking),
                t!("format.shadow"),
                None,
                None,
                Icon::Shadow,
                |ui| appearance::shadow_items(ui, appearance, Some(selection), out),
            );
        }
    }
}

/// The selection's value a button shows: a colour (`None` the style's) or a line width.
#[derive(Clone, Copy)]
enum Shown {
    Color(Value<Option<[u8; 4]>>),
    Width(Value<Option<f32>>),
}

/// A button named `label` opening `content`: in the toolbar an icon with the selection's
/// value (`value`; a colour as the icon's bar), in the "…" menu a submenu. Greyed out
/// with `disabled` as the reason.
fn dropdown(
    ui: &mut Ui,
    (in_menu, picking): (bool, bool),
    label: &str,
    value: Option<Shown>,
    disabled: Option<&str>,
    icon: Icon,
    content: impl FnOnce(&mut Ui),
) {
    let enabled = disabled.is_none() && ui.is_enabled();
    if in_menu {
        let response = ui
            .add_enabled_ui(enabled, |ui| {
                appearance::submenu_picking(ui, label, picking, content)
            })
            .response;
        if let Some(reason) = disabled {
            response.on_disabled_hover_text(reason);
        }
        return;
    }
    let response = icons::button_cell(ui, BUTTON, enabled);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let state = if !enabled {
        State::Disabled
    } else if response.hovered() {
        State::Hover
    } else {
        State::Normal
    };
    let colors = match value {
        Some(Shown::Color(color)) => bar_colors(color),
        _ => Vec::new(),
    };
    let glyph = (icon, GLYPH);
    icons::paint_button(ui, response.rect, glyph, Frame::Flat, state, &colors);
    let shown = match value {
        Some(Shown::Color(Value::Same(Some(rgba)))) => {
            format!("{label} — {}", appearance::hex(rgba))
        }
        Some(Shown::Color(Value::Same(None))) => {
            format!("{label} — {}", t!("format.default_color"))
        }
        Some(Shown::Width(Value::Same(width))) => format!(
            "{label} — {}",
            appearance::points(width.unwrap_or(chembuider_rs::molecule::Bond::DEFAULT_WIDTH))
        ),
        Some(Shown::Color(Value::Mixed) | Shown::Width(Value::Mixed)) => {
            format!("{label} — {}", t!("format_bar.mixed"))
        }
        None => label.to_owned(),
    };
    let response = match disabled {
        Some(reason) => response.on_disabled_hover_text(reason),
        None => response.on_hover_text(shown),
    };
    egui::Popup::menu(&response)
        .close_behavior(appearance::close_behavior(picking))
        .show(content);
}

/// The colours of an icon's bar for the selection's: none for the style's ink, three for mixed.
fn bar_colors(value: Value<Option<[u8; 4]>>) -> Vec<Color32> {
    match value {
        Value::Same(None) => Vec::new(),
        Value::Same(Some([r, g, b, _])) => vec![Color32::from_rgb(r, g, b)],
        Value::Mixed => vec![Color32::RED, Color32::GREEN, Color32::BLUE],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::appearance::tests::phenol;

    #[test]
    fn a_value_is_shared_or_mixed() {
        assert_eq!(Value::<u8>::of([]), None);
        assert_eq!(Value::of([1, 1]), Some(Value::Same(1)));
        assert_eq!(Value::of([1, 2, 1]), Some(Value::Mixed));
    }

    /// The bar shows the selection's own colour, whatever the button's state; several for mixed.
    #[test]
    fn the_bar_is_in_the_selection_s_colour() {
        assert_eq!(bar_colors(Value::Same(None)), []);
        let red = Color32::from_rgb(220, 38, 38);
        assert_eq!(bar_colors(Value::Same(Some([220, 38, 38, 255]))), [red]);
        assert_eq!(bar_colors(Value::Mixed).len(), 3);
    }

    /// Groups that do not all fit leave room for the "…" button; the first ones stay.
    #[test]
    fn the_groups_that_fit_stay_in_the_toolbar() {
        let widths = [100.0, 50.0, 50.0];
        assert_eq!(fitting(&widths, 212.0, 4.0), 3);
        assert_eq!(fitting(&widths, 211.0, 4.0), 2);
        // 100 + 50 + 2 × 4 + the button (32 + 4) = 194.
        assert_eq!(fitting(&widths, 194.0, 4.0), 2);
        assert_eq!(fitting(&widths, 193.0, 4.0), 1);
        assert_eq!(fitting(&widths, 20.0, 4.0), 0);
    }

    /// The colours are of what would be coloured: bonds selected themselves or by both their
    /// atoms, the selected atoms' labels and texts; mixed where they differ.
    #[test]
    fn the_colours_are_the_selection_s() {
        let mut editor = ChemStructEditor::default();
        let (ring, o, text) = phenol(&mut editor);
        let none = Colors::of(&editor);
        assert_eq!((none.line, none.text), (None, None));

        editor.selected_atoms = [ring[0], ring[1]].into();
        let colors = Colors::of(&editor);
        assert_eq!(colors.line, Some(Value::Same(None)));
        assert_eq!(colors.text, Some(Value::Same(None)));

        let red = [255, 0, 0, 255];
        editor.molecule.bonds[0].color = Some(red);
        assert_eq!(Colors::of(&editor).line, Some(Value::Same(Some(red))));
        editor.selected_atoms.insert(ring[2]);
        assert_eq!(Colors::of(&editor).line, Some(Value::Mixed));

        editor.selected_atoms = [o].into();
        editor.selected_objects = [text].into();
        editor.molecule.atom_by_id_mut(o).unwrap().color = Some(red);
        let colors = Colors::of(&editor);
        assert_eq!(colors.line, None, "a lone atom has no bond selected");
        assert_eq!(colors.text, Some(Value::Mixed));
    }

    /// The ring fill is that of the rings within the selection, or holding the one atom
    /// selected; none where the selection is on no filled ring.
    #[test]
    fn the_ring_fill_is_the_selection_s() {
        let mut editor = ChemStructEditor::default();
        let (ring, o, _) = phenol(&mut editor);
        let green = [22, 163, 74, 90];
        editor.molecule.set_ring_fill(ring.clone(), green);
        assert_eq!(Colors::of(&editor).fill, None, "nothing selected");
        editor.selected_atoms = ring.iter().copied().collect();
        assert_eq!(Colors::of(&editor).fill, Some(Value::Same(green)));
        editor.selected_atoms = [ring[2]].into();
        assert_eq!(Colors::of(&editor).fill, Some(Value::Same(green)));
        editor.selected_atoms = [o].into();
        assert_eq!(Colors::of(&editor).fill, None);
    }

    /// The line widths are those of the bonds a line colour would go to.
    #[test]
    fn the_widths_are_the_selection_s() {
        let mut editor = ChemStructEditor::default();
        let (ring, o, _) = phenol(&mut editor);
        assert_eq!(Colors::of(&editor).width, None);
        editor.selected_atoms = [ring[0], ring[1]].into();
        assert_eq!(Colors::of(&editor).width, Some(Value::Same(None)));
        editor.molecule.bonds[0].width = Some(1.5);
        assert_eq!(Colors::of(&editor).width, Some(Value::Same(Some(1.5))));
        editor.selected_atoms.insert(ring[2]);
        assert_eq!(Colors::of(&editor).width, Some(Value::Mixed));
        editor.selected_atoms = [o].into();
        assert_eq!(Colors::of(&editor).width, None);
    }
}
