//! The text format controls (書式): font, size, bold/italic, sub/superscript and ChemDraw's
//! Symbol font for page texts (reaction conditions, captions).
//!
//! They sit in the toolbar's format section ([`super::format_bar`]), which reports each change
//! as a [`Command::TextFormat`](super::Command::TextFormat) for [`apply`] to carry out. What a
//! change applies to is the editor's business (`chembuider_rs::widget::text_format`): the
//! selected characters of the open text box (or its whole text), else the selected texts, and
//! new texts (not with only atoms' labels selected: then the change is the labels' alone). The
//! font, size, bold and italic also go to the whole labels of the selected atoms (OH, NH₂, Ph,
//! with their hydrogens and charge); a label with no font or size of its own is in the
//! document's, and the bar's default puts it back there. Sub- and superscript and Symbol do not
//! go to labels: their scripts are their formula's, and Symbol would make their letters Greek.
//! The controls show the format of that text ([`TextSummary`]), mixed where it differs; the
//! font, size, bold and italic of the labels' too.
//!
//! Bold and italic toggle as in a word processor, from the buttons and from Ctrl+B and Ctrl+I
//! alike ([`toggle_bold`], [`toggle_italic`], [`shortcut`]): off when all of the text is in
//! the style, else on for all of it. Off keeps the style an abbreviation's own markup gives
//! part of it (the italic t of tBu), which then shows mixed again.
//!
//! The label button ([`label_button`]) and Ctrl+L are a toggle of the same kind, for the text box: the selected name
//! of a structure is made its label. Text that is only typed never is.

use chembuider_rs::widget::fonts::{self, FontName};
use chembuider_rs::widget::text_format::{FormatChange, FormatTarget, text_range};
use chembuider_rs::{ChemStructEditor, RichText, Script, SpanStyle};
use serde::{Deserialize, Serialize};

use super::Command;
use super::format_bar::{GLYPH, Value};
use crate::compound::Names;
use crate::widgets::icons::{self, Frame, Icon, State};

/// Sizes offered, in points (ChemDraw's text is 10 pt).
const SIZES: [f32; 10] = [8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 24.0, 36.0];
/// How many recently used fonts are remembered.
const RECENT_MAX: usize = 8;
/// The sizes that can be typed, in points.
const SIZE_RANGE: std::ops::RangeInclusive<f32> = 1.0..=999.0;

/// The controls' state: the recently used fonts (saved with the app), the font list's search
/// and the size being typed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextFormatBar {
    /// Newest first.
    pub recent: Vec<String>,
    #[serde(skip)]
    search: String,
    #[serde(skip)]
    size_input: String,
}

impl TextFormatBar {
    /// Put `name` first among the recent fonts.
    pub fn remember(&mut self, name: &str) {
        self.recent.retain(|n| !n.eq_ignore_ascii_case(name));
        self.recent.insert(0, name.to_owned());
        self.recent.truncate(RECENT_MAX);
    }
}

/// The format of the text a change would apply to, each value over all of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextSummary {
    pub target: FormatTarget,
    /// The font of the text not in Symbol (Symbol only when all of it is).
    pub font: Value<Option<FontName>>,
    pub size: Value<Option<f32>>,
    pub bold: Value<bool>,
    pub italic: Value<bool>,
    /// In subscript, and in superscript: each on its own, so text partly in one is mixed for
    /// that one only.
    pub sub: Value<bool>,
    pub sup: Value<bool>,
    /// In Symbol; for the open text box with nothing selected, whether Symbol typing is on.
    pub symbol: Value<bool>,
    /// How many selected atoms' labels the font, size, bold and italic go to as well.
    pub labels: usize,
}

impl TextSummary {
    pub fn of(editor: &ChemStructEditor) -> Self {
        let format = editor.text_format();
        let mut styles = styles(editor);
        let labels = editor.selected_label_styles();
        // The font, size, bold and italic are over the labels too; with only labels selected,
        // over them alone.
        let only_labels = styles.is_empty() && !labels.is_empty();
        if styles.is_empty() {
            styles.push(format.style);
        }
        let with_labels: Vec<SpanStyle> = if only_labels {
            labels
        } else {
            styles.iter().copied().chain(labels).collect()
        };
        let font = Value::of(
            with_labels
                .iter()
                .filter(|s| !s.is_symbol())
                .map(|s| s.font),
        )
        .unwrap_or(Value::Same(Some(FontName::symbol())));
        let symbol = match format.target {
            FormatTarget::Editing { selection: false } => Value::Same(format.symbol_typing),
            _ => over(&styles, |s| s.is_symbol()),
        };
        Self {
            target: format.target,
            font,
            size: over(&with_labels, |s| s.size),
            bold: over(&with_labels, |s| s.bold),
            italic: over(&with_labels, |s| s.italic),
            sub: over(&styles, |s| s.script == Script::Sub),
            sup: over(&styles, |s| s.script == Script::Super),
            symbol,
            labels: format.labels,
        }
    }

