//! The panel on the right. It follows the view: with the drawing it holds the analysis of the
//! selection — formula, masses, isotope pattern, elemental analysis, SMILES and
//! physical-property estimates ([`analysis`]; nothing is analysed while nothing is selected) —
//! and with the 3D model the 3D 編集 controls ([`super::view3d::edit_panel`]).
//!
//! The panel can be collapsed into a narrow strip on the right edge; the app keeps that state
//! as `show_properties` and toggles it when either function here returns `true`.

use std::collections::HashSet;

use chembuider_rs::widget::analysis::AnalysisPanel;
use chembuider_rs::{Config, Molecule};
use egui::{Rect, UiBuilder, Vec2, vec2};

use crate::ui::ViewMode;
use crate::ui::icons::{self, Icon};

/// Width of the collapsed strip, including its frame's margins.
pub const COLLAPSED_WIDTH: f32 = 30.0;

/// Side of the collapse / expand buttons.
const BUTTON: f32 = 22.0;

/// The panel's name in `view`.
pub fn title(view: ViewMode) -> &'static str {
    match view {
        ViewMode::TwoD => t!("properties.title.analysis"),
        ViewMode::ThreeD => t!("properties.title.edit_3d"),
        ViewMode::Assembly => t!("properties.title.assembly"),
    }
}

/// What the right panel shows with the drawing. Remembered with the settings: one a later
/// version added reads as the default (see [`crate::serde_compat`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(remote = "Self")]
pub enum Tab {
    /// 解析: the analysis of the selection.
    #[default]
    Analysis,
    /// デザイン: the design settings of the structures the selection touches.
    Design,
}
crate::serde_compat::lenient_unit_enum!(Tab);

/// The tabs at the top of the panel with the drawing (they stand in for its heading).
pub fn tabs(ui: &mut egui::Ui, tab: &mut Tab) {
    ui.horizontal(|ui| {
        for (value, name) in [
            (Tab::Analysis, t!("properties.title.analysis")),
            (Tab::Design, t!("design_panel.title")),
        ] {
            let text = egui::RichText::new(name).heading();
            if ui.selectable_label(*tab == value, text).clicked() {
                *tab = value;
            }
        }
    });
    ui.separator();
}

/// The atoms the 解析 panel analyses: the selection, or `None` while nothing is selected. The
/// whole drawing is never analysed: on a big file that is both noise and work on every frame.
pub fn analysed_selection(selection: &HashSet<u32>) -> Option<&HashSet<u32>> {
    (!selection.is_empty()).then_some(selection)
}

/// Draws the 解析 panel's contents for the structures of `mol` with a selected atom: the
/// library's analysis, the SMILES row and the physical-property estimates. With nothing
/// selected only the heading and a hint are drawn, and nothing is computed.
pub fn analysis(
    ui: &mut egui::Ui,
    panel: &mut AnalysisPanel,
    mol: &Molecule,
    selection: &HashSet<u32>,
    config: &Config,
) {
    let Some(selection) = analysed_selection(selection) else {
        ui.weak(t!("properties.select_hint"));
        return;
    };
    // The panel reports a click on its copy button; the status bar is not told here.
    let _ = panel.ui(ui, mol, selection);
    crate::ui::smiles_row::show(ui, mol, selection, config);
    crate::ui::thermo_row::show(ui, mol, selection, config);
}

/// Draws the expanded panel with `contents`, which start with their own heading (the button
/// sits beside it). Returns `true` when its collapse button was clicked.
pub fn properties(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) -> bool {
    properties_unscrolled(ui, |ui| {
        egui::ScrollArea::vertical().show(ui, contents);
    })
}

/// [`properties`] for contents that lay out the whole panel themselves, scrolling what they
/// need to (the 集合体 panel keeps its tabs and footer in place).
pub fn properties_unscrolled(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) -> bool {
    // The button sits in the top-right corner, beside the contents' own heading. It is added
    // after the content so that it is on top of it for clicks.
    let max = ui.max_rect();
    let button_rect = Rect::from_min_size(
        egui::pos2(max.right() - BUTTON, max.top() - 2.0),
        Vec2::splat(BUTTON),
    );
    contents(ui);
    let mut corner = ui.new_child(UiBuilder::new().max_rect(button_rect));
    collapse_button(&mut corner, Icon::ChevronsRight, t!("properties.collapse"))
}

/// Draws the collapsed strip of the panel named `title`. Returns `true` when it asks to
/// expand the panel again.
pub fn collapsed(ui: &mut egui::Ui, title: &str) -> bool {
    let tip = t!("properties.expand", title = title);
    ui.vertical_centered(|ui| {
        let expand = collapse_button(ui, Icon::ChevronsLeft, &tip);
        ui.add_space(6.0);
        // The title set vertically, one character per line; clicking it expands too.
        let label = ui
            .add(
                egui::Label::new(egui::RichText::new(vertical(title)).weak())
                    .sense(egui::Sense::click()),
            )
            .on_hover_text(&tip);
        expand || label.clicked()
    })
    .inner
}

fn collapse_button(ui: &mut egui::Ui, icon: Icon, tooltip: &str) -> bool {
    icons::icon_button(
        ui,
        icon,
        vec2(BUTTON, BUTTON),
        icons::Frame::Flat,
        false,
        true,
        tooltip,
    )
    .clicked()
}

