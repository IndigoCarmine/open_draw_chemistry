//! The colour controls of the 書式 popovers: a row of common colours, a saturation and
//! brightness square with a hue bar, the colour as a code (`#RRGGBB`) and the eyedropper, and
//! for a colour with an opacity, the opacity as a [`HoverSlider`].
//!
//! A code is read with or without its `#`, in short (`#F80`) or long form, and with an opacity
//! (`#RRGGBBAA`, `#RGBA`) only where the colour has one. What does not read is shown as such
//! and leaves the colour as it is. Each control reports its [`Change`], with the gesture a drag
//! or a visit to the code field makes, so the popovers can apply it as it is made.

use egui::ecolor::{Hsva, HsvaGamma};
use egui::{Color32, CornerRadius, Mesh, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};

use super::eyedropper::{ColorTarget, Eyedropper};
use super::hover_slider::{self, HoverSlider};
use super::live::{Change, Gesture};
use crate::widgets::icons::{self, Icon};

/// The colours offered as swatches (straight RGBA).
pub const SWATCHES: [[u8; 4]; 8] = [
    [0, 0, 0, 255],
    [128, 128, 128, 255],
    [220, 38, 38, 255],
    [234, 88, 12, 255],
    [22, 163, 74, 255],
    [37, 99, 235, 255],
    [147, 51, 234, 255],
    [255, 255, 255, 255],
];

const SWATCH: f32 = 18.0;
const SWATCH_GAP: f32 = 3.0;
/// The width of the colour controls: the row of swatches.
const WIDTH: f32 = SWATCHES.len() as f32 * (SWATCH + SWATCH_GAP) - SWATCH_GAP;

/// A colour code read from text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hex {
    pub rgb: [u8; 3],
    /// The opacity, when the code gave one.
    pub alpha: Option<u8>,
}

/// Read a colour code: `#RRGGBB` or `#RGB`, the `#` optional, and with `alpha` also
/// `#RRGGBBAA` and `#RGBA`. Full-width characters are read as their ASCII counterparts.
pub fn parse_hex(text: &str, alpha: bool) -> Option<Hex> {
    let text = hover_slider::half_width(text);
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let long = |k: usize| u8::from_str_radix(&digits[2 * k..2 * k + 2], 16).ok();
    let short = |k: usize| {
        u8::from_str_radix(&digits[k..k + 1], 16)
            .ok()
            .map(|v| v * 17)
    };
    let (rgb, a) = match digits.len() {
        3 => ([short(0)?, short(1)?, short(2)?], None),
        4 if alpha => ([short(0)?, short(1)?, short(2)?], Some(short(3)?)),
        6 => ([long(0)?, long(1)?, long(2)?], None),
        8 if alpha => ([long(0)?, long(1)?, long(2)?], Some(long(3)?)),
        _ => return None,
    };
    Some(Hex { rgb, alpha: a })
}

/// The code of a colour: `#RRGGBB`, with `alpha` and an opacity `#RRGGBBAA`.
pub fn format_hex([r, g, b, a]: [u8; 4], alpha: bool) -> String {
    if alpha && a != 255 {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}")
    }
}

/// `#RRGGBB`, with the opacity when it is not opaque: the name of a colour for tooltips and
/// screen readers.
pub fn hex([r, g, b, a]: [u8; 4]) -> String {
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X} · {} %", (a as f32 / 2.55).round())
    }
}

/// A colour being chosen, as straight (un-premultiplied) RGBA.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "[u8; 4]", into = "[u8; 4]")]
pub struct ColorChoice {
    pub rgba: [u8; 4],
    /// The controls' own value, which keeps a hue the colour cannot (a grey's), so dragging
    /// the hue of black and then its saturation gives the hue that was dragged.
    hsva: Option<Hsva>,
}

impl From<[u8; 4]> for ColorChoice {
    fn from(rgba: [u8; 4]) -> Self {
        Self { rgba, hsva: None }
    }
}

impl From<ColorChoice> for [u8; 4] {
    fn from(choice: ColorChoice) -> Self {
        choice.rgba
    }
}

impl ColorChoice {
    /// The colour `rgb`, keeping the opacity.
    pub fn set_rgb(&mut self, [r, g, b]: [u8; 3]) {
        self.rgba = [r, g, b, self.rgba[3]];
        self.hsva = None;
    }

