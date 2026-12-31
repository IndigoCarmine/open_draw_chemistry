//! The right panel's frame, and the pieces every view's panel is drawn with, so that the 2D,
//! 3D and 集合体 panels read alike, from the top:
//!
//! 1. the title ([`title`]), with the collapse button beside it ([`expanded`]);
//! 2. what has to stay in sight whichever tab is open (a running job, the atoms picked and what
//!    they measure), drawn by the view;
//! 3. the tabs ([`tabs`]);
//! 4. the tab's contents, scrolling ([`scroll`]), grouped under small captions ([`caption`]);
//! 5. a footer, if the view has one ([`footer`], drawn before the contents so that it keeps
//!    its place at the bottom).
//!
//! The panel can be collapsed into a narrow strip on the right edge ([`collapsed`]), named with
//! the same title; the app keeps that state as `show_properties` and toggles it when either
//! returns `true`. Colours come from the theme, light or dark.

use std::hash::Hash;

use egui::{Color32, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2, vec2};

use crate::theme::{self, dark, light};
use crate::ui::ViewMode;
use crate::widgets::icons::{self, Icon};

/// Width of the collapsed strip, including its frame's margins.
pub const COLLAPSED_WIDTH: f32 = 30.0;

/// The widths the expanded panel can be dragged to, and those while it shows one of the
/// searches (scan, conformers, dimers), whose plots and lists need more room.
pub const SIZES: std::ops::RangeInclusive<f32> = 220.0..=420.0;
pub const WIDE_SIZES: std::ops::RangeInclusive<f32> = 440.0..=820.0;

/// Side of the collapse / expand buttons.
const BUTTON: f32 = 22.0;

/// The title's text size.
const TITLE_SIZE: f32 = 15.0;
/// The space under the title.
const TITLE_GAP: f32 = 4.0;
/// The vertical space between the rows of every panel.
const ROW_SPACING: f32 = 5.0;
/// The tabs' text size, and the space between two tabs.
const TAB_SIZE: f32 = 13.0;
const TAB_SPACING: f32 = 18.0;
/// The space under the tabs' hairline, before the contents.
const TAB_GAP: f32 = 8.0;
/// The space after the contents, at the bottom of the scrolling area.
const CONTENT_END: f32 = 8.0;

/// The panel's title in `view`, also the collapsed strip's.
pub fn title(view: ViewMode) -> &'static str {
    match view {
        ViewMode::TwoD => t!("properties.title.structure_2d"),
        ViewMode::ThreeD => t!("properties.title.edit_3d"),
        ViewMode::Assembly => t!("properties.title.assembly"),
    }
}

/// The panel's colours for the current theme.
struct Colors {
    ink: Color32,
    muted: Color32,
    accent: Color32,
    border: Color32,
}

impl Colors {
    fn of(ui: &Ui) -> Self {
        let dark_mode = ui.visuals().dark_mode;
        Self {
            ink: ui.visuals().widgets.noninteractive.fg_stroke.color,
            muted: theme::muted(dark_mode),
            accent: theme::accent(dark_mode),
            border: if dark_mode {
                dark::BORDER
            } else {
                light::BORDER
            },
        }
    }
}

/// Draws the expanded panel: its `title` with the collapse button beside it, then `contents`,
/// which lay out the rest (see the module's docs). Returns `true` when the collapse button was
/// clicked.
pub fn expanded(ui: &mut Ui, title: &str, contents: impl FnOnce(&mut Ui)) -> bool {
    // The button sits in the top-right corner, beside the title. It is added after the
    // contents so that it is on top of them for clicks.
    let max = ui.max_rect();
    let button_rect = Rect::from_min_size(
        egui::pos2(max.right() - BUTTON, max.top() - 2.0),
        Vec2::splat(BUTTON),
    );
    ui.spacing_mut().item_spacing.y = ROW_SPACING;
    let ink = Colors::of(ui).ink;
    ui.horizontal(|ui| {
        // Clear of the button.
        ui.set_max_width((ui.available_width() - BUTTON - 4.0).max(0.0));
        ui.add(
            egui::Label::new(RichText::new(title).size(TITLE_SIZE).strong().color(ink)).truncate(),
        );
    });
    ui.add_space(TITLE_GAP);
    contents(ui);
    let mut corner = ui.new_child(UiBuilder::new().max_rect(button_rect));
    collapse_button(&mut corner, Icon::ChevronsRight, t!("properties.collapse"))
}

/// Draws the collapsed strip of the panel named `title`. Returns `true` when it asks to
/// expand the panel again.
pub fn collapsed(ui: &mut Ui, title: &str) -> bool {
    let tip = t!("properties.expand", title = title);
    ui.vertical_centered(|ui| {
        let expand = collapse_button(ui, Icon::ChevronsLeft, &tip);
        ui.add_space(6.0);
        // The title set vertically, one character per line; clicking it expands too.
        let label = ui
            .add(egui::Label::new(RichText::new(vertical(title)).weak()).sense(Sense::click()))
            .on_hover_text(&tip);
        expand || label.clicked()
    })
    .inner
}

fn collapse_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> bool {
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

/// One tab of a panel's [`tabs`].
#[derive(Debug, Clone, Copy)]
pub struct Tab<'a, T> {
    pub value: T,
    pub label: &'a str,
    /// Why it cannot be opened now (it is greyed out, saying so on hover), or `None`.
    pub disabled: Option<&'a str>,
}

impl<'a, T> Tab<'a, T> {
    pub fn new(value: T, label: &'a str) -> Self {
        Self {
            value,
            label,
            disabled: None,
        }
    }