    /// Only atoms' labels are selected: nothing sub- and superscript or Symbol could change.
    pub fn only_labels(&self) -> bool {
        self.labels > 0 && self.target == FormatTarget::NewText
    }
}

/// What the bold toggle does (its button or Ctrl+B): bold off when all of the text and labels
/// it applies to are bold, else bold on for all of them.
pub fn toggle_bold(summary: &TextSummary) -> FormatChange {
    FormatChange::Bold(summary.bold != Value::Same(true))
}

/// What the italic toggle does (its button or Ctrl+I); see [`toggle_bold`].
pub fn toggle_italic(summary: &TextSummary) -> FormatChange {
    FormatChange::Italic(summary.italic != Value::Same(true))
}

/// This frame's Ctrl+B or Ctrl+I in the drawing of `editor`, taken, as the toggle's change.
/// Not while an atom label is typed or another field than the text box has the keyboard (where
/// it is that field's).
pub fn shortcut(ctx: &egui::Context, editor: &ChemStructEditor) -> Option<FormatChange> {
    if editor.label_edit.is_some() || (editor.text_edit.is_none() && ctx.text_edit_focused()) {
        return None;
    }
    let (bold, italic) = crate::input::take_format_keys(ctx);
    let summary = || TextSummary::of(editor);
    if bold {
        Some(toggle_bold(&summary()))
    } else if italic {
        Some(toggle_italic(&summary()))
    } else {
        None
    }
}

/// This frame's Ctrl+L, taken likewise: what the label button does.
pub fn label_shortcut(ctx: &egui::Context, editor: &ChemStructEditor) -> Option<LabelPress> {
    if editor.label_edit.is_some() || (editor.text_edit.is_none() && ctx.text_edit_focused()) {
        return None;
    }
    crate::input::take_label_key(ctx).then(|| LabelState::of(editor).press())
}

/// What `styles` (one at least) share of `f`.
fn over<T: PartialEq>(styles: &[SpanStyle], f: impl Fn(&SpanStyle) -> T) -> Value<T> {
    Value::of(styles.iter().map(f)).expect("one style at least")
}

/// The styles of all the text a change would apply to: the characters selected in the open
/// text box, or every run of the selected texts. Empty when that is the one style the editor
/// reports (the text box with nothing selected, or new texts).
fn styles(editor: &ChemStructEditor) -> Vec<SpanStyle> {
    if let Some(edit) = &editor.text_edit {
        let (rich, map) = RichText::parse_mapped(&edit.text);
        let Some(range) = edit
            .selection
            .clone()
            .map(|s| text_range(&map, s))
            .filter(|s| !s.is_empty())
        else {
            return Vec::new();
        };
        let mut styles = rich.styles_in(range);
        // A new text takes what it does not set itself from the style of new texts.
        if edit.id.is_none() {
            let base = &editor.new_text_style;
            for style in &mut styles {
                style.font = style.font.or(base.font);
                style.size = style.size.or(base.size);
                style.bold |= base.bold;
                style.italic |= base.italic;
            }
        }
        return styles;
    }
    editor
        .molecule
        .objects
        .iter()
        .filter(|o| editor.selected_objects.contains(&o.id()))
        .filter_map(|o| o.as_text())
        .flat_map(|t| t.text.split('\n').map(RichText::parse_marked))
        .flat_map(|line| line.spans.into_iter().map(|s| s.style))
        .collect()
}

/// Apply `change` to what the user is working on, remembering a chosen font. Returns whether
/// the molecule changed (formatting selected texts).
pub fn apply(editor: &mut ChemStructEditor, bar: &mut TextFormatBar, change: FormatChange) -> bool {
    if let FormatChange::Font(Some(font)) = change {
        bar.remember(font.as_str());
    }
    editor.apply_text_format(change)
}