/// `text` with one character per line, for a label in the narrow strip. Spaces are dropped:
/// a blank line would read as two labels.
fn vertical(text: &str) -> String {
    let chars: Vec<String> = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(String::from)
        .collect();
    chars.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_puts_one_character_per_line() {
        assert_eq!(vertical("解析"), "解\n析");
        assert_eq!(vertical("3D 編集"), "3\nD\n編\n集");
        assert_eq!(vertical("A"), "A");
        assert_eq!(vertical(""), "");
    }

    /// Every text laid out by one headless frame of the 解析 panel.
    fn analysis_texts(mol: &Molecule, selection: &HashSet<u32>) -> Vec<String> {
        let ctx = egui::Context::default();
        let mut panel = AnalysisPanel::default();
        let config = Config::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            analysis(ui, &mut panel, mol, selection, &config);
        });
        // The font atlas is not uploaded anywhere.
        output.textures_delta.clear();
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            collect_texts(&clipped.shape, &mut texts);
        }
        texts
    }

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect_texts(s, out)),
            _ => {}
        }
    }

    /// Ethane, and the id of one of its carbons.
    fn ethane() -> (Molecule, u32) {
        let mut mol = Molecule::default();
        let a = mol.add_atom("C".into(), [0.0, 0.0], 0);
        let b = mol.add_atom("C".into(), [1.5, 0.0], 0);
        mol.add_bond(a, b, chembuider_rs::BondOrder::Single);
        (mol, a)
    }

    #[test]
    fn nothing_is_analysed_without_a_selection() {
        assert_eq!(analysed_selection(&HashSet::new()), None);
        let selection: HashSet<u32> = [3, 7].into();
        assert_eq!(analysed_selection(&selection), Some(&selection));
    }

    #[test]
    fn the_analysis_panel_only_shows_a_hint_until_something_is_selected() {
        let (mol, a) = ethane();
        let hint = t!("properties.select_hint");
        assert_eq!(hint, "Select a structure to analyse it");

        // Nothing selected: the hint, and no value of the drawing (the panel's 解析 tab is its
        // heading).
        let texts = analysis_texts(&mol, &HashSet::new());
        assert_eq!(texts, [hint]);

        // One atom selected: the analysis of its structure, and no hint.
        let texts = analysis_texts(&mol, &[a].into());
        assert!(!texts.iter().any(|t| t == hint), "{texts:?}");
        assert!(texts.iter().any(|t| t == "SMILES"), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("30.0")), "{texts:?}");
    }

    /// The texts of the 解析 panel once its background work is done: frames of one context
    /// are drawn until `done` holds for their texts (or a generous time is up).
    fn settled_texts(
        mol: &Molecule,
        selection: &HashSet<u32>,
        done: impl Fn(&[String]) -> bool,
    ) -> Vec<String> {
        let ctx = egui::Context::default();
        let mut panel = AnalysisPanel::default();
        let config = Config::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                analysis(ui, &mut panel, mol, selection, &config);
            });
            output.textures_delta.clear();
            let mut texts = Vec::new();
            for clipped in &output.shapes {
                collect_texts(&clipped.shape, &mut texts);
            }
            if done(&texts) || std::time::Instant::now() > deadline {
                return texts;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn physical_properties_are_estimated_for_the_selection() {
        // Ethane has no groups in the method: the reason is shown instead of the values.
        let (mol, a) = ethane();
        let texts = settled_texts(&mol, &[a].into(), |t| {
            t.iter().any(|t| t.starts_with("— (not supported"))
        });
        assert!(
            texts.iter().any(|t| t == "Physical properties"),
            "{texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.starts_with("— (not supported")),
            "{texts:?}"
        );

        // n-Hexane: the critical point, boiling point and 25 °C values.
        let mut hexane = Molecule::default();
        let ids: Vec<u32> = (0..6)
            .map(|i| hexane.add_atom("C".into(), [i as f32 * 1.3, (i % 2) as f32 * 0.75], 0))
            .collect();
        for pair in ids.windows(2) {
            hexane.add_bond(pair[0], pair[1], chembuider_rs::BondOrder::Single);
        }
        let texts = settled_texts(&hexane, &[ids[0]].into(), |t| {
            t.iter().any(|t| t.ends_with("kJ/mol"))
        });
        assert!(
            texts.iter().any(|t| t == "Normal boiling point"),
            "{texts:?}"
        );
        assert!(texts.iter().any(|t| t.contains(" °C (")), "{texts:?}");
        assert!(texts.iter().any(|t| t.ends_with("kJ/mol")), "{texts:?}");
    }

    #[test]
    fn the_hint_is_translated() {
        let _lang = crate::i18n::ScopedLanguage::new(crate::i18n::Lang::Ja);
        assert_eq!(t!("properties.select_hint"), "構造を選択すると解析します");
    }

    #[test]
    fn the_panel_is_named_after_what_it_holds() {
        assert_eq!(title(ViewMode::TwoD), "Analysis");
        assert_eq!(title(ViewMode::ThreeD), "3D editing");
        assert_eq!(title(ViewMode::Assembly), "Assembly");
        let _lang = crate::i18n::ScopedLanguage::new(crate::i18n::Lang::Ja);
        assert_eq!(title(ViewMode::TwoD), "解析");
        assert_eq!(title(ViewMode::ThreeD), "3D 編集");
        assert_eq!(title(ViewMode::Assembly), "集合体");
    }
}
