//! A number field that turns into a slider under the pointer.
//!
//! At rest it is a box showing its value. Under the pointer it shows where the value lies in
//! its range, and a drag sets the value from the pointer's place along the box as a slider
//! would (with Shift held, the drag moves it a tenth as fast from where it was, for fine
//! work). A click (or Enter or Space on it) opens the box for typing a value: what parses goes
//! in as it is typed, Enter or a click elsewhere keeps it, Escape puts back the value it had.
//! Typed values are kept within the range and rounded to the shown decimals, the unit may be
//! typed or left out, and a decimal comma or full-width digits are read too.
//!
//! The slider may span less than the range ([`HoverSlider::slider_range`]): the values that
//! matter most, finely, with the rest of the range left to typing.
//!
//! [`HoverSlider::show`] reports the [`Gesture`] each change belongs to, so a whole drag or a
//! whole visit to the box can make one undo step ([`super::live`]).

use std::ops::RangeInclusive;

use egui::{Align2, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::live::{Change, Gesture};

/// Clamp `value` into `range` (its lower end for a NaN).
pub fn clamp(value: f32, range: &RangeInclusive<f32>) -> f32 {
    if value.is_nan() {
        *range.start()
    } else {
        value.clamp(*range.start(), *range.end())
    }
}

/// `value` rounded to `decimals` places.
pub fn round(value: f32, decimals: usize) -> f32 {
    let scale = 10f32.powi(decimals as i32);
    (value * scale).round() / scale
}

/// `value` with at most `decimals` places, without trailing zeros, then `suffix`: `0.6 pt`,
/// `35 %`, `0.12`, `-1.5`.
pub fn format(value: f32, decimals: usize, suffix: &str) -> String {
    let mut text = format!("{:.*}", decimals, round(value, decimals));
    if text.contains('.') {
        text.truncate(text.trim_end_matches('0').trim_end_matches('.').len());
    }
    if text == "-0" {
        text = "0".to_owned();
    }
    format!("{text}{suffix}")
}

/// A typed value: a number, with or without `suffix`, a decimal comma or full-width characters
/// allowed, kept within `range` and rounded to `decimals` places. `None` when it is no number.
pub fn parse(
    text: &str,
    suffix: &str,
    range: &RangeInclusive<f32>,
    decimals: usize,
) -> Option<f32> {
    let text: String = half_width(text)
        .chars()
        .map(|c| match c {
            ',' => '.',
            // A minus sign, and the long-vowel mark a Japanese input method gives for one.
            '\u{2212}' | '\u{30FC}' => '-',
            _ => c,
        })
        .collect();
    let text = text.trim();
    let suffix = suffix.trim();
    let text = if suffix.is_empty() {
        text
    } else {
        text.strip_suffix(suffix).unwrap_or(text).trim_end()
    };
    let value: f32 = text.parse().ok()?;
    value
        .is_finite()
        .then(|| clamp(round(value, decimals), range))
}

/// `text` with full-width letters, digits and signs (a Japanese input method's) and the
/// ideographic space as their ASCII counterparts.
pub fn half_width(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{3000}' => ' ',
            _ => c,
        })
        .collect()
}

/// The value at `x` across `span` (the box's left to right), rounded to `decimals` places.
pub fn value_at(
    x: f32,
    span: RangeInclusive<f32>,
    range: &RangeInclusive<f32>,
    decimals: usize,
) -> f32 {
    let t = ((x - span.start()) / (span.end() - span.start())).clamp(0.0, 1.0);
    let t = if t.is_nan() { 0.0 } else { t };
    let value = range.start() + t * (range.end() - range.start());
    clamp(round(value, decimals), range)
}

/// Where `value` lies across `range`, from 0 to 1.
fn fraction(value: f32, range: &RangeInclusive<f32>) -> f32 {
    let span = range.end() - range.start();
    if span <= 0.0 {
        0.0
    } else {
        ((value - range.start()) / span).clamp(0.0, 1.0)
    }
}

/// The box being typed in.
#[derive(Debug, Clone)]
struct Typing {
    text: String,
    /// The value before typing, which Escape puts back.
    original: f32,
    /// When the visit began, which names its gesture.
    since: f64,
    /// The frame it began in: the text box takes the keyboard in the next one.
    frame: u64,
}

/// A number field that turns into a slider under the pointer (see the module documentation).
pub struct HoverSlider<'a> {
    label: &'a str,
    value: &'a mut f32,
    range: RangeInclusive<f32>,
    decimals: usize,
    suffix: &'a str,
    width: f32,
    tip: Option<&'a str>,
    slider: Option<RangeInclusive<f32>>,
}