pub fn target_label(target: FormatTarget) -> String {
    match target {
        FormatTarget::NewText => t!("text_format.target.new_text").to_owned(),
        FormatTarget::Editing { selection: true } => t!("text_format.target.selection").to_owned(),
        FormatTarget::Editing { selection: false } => {
            t!("text_format.target.whole_text").to_owned()
        }
        FormatTarget::Selected(n) => tn!("text_format.target.selected_texts", n),
    }
}

/// What the font, size, bold and italic apply to: [`target_label`], with the selected atoms'
/// labels (alone, with only labels selected).
fn target_text(summary: &TextSummary) -> String {
    let labels = || tn!("text_format.target.selected_labels", summary.labels);
    match summary.target {
        FormatTarget::NewText if summary.labels > 0 => labels(),
        FormatTarget::Selected(_) if summary.labels > 0 => {
            format!("{}, {}", target_label(summary.target), labels())
        }
        target => target_label(target),
    }
}

/// A control's tooltip, followed by what it applies to.
fn tip(text: &str, summary: &TextSummary) -> String {
    let target = target_text(summary);
    format!("{text}\n{}", t!("format_bar.applies_to", target = target))
}

fn size_label(size: Option<f32>) -> String {
    match size {
        Some(s) => format!("{s} pt"),
        None => t!("text_format.size_default").to_owned(),
    }
}

/// The size shown for `size`.
pub fn size_text(size: Value<Option<f32>>) -> String {
    match size {
        Value::Same(s) => size_label(s),
        Value::Mixed => t!("format_bar.mixed").to_owned(),
    }
}

/// A size typed in: points, with or without "pt", within [`SIZE_RANGE`], to a tenth.
pub fn parse_size(text: &str) -> Option<f32> {
    let text = text.trim();
    let number = text
        .strip_suffix("pt")
        .or_else(|| text.strip_suffix("PT"))
        .or_else(|| text.strip_suffix("Pt"))
        .unwrap_or(text)
        .trim()
        .replace(',', ".");
    let size: f32 = number.parse().ok()?;
    let size = (size * 10.0).round() / 10.0;
    (size.is_finite() && SIZE_RANGE.contains(&size)).then_some(size)
}

/// The font shown for `font`.
pub fn font_text(font: Value<Option<FontName>>) -> String {
    match font {
        Value::Same(None) => t!("text_format.font.default").to_owned(),
        Value::Same(Some(f)) if !fonts::is_installed(f.as_str()) => {
            t!("text_format.font.not_installed", font = f.to_string())
        }
        Value::Same(Some(f)) => f.to_string(),
        Value::Mixed => t!("format_bar.mixed").to_owned(),
    }
}

/// The size list: a box to type a size into (Enter applies it), then the usual sizes; in the
/// toolbar a drop-down, in a menu (`in_menu`) a submenu.
pub fn size_menu(
    ui: &mut egui::Ui,
    in_menu: bool,
    summary: &TextSummary,
    bar: &mut TextFormatBar,
    changes: &mut Vec<FormatChange>,
) {
    let list = |ui: &mut egui::Ui| size_list(ui, summary.size, bar, changes);
    let shown = size_text(summary.size);
    if in_menu {
        let label = t!("format_bar.size", size = shown);
        super::appearance::submenu(ui, &label, list);
        return;
    }
    let combo = egui::ComboBox::from_id_salt("odc_text_size")
        .width(64.0)
        // Open while its box is clicked into; a size picked closes it.
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .selected_text(shown)
        .show_ui(ui, list);
    combo
        .response
        .on_hover_text(tip(t!("text_format.size_tip"), summary));
}

fn size_list(
    ui: &mut egui::Ui,
    current: Value<Option<f32>>,
    bar: &mut TextFormatBar,
    changes: &mut Vec<FormatChange>,
) {
    let input = ui.add(
        egui::TextEdit::singleline(&mut bar.size_input)
            .hint_text(t!("format_bar.size_input"))
            .desired_width(80.0),
    );
    if input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        if let Some(size) = parse_size(&bar.size_input) {
            changes.push(FormatChange::Size(Some(size)));
            ui.close();
        }
        bar.size_input.clear();
    }
    ui.separator();
    for size in std::iter::once(None).chain(SIZES.iter().map(|s| Some(*s))) {
        if ui
            .selectable_label(current == Value::Same(size), size_label(size))
            .clicked()
        {
            changes.push(FormatChange::Size(size));
            ui.close();
        }
    }
}