    /// The controls for the colour of `target`, with an opacity when `alpha`. Returns the
    /// change made, if any.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        alpha: bool,
        target: ColorTarget,
        picker: &mut Eyedropper,
    ) -> Option<Change> {
        self.controls(ui, alpha, target, Some((target, picker)))
    }

    /// The controls without the eyedropper, for a colour of something other than the drawing
    /// (the 3D view's segments), opaque. `id` tells the code field apart from the others.
    pub fn ui_without_eyedropper(
        &mut self,
        ui: &mut Ui,
        id: impl std::hash::Hash + std::fmt::Debug,
    ) -> Option<Change> {
        self.controls(ui, false, id, None)
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        alpha: bool,
        id: impl std::hash::Hash + std::fmt::Debug,
        mut picker: Option<(ColorTarget, &mut Eyedropper)>,
    ) -> Option<Change> {
        let mut change = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = SWATCH_GAP;
            for rgba in SWATCHES {
                let [r, g, b, _] = rgba;
                let swatch = egui::Button::new("")
                    .fill(Color32::from_rgb(r, g, b))
                    .min_size(vec2(SWATCH, SWATCH));
                let name = hex(rgba);
                let response = ui.add(swatch);
                // Named for screen readers (and the tests) by its colour.
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                if response.on_hover_text(&name).clicked() {
                    // A swatch keeps the opacity chosen.
                    self.set_rgb([r, g, b]);
                    change = Some(Change::STEP);
                }
            }
        });
        if !alpha {
            // A colour remembered from before may have an opacity.
            self.rgba[3] = 255;
        }
        let hsva = match self.hsva {
            Some(h) if h.to_srgba_unmultiplied() == self.rgba => h,
            _ => Hsva::from_srgba_unmultiplied(self.rgba),
        };
        let mut gamma = HsvaGamma::from(hsva);
        let picked = [sv_square(ui, &mut gamma), hue_bar(ui, &mut gamma)];
        let mut hsva = hsva;
        if let Some(by_press) = picked.into_iter().flatten().last() {
            hsva = Hsva::from(gamma);
            let [r, g, b, _] = hsva.to_srgba_unmultiplied();
            self.rgba = [r, g, b, self.rgba[3]];
            change = Some(by_press);
        }
        hsva.a = self.rgba[3] as f32 / 255.0;
        self.hsva = Some(hsva);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (rect, _) = ui.allocate_exact_size(vec2(22.0, 20.0), Sense::hover());
            paint_chip(ui, rect, self.rgba);
            if let Some(typed) = hex_field(ui, &mut self.rgba, alpha, &id) {
                self.hsva = None;
                change = Some(typed);
            }
            let Some((target, picker)) = picker.as_mut() else {
                return;
            };
            let target = *target;
            let active = picker.target() == Some(target);
            let tip = t!("format.eyedropper_tip");
            let enabled = ui.is_enabled();
            let button = icons::icon_button_with_glyph(
                ui,
                Icon::Eyedropper,
                (vec2(28.0, 22.0), 15.0),
                icons::Frame::Tile,
                active,
                enabled,
                tip,
            );
            let label = t!("format.eyedropper");
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
            if button.clicked() {
                picker.toggle(ui.ctx(), target);
            }
        });
        if alpha {
            let mut opacity = self.rgba[3] as f32 / 2.55;
            let (_, changed) = HoverSlider::new(t!("format.opacity"), &mut opacity, 0.0..=100.0)
                .decimals(0)
                .suffix(" %")
                .width(WIDTH)
                .show(ui);
            if let Some(changed) = changed {
                self.rgba[3] = (opacity * 2.55).round() as u8;
                self.hsva = None;
                change = Some(changed);
            }
        }
        if let Some((target, picker)) = picker
            && picker.target() == Some(target)
        {
            picker.mark_shown(ui.ctx());
            ui.weak(t!("format.eyedropper_active"));
        }
        change
    }
}

/// A colour over a checkerboard, so its opacity shows.
fn paint_chip(ui: &Ui, rect: Rect, [r, g, b, a]: [u8; 4]) {
    let painter = ui.painter();
    let radius = CornerRadius::same(3);
    painter.rect_filled(rect, radius, Color32::WHITE);
    let cell = rect.height() / 2.0;
    for (k, x) in [rect.left(), rect.left() + cell, rect.left() + 2.0 * cell]
        .into_iter()
        .enumerate()
    {
        let top = if k % 2 == 0 {
            rect.top()
        } else {
            rect.top() + cell
        };
        let square = Rect::from_min_size(pos2(x, top), vec2(cell, cell)).intersect(rect);
        painter.rect_filled(square, 0.0, Color32::from_gray(200));
    }
    painter.rect(
        rect,
        radius,
        Color32::from_rgba_unmultiplied(r, g, b, a),
        Stroke::new(1.0, ui.visuals().widgets.inactive.bg_stroke.color),
        egui::StrokeKind::Inside,
    );
}

/// The code being typed.
#[derive(Debug, Clone)]
struct Typing {
    text: String,
    /// The colour before typing, which Escape puts back.
    original: [u8; 4],
    /// When the visit began, which names its gesture.
    since: f64,
}