impl<'a> HoverSlider<'a> {
    /// A field for `value` within `range`, named `label` (for screen readers, and its id).
    pub fn new(label: &'a str, value: &'a mut f32, range: RangeInclusive<f32>) -> Self {
        Self {
            label,
            value,
            range,
            decimals: 2,
            suffix: "",
            width: 96.0,
            tip: None,
            slider: None,
        }
    }

    /// Show and round to this many decimal places (2 unless set).
    pub fn decimals(mut self, decimals: usize) -> Self {
        self.decimals = decimals;
        self
    }

    /// The unit after the value, with its space: `" pt"`, `" %"`.
    pub fn suffix(mut self, suffix: &'a str) -> Self {
        self.suffix = suffix;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Let the slider span only `slider` (within the range), for finer steps over the values
    /// that matter; a value outside it can still be typed. The whole range unless set.
    pub fn slider_range(mut self, slider: RangeInclusive<f32>) -> Self {
        self.slider = Some(slider);
        self
    }

    /// What the value is, shown on hover above how the field is used.
    pub fn tip(mut self, tip: &'a str) -> Self {
        self.tip = Some(tip);
        self
    }

    /// Show the field. Returns its response (`changed` when the value changed) and the change,
    /// with the gesture it is part of.
    pub fn show(self, ui: &mut Ui) -> (egui::Response, Option<Change>) {
        let Self {
            label,
            value,
            range,
            decimals,
            suffix,
            width,
            tip,
            slider,
        } = self;
        let slide = slider.unwrap_or_else(|| range.clone());
        let id = ui.make_persistent_id(("odc_hover_slider", label));
        let typing_id = id.with("typing");
        let text_id = id.with("text");
        let mut typing: Option<Typing> = ui.data(|d| d.get_temp(typing_id));
        let size = vec2(width, ui.spacing().interact_size.y);
        // Its own width, also in a menu, which stretches what it lays out across itself.
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let sense = if typing.is_some() {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        };
        let mut response = ui.interact(rect, id, sense);
        let enabled = ui.is_enabled();
        let shown = *value;
        response.widget_info(|| egui::WidgetInfo::slider(enabled, shown as f64, label));
        let mut change = None;
        let mut set = |value: &mut f32, new: f32, gesture: Option<Gesture>| {
            if new != *value {
                *value = new;
                change = Some(Change { gesture });
            }
        };

        match typing.as_mut() {
            None => {
                if response.dragged()
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    let fine = ui.input(|i| i.modifiers.shift);
                    let new = if fine {
                        let per_point = (slide.end() - slide.start()) / rect.width().max(1.0);
                        let moved = *value + response.drag_delta().x * per_point * 0.1;
                        clamp(round(moved, decimals), &range)
                    } else {
                        value_at(pos.x, rect.x_range().into(), &slide, decimals)
                    };
                    set(value, new, Gesture::of_press(ui));
                } else if response.clicked() {
                    // Type a value: the box opens with the number selected.
                    let text = format(*value, decimals, "");
                    let mut state = egui::text_edit::TextEditState::default();
                    let all = egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(text.chars().count()),
                    );
                    state.cursor.set_char_range(Some(all));
                    state.store(ui.ctx(), text_id);
                    ui.memory_mut(|m| m.request_focus(text_id));
                    typing = Some(Typing {
                        text,
                        original: *value,
                        since: ui.input(|i| i.time),
                        frame: ui.ctx().cumulative_frame_nr(),
                    });
                }
                if ui.is_rect_visible(rect) {
                    paint(
                        ui,
                        rect,
                        &response,
                        *value,
                        &slide,
                        &format(*value, decimals, suffix),
                    );
                }
            }
            Some(t) => {
                let gesture = Gesture::of_field(text_id, t.since);
                let focused = ui.memory(|m| m.has_focus(text_id));
                let escape = focused
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                if escape {
                    set(value, t.original, Some(gesture));
                    ui.memory_mut(|m| m.surrender_focus(text_id));
                    typing = None;
                } else {
                    let edit = egui::TextEdit::singleline(&mut t.text)
                        .id(text_id)
                        .align(Align2::CENTER_CENTER)
                        .desired_width(rect.width());
                    let field = ui.put(rect, edit);
                    let parsed = parse(&t.text, suffix, &range, decimals);
                    if field.changed()
                        && let Some(new) = parsed
                    {
                        set(value, new, Some(gesture));
                    }
                    if parsed.is_none() {
                        ui.painter().rect_stroke(
                            field.rect.expand(1.0),
                            CornerRadius::same(3),
                            Stroke::new(1.5, ui.visuals().error_fg_color),
                            egui::StrokeKind::Outside,
                        );
                    }
                    // Done when the box lets the keyboard go, or never took it (the popover
                    // closed under it).
                    let started = ui.ctx().cumulative_frame_nr() > t.frame + 1;
                    if field.lost_focus() || (started && !field.has_focus()) {
                        typing = None;
                    }
                }
            }
        }
        ui.data_mut(|d| match typing {
            Some(t) => {
                d.insert_temp(typing_id, t);
            }
            None => {
                d.remove::<Typing>(typing_id);
            }
        });
        if change.is_some() {
            response.mark_changed();
        }
        let how = t!("format.slider_tip");
        let response = match tip {
            Some(tip) => response.on_hover_text(format!("{tip}\n{how}")),
            None => response.on_hover_text(how),
        };
        (response, change)
    }
}