/// A toggle showing `icon` for `value`: pressed when all of the text has it, half-lit when some
/// has, and named (for screen readers and the tests) `name`, with its state; its tooltip adds
/// its `shortcut`. Greyed out with the reason `unavailable`. Returns whether it was clicked.
fn toggle(
    ui: &mut egui::Ui,
    value: Value<bool>,
    icon: Icon,
    name: &str,
    shortcut: Option<&str>,
    unavailable: Option<&str>,
) -> egui::Response {
    // As high as the bar's other controls (a line of the "…" menu when there).
    let line = ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y;
    let size = egui::vec2(22.0, ui.spacing().interact_size.y.max(line));
    let response = icons::button_cell(ui, size, unavailable.is_none());
    let enabled = response.enabled();
    let state = if unavailable.is_some() {
        State::Disabled
    } else {
        match value {
            Value::Same(true) => State::Selected,
            Value::Mixed => State::Mixed,
            // The keyboard's focus shows as the pointer does.
            Value::Same(false) if response.hovered() || response.has_focus() => State::Hover,
            Value::Same(false) => State::Normal,
        }
    };
    let glyph = (icon, GLYPH.min(size.y - 2.0));
    icons::paint_button(ui, response.rect, glyph, Frame::Flat, state, &[]);
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::new(egui::Role::CheckBox);
        info.enabled = enabled;
        info.label = Some(name.to_owned());
        // No state is the mixed one.
        info.selected = match value {
            Value::Same(b) => Some(b),
            Value::Mixed => None,
        };
        info
    });
    let mut hover = match value {
        Value::Mixed => format!("{name} — {}", t!("format_bar.mixed")),
        Value::Same(_) => name.to_owned(),
    };
    if let Some(keys) = shortcut {
        hover = format!("{hover} ({})", crate::i18n::keys::shortcut(keys));
    }
    let response = response.on_hover_text(hover);
    match unavailable {
        Some(reason) => response.on_disabled_hover_text(format!("{name}\n{reason}")),
        None => response,
    }
}

/// Bold, italic, sub- and superscript, and Symbol. The last three are greyed out with only
/// atoms' labels selected: they never change a label.
pub fn style_toggles(ui: &mut egui::Ui, summary: &TextSummary, changes: &mut Vec<FormatChange>) {
    if toggle(
        ui,
        summary.bold,
        Icon::Bold,
        t!("text_format.bold"),
        Some("Ctrl+B"),
        None,
    )
    .clicked()
    {
        changes.push(toggle_bold(summary));
    }
    if toggle(
        ui,
        summary.italic,
        Icon::Italic,
        t!("text_format.italic"),
        Some("Ctrl+I"),
        None,
    )
    .clicked()
    {
        changes.push(toggle_italic(summary));
    }
    let unavailable = summary
        .only_labels()
        .then(|| t!("text_format.not_for_labels"));
    for (script, value, icon, name) in [
        (
            Script::Sub,
            summary.sub,
            Icon::Subscript,
            t!("text_format.subscript"),
        ),
        (
            Script::Super,
            summary.sup,
            Icon::Superscript,
            t!("text_format.superscript"),
        ),
    ] {
        if toggle(ui, value, icon, name, None, unavailable).clicked() {
            let on = value == Value::Same(true);
            changes.push(FormatChange::Script(if on {
                Script::Normal
            } else {
                script
            }));
        }
    }
    if toggle(
        ui,
        summary.symbol,
        Icon::Symbol,
        t!("text_format.symbol_tip"),
        None,
        unavailable,
    )
    .clicked()
    {
        changes.push(FormatChange::Symbol(summary.symbol != Value::Same(true)));
    }
}

/// The label button: whether the text is the label of a structure, and what can be done of it.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelState {
    pub value: Value<bool>,
    /// What is selected is the name of a structure.
    pub can_mark: bool,
    /// A name can be put into the open text.
    pub can_insert: bool,
    pub names: Names,
}

/// What a press of the label button (or Ctrl+L) does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LabelPress {
    Change(FormatChange),
    /// The names to choose from are shown.
    List,
    /// Nothing, for this reason.
    Not(&'static str),
}