/// The colour as a code, typed in place. What reads goes in as it is typed; what does not is
/// outlined in red and changes nothing. Escape puts back the colour from before typing.
fn hex_field(
    ui: &mut Ui,
    rgba: &mut [u8; 4],
    alpha: bool,
    target: impl std::hash::Hash + std::fmt::Debug,
) -> Option<Change> {
    let id = ui.make_persistent_id(("odc_hex", target));
    let typing_id = id.with("typing");
    let mut typing: Option<Typing> = ui.data(|d| d.get_temp(typing_id));
    let mut change = None;
    let focused = ui.memory(|m| m.has_focus(id));
    if focused
        && typing.is_some()
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        && let Some(t) = typing.take()
    {
        if *rgba != t.original {
            *rgba = t.original;
            change = Some(Change {
                gesture: Some(Gesture::of_field(id, t.since)),
            });
        }
        ui.memory_mut(|m| m.surrender_focus(id));
    }
    let mut text = typing
        .as_ref()
        .map_or_else(|| format_hex(*rgba, alpha), |t| t.text.clone());
    let field = ui.add(
        egui::TextEdit::singleline(&mut text)
            .id(id)
            .desired_width(78.0)
            .font(egui::TextStyle::Monospace)
            .hint_text("#RRGGBB"),
    );
    if field.has_focus() && typing.is_none() {
        typing = Some(Typing {
            text: text.clone(),
            original: *rgba,
            since: ui.input(|i| i.time),
        });
    }
    let read = parse_hex(&text, alpha);
    if let Some(t) = typing.as_mut()
        && field.changed()
    {
        t.text = text.clone();
        if let Some(Hex {
            rgb: [r, g, b],
            alpha: a,
        }) = read
        {
            let new = [r, g, b, a.unwrap_or(rgba[3])];
            if new != *rgba {
                *rgba = new;
                change = Some(Change {
                    gesture: Some(Gesture::of_field(id, t.since)),
                });
            }
        }
    }
    let invalid = typing.is_some() && read.is_none();
    if invalid {
        ui.painter().rect_stroke(
            field.rect.expand(1.0),
            CornerRadius::same(3),
            Stroke::new(1.5, ui.visuals().error_fg_color),
            egui::StrokeKind::Outside,
        );
    }
    let tip = match (invalid, alpha) {
        (true, true) => t!("format.hex_invalid_alpha"),
        (true, false) => t!("format.hex_invalid"),
        (false, _) => t!("format.hex"),
    };
    let field = field.on_hover_text(tip);
    if !field.has_focus() {
        typing = None;
    }
    ui.data_mut(|d| match typing {
        Some(t) => {
            d.insert_temp(typing_id, t);
        }
        None => {
            d.remove::<Typing>(typing_id);
        }
    });
    change
}

/// The saturation (across) and brightness (up) of `color`'s hue, picked with the pointer.
fn sv_square(ui: &mut Ui, color: &mut HsvaGamma) -> Option<Change> {
    let size = vec2(WIDTH, (WIDTH * 0.62).round());
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Slider, enabled, t!("format.saturation_value"))
    });
    let mut change = None;
    if let Some(p) = response.interact_pointer_pos() {
        let s = egui::remap_clamp(p.x, rect.left()..=rect.right(), 0.0..=1.0);
        let v = egui::remap_clamp(p.y, rect.bottom()..=rect.top(), 0.0..=1.0);
        if (s, v) != (color.s, color.v) {
            (color.s, color.v) = (s, v);
            change = Some(Change::by_press(ui));
        }
    }
    if ui.is_rect_visible(rect) {
        const N: u32 = 16;
        let mut mesh = Mesh::default();
        for row in 0..=N {
            for col in 0..=N {
                let (s, up) = (col as f32 / N as f32, row as f32 / N as f32);
                let at = pos2(
                    egui::lerp(rect.x_range(), s),
                    egui::lerp(rect.y_range(), up),
                );
                let shade = HsvaGamma {
                    s,
                    v: 1.0 - up,
                    a: 1.0,
                    ..*color
                };
                mesh.colored_vertex(at, shade.into());
            }
        }
        for row in 0..N {
            for col in 0..N {
                let k = row * (N + 1) + col;
                mesh.add_triangle(k, k + 1, k + N + 1);
                mesh.add_triangle(k + 1, k + N + 2, k + N + 1);
            }
        }
        let painter = ui.painter();
        painter.add(Shape::mesh(mesh));
        painter.rect_stroke(
            rect,
            0.0,
            ui.visuals().widgets.inactive.bg_stroke,
            egui::StrokeKind::Inside,
        );
        let at = pos2(
            egui::lerp(rect.x_range(), color.s),
            egui::lerp(rect.bottom()..=rect.top(), color.v),
        );
        let ring = if color.v > 0.5 && color.s < 0.5 {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        painter.circle_stroke(at, 5.0, Stroke::new(1.5, ring));
    }
    change
}

