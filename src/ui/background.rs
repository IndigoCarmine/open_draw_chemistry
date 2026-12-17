//! The background colour the 3D and assembly viewers share: the row in their panels' 表示 that
//! picks it, a colour chip opening a few swatches and a colour picker, and 既定に戻す.
//!
//! It colours the screen only: the pictures saved or copied from the viewers keep their
//! transparent background.

use egui::widgets::color_picker::{self, Alpha};
use egui::{Color32, PopupCloseBehavior, RichText, Sense, Stroke, vec2};

use super::Command;
use super::viewport3d::{LookKind, ViewLook};
use crate::theme;

/// The colours offered as swatches above the picker: the default (dark), black, mid grey and
/// white.
pub const SWATCHES: [[u8; 3]; 4] = [
    theme::VIEWER_BACKGROUND,
    [0x00, 0x00, 0x00],
    [0x80, 0x80, 0x80],
    [0xFF, 0xFF, 0xFF],
];

/// `rgb` as a colour.
pub fn color([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// 背景: a chip of the `current` colour that opens the swatches and the picker, and 既定に戻す.
/// What is picked comes out as [`Command::SetBackground3d`]. `muted` colours the label, as the
/// panel's other labels. Greyed out while the view's `look` brings its own background (the
/// colour picked here is the standard look's).
pub fn row(
    ui: &mut egui::Ui,
    current: [u8; 3],
    look: ViewLook,
    muted: Color32,
    out: &mut Vec<Command>,
) {
    let own = look.kind != LookKind::Standard;
    let row = ui.add_enabled_ui(!own, |ui| inner_row(ui, current, muted, out));
    if own {
        row.response
            .on_disabled_hover_text(t!("three_d.look.background_of_look"));
    }
}

fn inner_row(ui: &mut egui::Ui, current: [u8; 3], muted: Color32, out: &mut Vec<Command>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(t!("three_d.view.background"))
                .size(11.0)
                .color(muted),
        );
        let button = chip(ui, current, vec2(30.0, 18.0), false)
            .on_hover_text(t!("three_d.view.background_tip"));
        egui::Popup::menu(&button)
            // A drag in the picker is a click inside: only one outside closes it.
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.horizontal(|ui| {
                    for swatch in SWATCHES {
                        if chip(ui, swatch, vec2(22.0, 22.0), swatch == current).clicked() {
                            out.push(Command::SetBackground3d(Some(swatch)));
                        }
                    }
                });
                ui.add_space(4.0);
                let mut picked = color(current);
                if color_picker::color_picker_color32(ui, &mut picked, Alpha::Opaque) {
                    out.push(Command::SetBackground3d(Some([
                        picked.r(),
                        picked.g(),
                        picked.b(),
                    ])));
                }
            });
        if ui
            .add_enabled(
                current != theme::VIEWER_BACKGROUND,
                egui::Button::new(t!("three_d.view.background_reset")).small(),
            )
            .clicked()
        {
            out.push(Command::SetBackground3d(None));
        }
    });
}

/// A rectangle of `rgb`, framed so a colour like the panel's still shows; the accent frames it
/// when `selected`.
fn chip(ui: &mut egui::Ui, rgb: [u8; 3], size: egui::Vec2, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.visuals();
        let stroke = if selected {
            Stroke::new(2.0, theme::accent(visuals.dark_mode))
        } else {
            ui.style().interact(&response).bg_stroke
        };
        ui.painter()
            .rect(rect, 3.0, color(rgb), stroke, egui::StrokeKind::Inside);
    }
    response
}