impl LabelState {
    pub fn of(editor: &ChemStructEditor) -> Self {
        let mut styles = styles(editor);
        if styles.is_empty() {
            styles.push(editor.text_format().style);
        }
        Self {
            value: over(&styles, |s| s.label.is_some()),
            can_mark: editor.can_mark_label(),
            can_insert: editor.can_insert_label(),
            names: crate::compound::names(editor),
        }
    }

    pub fn press(&self) -> LabelPress {
        if self.value == Value::Same(true) {
            LabelPress::Change(FormatChange::Label(false))
        } else if self.can_mark {
            LabelPress::Change(FormatChange::Label(true))
        } else if self.names.is_empty() {
            LabelPress::Not(t!("text_format.no_names"))
        } else if self.can_insert {
            LabelPress::List
        } else {
            LabelPress::Not(t!("text_format.label_needs"))
        }
    }
}

fn label_list_id() -> egui::Id {
    egui::Id::unique("odc_text_label_names")
}

/// Show the names to choose from under the button, if that is in the toolbar.
pub fn open_label_list(ctx: &egui::Context) -> bool {
    let id = label_list_id();
    let shown: Option<u64> = ctx.data(|d| d.get_temp(id));
    let there = shown.is_some_and(|frame| frame + 2 >= ctx.cumulative_frame_nr());
    if there {
        egui::Popup::open_id(ctx, id);
    }
    there
}

/// The label button: the selected name is made the label of its structure, or text again. With another selection,
/// or none, it lists the names there are, and puts the one chosen there.
pub fn label_button(
    ui: &mut egui::Ui,
    in_menu: bool,
    state: &LabelState,
    changes: &mut Vec<FormatChange>,
    out: &mut Vec<Command>,
) {
    let press = state.press();
    let unavailable = match press {
        LabelPress::Not(reason) => Some(reason),
        _ => None,
    };
    let name = t!("text_format.label");
    if in_menu && press == LabelPress::List {
        super::appearance::submenu(ui, name, |ui| {
            out.extend(crate::compound::name_items(ui, &state.names).map(Command::InsertLabel));
        });
        return;
    }
    let keys = Some("Ctrl+L");
    let response = toggle(ui, state.value, Icon::TextLabel, name, keys, unavailable);
    if let LabelPress::Change(change) = press
        && response.clicked()
    {
        changes.push(change);
    }
    if !in_menu {
        let id = label_list_id();
        let frame = ui.ctx().cumulative_frame_nr();
        ui.data_mut(|d| d.insert_temp(id, frame));
        let toggled = press == LabelPress::List && response.clicked();
        egui::Popup::from_response(&response)
            .id(id)
            .kind(egui::PopupKind::Menu)
            .layout(egui::Layout::top_down_justified(egui::Align::Min))
            .open_memory(toggled.then_some(egui::SetOpenCommand::Toggle))
            .show(|ui| {
                out.extend(crate::compound::name_items(ui, &state.names).map(Command::InsertLabel));
            });
    }
}

/// The font list: a search box, the standard font, the recent fonts, then every installed one;
/// in the toolbar a drop-down, in a menu (`in_menu`) a submenu.
pub fn font_menu(
    ui: &mut egui::Ui,
    in_menu: bool,
    summary: &TextSummary,
    bar: &mut TextFormatBar,
    changes: &mut Vec<FormatChange>,
) {
    let list = |ui: &mut egui::Ui| font_list(ui, summary.font, bar, changes);
    let shown = font_text(summary.font);
    if in_menu {
        let label = t!("format_bar.font", font = shown);
        super::appearance::submenu(ui, &label, list);
        return;
    }
    let combo = egui::ComboBox::from_id_salt("odc_text_font")
        .width(122.0)
        .height(360.0)
        // Open while its search box is clicked into or its list scrolled; a font picked
        // closes it.
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .selected_text(shown)
        .show_ui(ui, list);
    combo
        .response
        .on_hover_text(tip(t!("text_format.font.tip"), summary));
}

