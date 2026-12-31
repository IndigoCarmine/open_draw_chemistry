//! The look of the 集合体 panel: its colours on the light and the dark theme, cards and the
//! small icon buttons on the cards. Its title, tabs and captions are every panel's
//! ([`crate::ui::panel`]).

use egui::{
    Color32, CornerRadius, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, Ui, vec2,
};

use crate::theme::{self, dark, light};
use crate::widgets::icons::{self, Icon, State};

/// Corner radius of the cards.
pub(super) const CARD_RADIUS: u8 = 8;

/// The panel's colours for the current theme.
#[derive(Debug, Clone, Copy)]
pub(super) struct Look {
    /// Body text.
    pub ink: Color32,
    pub muted: Color32,
    /// The brand orange.
    pub accent: Color32,
    /// The running counts between the steps: between muted and the accent.
    pub node: Color32,
    pub card: Color32,
    pub border: Color32,
    /// The pipeline's line and hollow nodes.
    pub line: Color32,
    /// The panel's own background.
    pub back: Color32,
    /// A delete button under the pointer.
    pub danger: Color32,
}

impl Look {
    pub fn of(ui: &Ui) -> Self {
        let v = ui.visuals();
        let dark_mode = v.dark_mode;
        let muted = theme::muted(dark_mode);
        let accent = theme::accent(dark_mode);
        let (card, border, line, danger) = if dark_mode {
            (
                dark::RAISED,
                dark::BORDER,
                Color32::from_rgb(0x5A, 0x50, 0x48),
                Color32::from_rgb(0xF2, 0x6D, 0x5E),
            )
        } else {
            (
                Color32::WHITE,
                light::BORDER,
                light::BORDER_STRONG,
                Color32::from_rgb(0xC6, 0x28, 0x28),
            )
        };
        Self {
            ink: v.widgets.noninteractive.fg_stroke.color,
            muted,
            accent,
            node: theme::mix(
                muted,
                if dark_mode {
                    accent
                } else {
                    theme::ORANGE_TEXT
                },
                0.4,
            ),
            card,
            border,
            line,
            back: v.panel_fill,
            danger,
        }
    }

    pub fn muted(&self, text: impl Into<String>) -> RichText {
        RichText::new(text).size(11.5).color(self.muted)
    }

    pub fn mono(&self, text: impl Into<String>, color: Color32) -> RichText {
        RichText::new(text).monospace().size(11.5).color(color)
    }
}

/// A white card with a subtle border (the accent when `selected`), as wide as the panel.
pub(super) fn card<R>(
    ui: &mut Ui,
    look: &Look,
    selected: bool,
    left: f32,
    contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let stroke = if selected {
        Stroke::new(1.5, look.accent)
    } else {
        Stroke::new(1.0, look.border)
    };
    egui::Frame::new()
        .fill(look.card)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(CARD_RADIUS))
        .inner_margin(Margin::symmetric(8, 6))
        .outer_margin(Margin {
            left: left as i8,
            ..Margin::ZERO
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            contents(ui)
        })
}

/// A dashed rounded outline around `rect`.
pub(super) fn dashed_box(ui: &Ui, rect: Rect, color: Color32) {
    let r = f32::from(CARD_RADIUS);
    let mut points: Vec<Pos2> = Vec::new();
    // Corners clockwise from the top left, each a quarter circle.
    let corners = [
        (rect.left_top() + vec2(r, r), 180.0f32),
        (rect.right_top() + vec2(-r, r), 270.0),
        (rect.right_bottom() + vec2(-r, -r), 0.0),
        (rect.left_bottom() + vec2(r, -r), 90.0),
    ];
    for (centre, start) in corners {
        for k in 0..=6 {
            let a = (start + 15.0 * k as f32).to_radians();
            points.push(centre + r * vec2(a.cos(), a.sin()));
        }
    }
    points.push(points[0]);
    ui.painter().extend(egui::Shape::dashed_line(
        &points,
        Stroke::new(1.0, color),
        4.0,
        3.0,
    ));
}

/// A small flat button showing `icon`: muted all over until hovered (then red for `danger`), so
/// that of a card's buttons only the one that is `on` has its accent.
pub(super) fn tool(
    ui: &mut Ui,
    look: &Look,
    icon: Icon,
    tooltip: &str,
    enabled: bool,
    danger: bool,
    on: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(20.0, 20.0), sense);
    if ui.is_rect_visible(rect) {
        let hovered = enabled && response.hovered();
        let state = if !enabled {
            State::Disabled
        } else if hovered {
            State::Hover
        } else {
            State::Normal
        };
        let colors = icons::button_colors(ui.visuals().dark_mode, state);
        if hovered {
            ui.painter().rect_filled(rect, 5.0, colors.ground);
        }
        let (ink, accent) = if hovered && danger {
            (look.danger, look.danger)
        } else if enabled && !hovered && !on {
            (look.muted, look.muted)
        } else {
            (colors.ink, colors.accent)
        };
        let icon_rect = Rect::from_center_size(rect.center(), vec2(13.0, 13.0));
        icons::paint(ui.painter(), icon_rect, icon, ink, accent);
    }
    response.on_hover_text(tooltip)
}