    /// This tab, greyed out with `why` while `why` is `Some`.
    pub fn disabled_because(self, why: Option<&'a str>) -> Self {
        Self {
            disabled: why,
            ..self
        }
    }
}

/// The panel's tabs side by side (wrapping when the panel is too narrow for them), `current`
/// in the text colour and underlined in the accent, the others muted, with a hairline under
/// the row. Returns the one clicked. Each is an accessible tab, selected or not.
pub fn tabs<T: Copy + PartialEq>(ui: &mut Ui, current: T, all: &[Tab<'_, T>]) -> Option<T> {
    let colors = Colors::of(ui);
    let mut clicked = None;
    let row = ui.horizontal_wrapped(|ui| {
        // Room under each row for the underline.
        ui.spacing_mut().item_spacing = vec2(TAB_SPACING, 10.0);
        for tab in all {
            let selected = tab.value == current;
            let enabled = tab.disabled.is_none();
            let color = if !enabled {
                colors.muted.gamma_multiply(0.45)
            } else if selected {
                colors.ink
            } else {
                colors.muted
            };
            let mut text = RichText::new(tab.label).size(TAB_SIZE).color(color);
            if selected {
                text = text.strong();
            }
            let galley = egui::WidgetText::from(text).into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Button,
            );
            let response = ui
                .add_enabled_ui(enabled, |ui| {
                    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click());
                    ui.painter().galley(rect.min, galley, color);
                    response
                })
                .inner;
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Tab, enabled, selected, tab.label)
            });
            if selected {
                let r = response.rect;
                ui.painter().line_segment(
                    [
                        egui::pos2(r.left(), r.bottom() + 4.0),
                        egui::pos2(r.right(), r.bottom() + 4.0),
                    ],
                    Stroke::new(2.0, colors.accent),
                );
            }
            let response = match tab.disabled {
                Some(why) => response.on_disabled_hover_text(why),
                None => response.on_hover_cursor(egui::CursorIcon::PointingHand),
            };
            if !selected && response.clicked() {
                clicked = Some(tab.value);
            }
        }
    });
    // A hairline under the whole row.
    let y = row.response.rect.bottom() + 5.0;
    let x = ui.max_rect().x_range();
    ui.painter().hline(x, y, Stroke::new(1.0, colors.border));
    ui.add_space(TAB_GAP);
    clicked
}

/// A small muted caption over a group of the panel ("単量体").
pub fn caption(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    let muted = Colors::of(ui).muted;
    ui.label(RichText::new(text).size(11.0).color(muted));
    ui.add_space(1.0);
}

/// The tab's contents, scrolling in the rest of the panel; `id_salt` (the tab) keeps each
/// tab's own scroll position.
pub fn scroll<R>(
    ui: &mut Ui,
    id_salt: impl Hash + std::fmt::Debug,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    egui::ScrollArea::vertical()
        .id_salt(id_salt)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let inner = contents(ui);
            ui.add_space(CONTENT_END);
            inner
        })
        .inner
}

/// A footer kept at the bottom of the panel, under the scrolling contents: drawn before
/// [`scroll`].
pub fn footer<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Panel::bottom("right_panel_footer")
        .frame(egui::Frame::NONE.inner_margin(egui::Margin {
            top: 6,
            ..egui::Margin::ZERO
        }))
        .resizable(false)
        .show(ui, contents)
        .inner
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn vertical_puts_one_character_per_line() {
        assert_eq!(vertical("解析"), "解\n析");
        assert_eq!(vertical("3D 編集"), "3\nD\n編\n集");
        assert_eq!(vertical("A"), "A");
        assert_eq!(vertical(""), "");
    }

    #[test]
    fn the_panel_is_named_after_its_view() {
        assert_eq!(title(ViewMode::TwoD), "2D structure");
        assert_eq!(title(ViewMode::ThreeD), "3D editing");
        assert_eq!(title(ViewMode::Assembly), "Assembly");
        let _lang = crate::i18n::ScopedLanguage::new(crate::i18n::Lang::Ja);
        assert_eq!(title(ViewMode::TwoD), "2D 構造");
        assert_eq!(title(ViewMode::ThreeD), "3D 編集");
        assert_eq!(title(ViewMode::Assembly), "集合体");
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Pick {
        A,
        B,
        C,
    }

    /// The tabs are accessible tabs, the current one selected; a click on another gives it,
    /// one on the current or on a greyed-out one nothing.
    #[test]
    fn the_tabs_give_the_one_clicked() {
        let mut h = crate::ui::appearance::tests::Harness::new();
        let mut current = Pick::A;
        let mut clicks = Vec::new();
        let mut show = |ui: &mut Ui| {
            let all = [
                Tab::new(Pick::A, "Alpha"),
                Tab::new(Pick::B, "Beta"),
                Tab::new(Pick::C, "Gamma").disabled_because(Some("not now")),
            ];
            if let Some(tab) = tabs(ui, current, &all) {
                clicks.push(tab);
                current = tab;
            }
        };
        h.frame(Vec::new(), &mut show);
        assert_eq!(
            h.tabs(),
            [
                ("Alpha".to_owned(), true, true),
                ("Beta".to_owned(), false, true),
                ("Gamma".to_owned(), false, false),
            ]
        );
        h.click("Gamma", &mut show);
        h.click("Alpha", &mut show);
        h.click("Beta", &mut show);
        h.click("Beta", &mut show);
        assert_eq!(clicks, [Pick::B]);
        assert_eq!(h.tabs()[1], ("Beta".to_owned(), true, true));
    }
}