fn font_list(
    ui: &mut egui::Ui,
    font: Value<Option<FontName>>,
    bar: &mut TextFormatBar,
    changes: &mut Vec<FormatChange>,
) {
    let current = match font {
        Value::Same(f) => Some(f),
        Value::Mixed => None,
    };
    let before = changes.len();
    let search = ui.add(
        egui::TextEdit::singleline(&mut bar.search)
            .hint_text(t!("text_format.font.search"))
            .desired_width(160.0),
    );
    if !search.has_focus() && !ui.ctx().memory(|m| m.focused().is_some()) {
        search.request_focus();
    }
    let query = bar.search.to_lowercase();
    let matches = |name: &str| query.is_empty() || name.to_lowercase().contains(&query);
    let mut pick = |ui: &mut egui::Ui, font: Option<&str>, label: &str| {
        let selected = current.is_some_and(|c| match (c, font) {
            (None, None) => true,
            (Some(c), Some(f)) => c.as_str().eq_ignore_ascii_case(f),
            _ => false,
        });
        if ui.selectable_label(selected, label).clicked() {
            changes.push(FormatChange::Font(font.map(FontName::new)));
            ui.close();
        }
    };
    if query.is_empty() {
        pick(ui, None, t!("text_format.font.default"));
    }
    let recent: Vec<String> = bar.recent.iter().filter(|n| matches(n)).cloned().collect();
    if !recent.is_empty() {
        ui.separator();
        ui.weak(t!("text_format.font.recent"));
        for name in &recent {
            pick(ui, Some(name), name);
        }
    }
    ui.separator();
    egui::ScrollArea::vertical()
        .max_height(280.0)
        .show(ui, |ui| {
            let all = fonts::system_families();
            let mut any = false;
            for name in all.iter().filter(|n| matches(n)) {
                any = true;
                let label = if name.eq_ignore_ascii_case(fonts::SYMBOL) {
                    t!("text_format.font.symbol")
                } else {
                    name
                };
                pick(ui, Some(name), label);
            }
            if !any {
                ui.weak(t!("text_format.font.no_match"));
            }
        });
    // A font was picked: the next search starts afresh.
    if changes.len() > before {
        bar.search.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_fonts_are_newest_first_without_repeats_and_capped() {
        let mut bar = TextFormatBar::default();
        for name in ["Arial", "Georgia", "arial"] {
            bar.remember(name);
        }
        assert_eq!(bar.recent, ["arial", "Georgia"]);
        for k in 0..20 {
            bar.remember(&format!("Font {k}"));
        }
        assert_eq!(bar.recent.len(), RECENT_MAX);
        assert_eq!(bar.recent[0], "Font 19");
        // Saved with the app, the search box and the size being typed not.
        bar.search = "x".into();
        bar.size_input = "12".into();
        let back: TextFormatBar =
            serde_json::from_str(&serde_json::to_string(&bar).unwrap()).unwrap();
        assert_eq!(back.recent, bar.recent);
        assert!(back.search.is_empty());
        assert!(back.size_input.is_empty());
    }

    /// A font chosen for the selected text is applied and remembered.
    #[test]
    fn choosing_a_font_formats_the_selected_text() {
        let mut editor = ChemStructEditor::default();
        let id = editor.molecule.add_text([0.0, 0.0], "THF");
        editor.selected_objects.insert(id);
        let mut bar = TextFormatBar::default();
        let font = FontName::new("Times New Roman");
        assert!(apply(&mut editor, &mut bar, FormatChange::Font(Some(font))));
        let text = editor.molecule.objects[0].as_text().unwrap();
        assert_eq!(text.text, "{@Times New Roman:THF}");
        assert_eq!(bar.recent, ["Times New Roman"]);
    }

    #[test]
    fn a_typed_size_is_points_within_range() {
        assert_eq!(parse_size("12"), Some(12.0));
        assert_eq!(parse_size(" 13.5 pt "), Some(13.5));
        assert_eq!(parse_size("7,25pt"), Some(7.3));
        assert_eq!(parse_size("0"), None);
        assert_eq!(parse_size("1000"), None);
        assert_eq!(parse_size("big"), None);
        assert_eq!(parse_size("NaN"), None);
    }

    /// The summary is of the text a change applies to: new texts with nothing selected, every
    /// run of the selected texts (mixed where they differ), the characters selected in the
    /// open text box.
    #[test]
    fn the_summary_is_mixed_where_the_text_differs() {
        let mut editor = ChemStructEditor::default();
        editor.new_text_style.bold = true;
        let summary = TextSummary::of(&editor);
        assert_eq!(summary.target, FormatTarget::NewText);
        assert_eq!(summary.bold, Value::Same(true));
        assert_eq!(summary.size, Value::Same(None));

        let a = editor.molecule.add_text([0.0, 0.0], "**THF**");
        let b = editor
            .molecule
            .add_text([0.0, 2.0], "{@Arial,14:Et}{@Symbol:a}");
        editor.selected_objects = [a].into();
        let summary = TextSummary::of(&editor);
        assert_eq!(summary.target, FormatTarget::Selected(1));
        assert_eq!(summary.bold, Value::Same(true));
        assert_eq!(summary.font, Value::Same(None));
        assert_eq!(summary.symbol, Value::Same(false));

        editor.selected_objects = [a, b].into();
        let summary = TextSummary::of(&editor);
        assert_eq!(summary.bold, Value::Mixed);
        assert_eq!(summary.size, Value::Mixed);
        assert_eq!(summary.font, Value::Mixed);
        assert_eq!(summary.symbol, Value::Mixed);
        assert_eq!(summary.italic, Value::Same(false));

        // Symbol runs leave the font alone: b alone is in Arial.
        editor.selected_objects = [b].into();
        let summary = TextSummary::of(&editor);
        assert_eq!(summary.font, Value::Same(Some(FontName::new("Arial"))));

        // Sub- and superscript each on its own: H₂O is partly in subscript and in no
        // superscript, CO₃²⁻ partly in each.
        let water = editor.molecule.add_text([0.0, 4.0], "H_2O");
        editor.selected_objects = [water].into();
        let summary = TextSummary::of(&editor);
        assert_eq!(summary.sub, Value::Mixed);
        assert_eq!(summary.sup, Value::Same(false));
        let ion = editor.molecule.add_text([0.0, 6.0], "CO_3^{2-}");
        editor.selected_objects = [ion].into();
        let summary = TextSummary::of(&editor);
        assert_eq!(summary.sub, Value::Mixed);
        assert_eq!(summary.sup, Value::Mixed);
        let squared = editor.molecule.add_text([0.0, 8.0], "^2");
        editor.selected_objects = [squared].into();
        let summary = TextSummary::of(&editor);
        assert_eq!(summary.sub, Value::Same(false));
        assert_eq!(summary.sup, Value::Same(true));
    }

    /// The font and size go to the selected atoms' labels, alone (new texts keep theirs) or
    /// with the selected texts, and the summary shows the labels' font and size, mixed where
    /// they differ.
    #[test]
    fn the_font_and_size_go_to_labels_and_the_summary_shows_theirs() {
        let mut editor = ChemStructEditor::default();
        let (_, o, text) = crate::ui::appearance::tests::phenol(&mut editor);
        let mut bar = TextFormatBar::default();
        let georgia = FontName::new("Georgia");
        editor.selected_atoms = [o].into();
        assert!(apply(&mut editor, &mut bar, FormatChange::Size(Some(14.0))));
        assert!(apply(
            &mut editor,
            &mut bar,
            FormatChange::Font(Some(georgia))
        ));
        let label = editor.molecule.atom_by_id(o).unwrap().label_style;
        assert_eq!((label.font, label.size), (Some(georgia), Some(14.0)));
        assert_eq!(
            editor.new_text_style,
            SpanStyle::default(),
            "new texts keep their style"
        );
        let summary = TextSummary::of(&editor);
        assert!(summary.only_labels());
        assert_eq!(summary.size, Value::Same(Some(14.0)));
        assert_eq!(summary.font, Value::Same(Some(georgia)));

        // With the caption (in the default font and size) as well: mixed.
        editor.selected_objects = [text].into();
        let summary = TextSummary::of(&editor);
        assert_eq!(summary.size, Value::Mixed);
        assert_eq!(summary.font, Value::Mixed);
        assert!(apply(&mut editor, &mut bar, FormatChange::Size(Some(12.0))));
        let summary = TextSummary::of(&editor);
        assert_eq!(summary.size, Value::Same(Some(12.0)));
        assert_eq!(
            editor.molecule.atom_by_id(o).unwrap().label_style.size,
            Some(12.0)
        );
        assert_eq!(editor.undo_stack.len(), 3, "one step a change");
        assert!(target_text(&summary).contains(&tn!("text_format.target.selected_labels", 1)));
        editor.selected_objects.clear();
        assert_eq!(
            target_text(&TextSummary::of(&editor)),
            tn!("text_format.target.selected_labels", 1)
        );
    }
}