/// The field at rest, or as a slider while under the pointer or dragged.
fn paint(
    ui: &Ui,
    rect: Rect,
    response: &egui::Response,
    value: f32,
    range: &RangeInclusive<f32>,
    text: &str,
) {
    let visuals = ui.visuals();
    let widget = ui.style().interact(response);
    let enabled = ui.is_enabled();
    let painter = ui.painter();
    let radius = CornerRadius::same(3);
    painter.rect(
        rect,
        radius,
        visuals.text_edit_bg_color(),
        widget.bg_stroke,
        egui::StrokeKind::Inside,
    );
    let sliding = enabled && (response.hovered() || response.dragged() || response.has_focus());
    if sliding {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        let inner = rect.shrink(1.5);
        let x_at = |v: f32| inner.left() + fraction(v, range) * inner.width();
        // From zero where the range spans it (an offset), else from the left.
        let from = if *range.start() < 0.0 && *range.end() > 0.0 {
            x_at(0.0)
        } else {
            inner.left()
        };
        let x = x_at(value);
        let fill = Rect::from_x_y_ranges(from.min(x)..=from.max(x), inner.y_range());
        let accent = visuals.selection.bg_fill;
        painter.rect_filled(fill, radius, accent.gamma_multiply(0.8));
        painter.line_segment(
            [Pos2::new(x, inner.top()), pos2(x, inner.bottom())],
            Stroke::new(2.0, accent),
        );
    }
    let ink = if enabled {
        widget.text_color()
    } else {
        visuals.weak_text_color()
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        egui::TextStyle::Body.resolve(ui.style()),
        if enabled {
            ink
        } else {
            ink.gamma_multiply(0.6)
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::appearance::tests::Harness;

    #[test]
    fn values_are_clamped_and_rounded() {
        let range = 0.0..=3.0;
        assert_eq!(clamp(-1.0, &range), 0.0);
        assert_eq!(clamp(4.0, &range), 3.0);
        assert_eq!(clamp(f32::NAN, &range), 0.0);
        assert_eq!(round(0.123, 2), 0.12);
        assert_eq!(round(35.4, 0), 35.0);
        assert_eq!(value_at(50.0, 0.0..=100.0, &(0.0..=100.0), 0), 50.0);
        assert_eq!(value_at(-20.0, 0.0..=100.0, &(0.0..=100.0), 0), 0.0);
        assert_eq!(value_at(250.0, 0.0..=100.0, &(-3.0..=3.0), 2), 3.0);
        assert_eq!(value_at(25.0, 0.0..=100.0, &(-3.0..=3.0), 2), -1.5);
    }

    #[test]
    fn values_are_shown_without_trailing_zeros() {
        assert_eq!(format(0.6, 2, " pt"), "0.6 pt");
        assert_eq!(format(1.0, 2, " pt"), "1 pt");
        assert_eq!(format(0.12, 2, ""), "0.12");
        assert_eq!(format(35.294, 0, " %"), "35 %");
        assert_eq!(format(-0.001, 2, ""), "0");
        assert_eq!(format(-1.5, 2, ""), "-1.5");
        assert_eq!(format(20.0, 0, ""), "20");
    }

    #[test]
    fn typed_values_are_read_kindly() {
        let percent = 0.0..=100.0;
        assert_eq!(parse("35", " %", &percent, 0), Some(35.0));
        assert_eq!(parse(" 35 % ", " %", &percent, 0), Some(35.0));
        assert_eq!(parse("35%", " %", &percent, 0), Some(35.0));
        assert_eq!(parse("３５％", " %", &percent, 0), Some(35.0));
        assert_eq!(parse("150", " %", &percent, 0), Some(100.0));
        assert_eq!(parse("-5", " %", &percent, 0), Some(0.0));
        assert_eq!(parse("0,25", "", &(-3.0..=3.0), 2), Some(0.25));
        assert_eq!(parse("1.234", " pt", &(0.1..=10.0), 2), Some(1.23));
        assert_eq!(parse("abc", "", &percent, 0), None);
        assert_eq!(parse("", "", &percent, 0), None);
        assert_eq!(parse("inf", "", &percent, 0), None);
        assert_eq!(parse("NaN", "", &percent, 0), None);
    }

    /// A slider narrower than the range: a drag reaches only its ends, finely, while typing
    /// still reaches the whole range.
    #[test]
    fn a_narrower_slider_is_finer_and_typing_reaches_the_range() {
        let range = 0.1..=10.0;
        let slide = 0.3..=3.0;
        // Across 110 points, a step of the pointer is about 0.025 pt.
        let step = value_at(56.0, 0.0..=110.0, &slide, 2) - value_at(55.0, 0.0..=110.0, &slide, 2);
        assert!(step > 0.0 && step <= 0.03, "{step}");
        assert_eq!(value_at(500.0, 0.0..=110.0, &slide, 2), 3.0);
        assert_eq!(value_at(-50.0, 0.0..=110.0, &slide, 2), 0.3);

        let mut value = 1.0f32;
        let mut h = Harness::new();
        // In blocks: `show` borrows `value`.
        {
            let mut show = |ui: &mut Ui| {
                HoverSlider::new("width", &mut value, range.clone())
                    .slider_range(slide.clone())
                    .width(110.0)
                    .show(ui);
            };
            h.frame(Vec::new(), &mut show);
            let at = h.pos("width");
            let right = pos2(at.x + 200.0, at.y);
            h.frame(vec![egui::Event::PointerMoved(at)], &mut show);
            h.frame(vec![pointer(at, true)], &mut show);
            h.frame(vec![egui::Event::PointerMoved(right)], &mut show);
            h.frame(vec![pointer(right, false)], &mut show);
            h.frame(Vec::new(), &mut show);
            h.click_at(at, egui::PointerButton::Primary, &mut show);
            h.frame(Vec::new(), &mut show);
        }
        assert_eq!(value, 3.0, "a drag stops at the slider's end");
        {
            let mut show = |ui: &mut Ui| {
                HoverSlider::new("width", &mut value, range.clone())
                    .slider_range(slide.clone())
                    .width(110.0)
                    .show(ui);
            };
            h.type_text("8", &mut show);
        }
        assert_eq!(value, 8.0, "typing reaches the whole range");
    }

    fn pointer(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// A drag sets the value from the pointer's place, within the range, as one gesture; a
    /// click opens the box, and a typed value goes in as it is typed.
    #[test]
    fn a_drag_slides_and_a_click_types() {
        let mut value = 0.5f32;
        let mut changes: Vec<Change> = Vec::new();
        let mut h = Harness::new();
        // In blocks: `show` borrows `value` and `changes`.
        let at = {
            let mut show = |ui: &mut Ui| {
                let (_, change) = HoverSlider::new("blur", &mut value, 0.0..=3.0)
                    .width(100.0)
                    .show(ui);
                changes.extend(change);
            };
            h.frame(Vec::new(), &mut show);
            let at = h.pos("blur");
            let left = at.x - 50.0;
            // Press at the middle, drag to the right end and beyond.
            h.frame(vec![egui::Event::PointerMoved(at)], &mut show);
            h.frame(vec![pointer(at, true)], &mut show);
            for x in [left + 60.0, left + 80.0, left + 140.0] {
                h.frame(vec![egui::Event::PointerMoved(pos2(x, at.y))], &mut show);
            }
            let end = pos2(left + 140.0, at.y);
            h.frame(vec![pointer(end, false)], &mut show);
            h.frame(Vec::new(), &mut show);
            at
        };
        assert_eq!(value, 3.0, "kept within the range");
        assert!(changes.len() >= 2, "{changes:?}");
        let first = changes[0].gesture;
        assert!(first.is_some());
        assert!(changes.iter().all(|c| c.gesture == first), "one gesture");

        // A click opens the box; typing a number puts it in.
        let mut changes: Vec<Change> = Vec::new();
        {
            let mut show = |ui: &mut Ui| {
                let (_, change) = HoverSlider::new("blur", &mut value, 0.0..=3.0)
                    .width(100.0)
                    .show(ui);
                changes.extend(change);
            };
            h.click_at(at, egui::PointerButton::Primary, &mut show);
            h.frame(Vec::new(), &mut show);
            h.type_text("1.25", &mut show);
        }
        assert_eq!(value, 1.25);
        assert!(
            changes
                .iter()
                .all(|c| c.gesture.is_some() && c.gesture != first)
        );
    }
}