/// The hue of `color`, picked with the pointer.
fn hue_bar(ui: &mut Ui, color: &mut HsvaGamma) -> Option<Change> {
    let (rect, response) = ui.allocate_exact_size(vec2(WIDTH, 12.0), Sense::click_and_drag());
    let enabled = ui.is_enabled();
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, enabled, t!("format.hue")));
    let mut change = None;
    if let Some(p) = response.interact_pointer_pos() {
        let h = egui::remap_clamp(p.x, rect.left()..=rect.right(), 0.0..=1.0);
        if h != color.h {
            color.h = h;
            change = Some(Change::by_press(ui));
        }
    }
    if ui.is_rect_visible(rect) {
        const N: u32 = 36;
        let mut mesh = Mesh::default();
        for k in 0..=N {
            let h = k as f32 / N as f32;
            let x = egui::lerp(rect.x_range(), h);
            let hue: Color32 = HsvaGamma {
                h,
                s: 1.0,
                v: 1.0,
                a: 1.0,
            }
            .into();
            mesh.colored_vertex(pos2(x, rect.top()), hue);
            mesh.colored_vertex(pos2(x, rect.bottom()), hue);
            if k > 0 {
                let i = 2 * k;
                mesh.add_triangle(i - 2, i - 1, i);
                mesh.add_triangle(i - 1, i + 1, i);
            }
        }
        let painter = ui.painter();
        painter.add(Shape::mesh(mesh));
        let x = egui::lerp(rect.x_range(), color.h);
        let mark = Rect::from_center_size(pos2(x, rect.center().y), vec2(4.0, rect.height() + 2.0));
        painter.rect(
            mark,
            1.0,
            Color32::WHITE,
            Stroke::new(1.0, Color32::BLACK),
            egui::StrokeKind::Outside,
        );
    }
    change
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(rgb: [u8; 3]) -> Option<Hex> {
        Some(Hex { rgb, alpha: None })
    }

    #[test]
    fn codes_are_read_long_short_and_without_the_hash() {
        assert_eq!(parse_hex("#16A34A", false), rgb([22, 163, 74]));
        assert_eq!(parse_hex("16a34a", false), rgb([22, 163, 74]));
        assert_eq!(parse_hex("  #ffffff ", false), rgb([255, 255, 255]));
        assert_eq!(parse_hex("#F80", false), rgb([255, 136, 0]));
        assert_eq!(parse_hex("000", false), rgb([0, 0, 0]));
        // A Japanese input method's full-width characters.
        assert_eq!(
            parse_hex("\u{FF03}\u{FF26}\u{FF18}\u{FF10}", false),
            rgb([255, 136, 0])
        );
    }

    #[test]
    fn an_opacity_is_read_only_where_the_colour_has_one() {
        assert_eq!(parse_hex("#16A34A80", false), None);
        assert_eq!(parse_hex("#F808", false), None);
        let translucent = Some(Hex {
            rgb: [22, 163, 74],
            alpha: Some(128),
        });
        assert_eq!(parse_hex("#16A34A80", true), translucent);
        assert_eq!(
            parse_hex("#F808", true),
            Some(Hex {
                rgb: [255, 136, 0],
                alpha: Some(136)
            })
        );
        // Without one, the opacity is left as it is.
        assert_eq!(parse_hex("#16A34A", true), rgb([22, 163, 74]));
    }

    #[test]
    fn what_is_no_code_is_not_read() {
        for text in [
            "",
            "#",
            "#12",
            "#12345",
            "#1234567",
            "#123456789",
            "#GGGGGG",
            "red",
            "#12 456",
            "##123456",
            "#+12345",
        ] {
            assert_eq!(parse_hex(text, true), None, "{text:?}");
        }
    }

    #[test]
    fn codes_are_written_in_capitals() {
        assert_eq!(format_hex([22, 163, 74, 255], false), "#16A34A");
        assert_eq!(format_hex([22, 163, 74, 90], false), "#16A34A");
        assert_eq!(format_hex([22, 163, 74, 90], true), "#16A34A5A");
        assert_eq!(format_hex([22, 163, 74, 255], true), "#16A34A");
        let code = format_hex([1, 2, 3, 4], true);
        let back = parse_hex(&code, true).unwrap();
        assert_eq!((back.rgb, back.alpha), ([1, 2, 3], Some(4)));
    }
}
