//! The background colour of the 3D and assembly viewers, one for both (see
//! [`super::viewport3d::Display3d`]): the row in their panels' 表示 that picks it, a colour chip
//! opening a few swatches and a colour picker, and 外観の既定, which gives the views back their
//! look's own background. A colour picked is shown in any look.
//!
//! It colours the screen only: the pictures saved or copied from the viewers keep their
//! transparent background.

use egui::widgets::color_picker::{self, Alpha};
use egui::{Color32, PopupCloseBehavior, RichText, Sense, Stroke, vec2};

use super::Command;
use super::viewport3d::ViewLook;
use crate::theme;
use crate::widgets::button::Button;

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

/// 背景: a chip of the colour shown — the one `chosen`, or the `look`'s own with `None` — that
/// opens the swatches and the picker, and 外観の既定, which goes back to the look's own. Offered
/// in every look. What is picked comes out as [`Command::SetBackground3d`]. `muted` colours the
/// label, as the panel's other labels.
pub fn row(
    ui: &mut egui::Ui,
    chosen: Option<[u8; 3]>,
    look: ViewLook,
    muted: Color32,
    out: &mut Vec<Command>,
) {
    let shown = look.screen_background(chosen);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(t!("three_d.view.background"))
                .size(11.0)
                .color(muted),
        );
        let button = chip(ui, shown, vec2(30.0, 18.0), false)
            .on_hover_text(t!("three_d.view.background_tip"));
        egui::Popup::menu(&button)
            // A drag in the picker is a click inside: only one outside closes it.
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.horizontal(|ui| {
                    for swatch in SWATCHES {
                        if chip(ui, swatch, vec2(22.0, 22.0), Some(swatch) == chosen).clicked() {
                            out.push(Command::SetBackground3d(Some(swatch)));
                        }
                    }
                });
                ui.add_space(4.0);
                let mut picked = color(shown);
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
                chosen.is_some(),
                Button::new(t!("three_d.view.background_look")).small(),
            )
            .on_hover_text(t!("three_d.view.background_look_tip"))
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
