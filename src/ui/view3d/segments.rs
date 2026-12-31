//! The 表示 tab's Segments section: the model's segments ([`crate::three_d::segments`]), each a
//! row with its colour, number, name, chain, atom count and an eye that shows or hides it;
//! opened, a row edits the segment's residue (name, number, chain), its colour rule and colour,
//! style, size and opacity. Below them the buttons that make segments — from the selection, by
//! molecule, by the drawing's labels — and let them all go.
//!
//! The section starts collapsed, and without segments holds only a line saying what they are
//! and the buttons, so that it is out of the way of whoever does not use them. Making or
//! letting go of segments goes through [`Command::Segments`] (one undoable step each, with a
//! message in the status bar); a segment's settings are changed here, the changes to one
//! segment made one after another one step ([`crate::three_d::Edit3d::edit_segment`]).

use egui::{Color32, RichText, Sense, Stroke, vec2};

use super::Ink;
use crate::document::Document;
use crate::three_d::segments::{
    Action, NUMBER_RANGE, SCALE_RANGE, Segment, SegmentColor, SegmentStyle, clean_chain, clean_name,
};
use crate::ui::Command;
use crate::ui::color_edit::ColorChoice;
use crate::ui::hover_slider::HoverSlider;
use crate::ui::viewport3d::Style3d;
use crate::widgets::button::Button;
use crate::widgets::icons::{self, Icon};

/// What the section keeps between frames: the row opened, the colour being chosen (its
/// controls keep the hue of a grey) and the name or chain being typed.
#[derive(Debug, Default)]
pub(super) struct SegmentsUi {
    open: Option<u32>,
    color: Option<(u32, ColorChoice)>,
    name: Option<(u32, String)>,
    chain: Option<(u32, String)>,
}

/// The section, for `doc`'s model (nothing without one to edit).
pub(super) fn section(
    ui: &mut egui::Ui,
    doc: &mut Document,
    state: &mut SegmentsUi,
    ink: &Ink,
    out: &mut Vec<Command>,
) {
    let Some((model, edit3d)) = doc.three_d.model_and_edit() else {
        return;
    };
    let count = edit3d.segments.list.len();
    let title = if count == 0 {
        t!("three_d.segments.header").to_owned()
    } else {
        t!("three_d.segments.header_count", count = count)
    };
    egui::CollapsingHeader::new(RichText::new(title).size(12.0))
        .id_salt("view3d_segments")
        .default_open(false)
        .show(ui, |ui| {
            if count == 0 {
                ui.label(ink.muted(t!("three_d.segments.hint")));
            }
            let counts = edit3d.segments.counts();
            for segment in edit3d.segments.list.clone() {
                let atoms = counts.get(&segment.id).copied().unwrap_or(0);
                let edited = row(ui, edit3d, &segment, atoms, state);
                let edited = if state.open == Some(segment.id) {
                    details(ui, edited, state, ink, out)
                } else {
                    edited
                };
                if edited != segment {
                    edit3d.edit_segment(model, edited, t!("three_d.segments.undo_settings"));
                }
            }
            if state
                .open
                .is_some_and(|id| edit3d.segments.segment(id).is_none())
            {
                *state = SegmentsUi::default();
            }
            buttons(ui, !edit3d.selected.is_empty(), count > 0, out);
        });
}

/// A segment's row: the button that opens it, its eye, its colour, and its number, name,
/// chain and atom count, which select its atoms when clicked (to show where it is). The
/// segment as the eye leaves it.
fn row(
    ui: &mut egui::Ui,
    edit3d: &mut crate::three_d::Edit3d,
    segment: &Segment,
    atoms: usize,
    state: &mut SegmentsUi,
) -> Segment {
    let mut edited = segment.clone();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let open = state.open == Some(segment.id);
        let (icon, tip) = if open {
            (Icon::ChevronUp, t!("three_d.segments.close_row"))
        } else {
            (Icon::ChevronDown, t!("three_d.segments.open_row"))
        };
        let size = vec2(18.0, 18.0);
        if icons::icon_button(ui, icon, size, icons::Frame::Flat, open, true, tip).clicked() {
            state.open = (!open).then_some(segment.id);
        }
        let (icon, tip) = if segment.visible {
            (Icon::Eye, t!("three_d.segments.hide"))
        } else {
            (Icon::EyeClosed, t!("three_d.segments.show"))
        };
        if icons::icon_button(ui, icon, size, icons::Frame::Flat, false, true, tip).clicked() {
            edited.visible = !segment.visible;
        }
        swatch(ui, segment);
        let members = edit3d.segments.atoms_of(segment.id);
        let selected = !members.is_empty()
            && edit3d.selected.len() == members.len()
            && members.iter().all(|a| edit3d.selected.contains(a));
        let chain = if segment.chain == ' ' {
            "-".to_owned()
        } else {
            segment.chain.to_string()
        };
        let text = format!(
            "{} {} {} · {}",
            segment.number,
            segment.name,
            chain,
            tn!("three_d.segments.atoms", atoms)
        );
        let label = ui
            .selectable_label(selected, RichText::new(text).size(12.0))
            .on_hover_text(t!("three_d.segments.row_tip"));
        if label.clicked() {
            edit3d.selected = members.into_iter().collect();
            edit3d.report = None;
        }
    });
    edited
}

/// A chip of the segment's colour, or a hollow one while it follows the view or colours by
/// element.
fn swatch(ui: &mut egui::Ui, segment: &Segment) {
    let (rect, response) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
    let stroke = Stroke::new(1.0, ui.visuals().widgets.noninteractive.fg_stroke.color);
    let [r, g, b] = segment.rgb;
    let fill = if segment.color.uses_rgb() {
        Color32::from_rgb(r, g, b)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect(
        rect.shrink(1.0),
        3.0,
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    response.on_hover_text(segment.color.label());
}

/// An opened row's settings: the residue's name, number and chain, the colour rule and
/// colour, the style, the size and the opacity, and the button that lets the segment go. The
/// segment as they leave it.
fn details(
    ui: &mut egui::Ui,
    mut edited: Segment,
    state: &mut SegmentsUi,
    ink: &Ink,
    out: &mut Vec<Command>,
) -> Segment {
    let id = edited.id;
    ui.indent(("view3d_segment", id), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(ink.muted(t!("three_d.segments.name")));
            if let Some(name) = typed(ui, &mut state.name, id, &edited.name, 3, "name")
                && name.chars().any(|c| c.is_ascii_graphic())
            {
                edited.name = clean_name(&name);
            }
            ui.label(ink.muted(t!("three_d.segments.number")));
            ui.add(egui::DragValue::new(&mut edited.number).range(NUMBER_RANGE));
            ui.label(ink.muted(t!("three_d.segments.chain")));
            let chain = edited.chain.to_string();
            if let Some(typed) = typed(ui, &mut state.chain, id, &chain, 1, "chain")
                && let Some(c) = typed.chars().next()
            {
                edited.chain = clean_chain(c);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(ink.muted(t!("three_d.segments.color")));
            egui::ComboBox::from_id_salt(("view3d_segment_color", id))
                .selected_text(edited.color.label())
                .show_ui(ui, |ui| {
                    for rule in SegmentColor::ALL {
                        ui.selectable_value(&mut edited.color, rule, rule.label());
                    }
                });
        });
        if edited.color.uses_rgb() {
            let [r, g, b] = edited.rgb;
            let current = matches!(&state.color,
                Some((open, choice)) if *open == id && choice.rgba[..3] == edited.rgb);
            if !current {
                state.color = Some((id, ColorChoice::from([r, g, b, 255])));
            }
            if let Some((_, choice)) = &mut state.color
                && choice
                    .ui_without_eyedropper(ui, ("view3d_segment", id))
                    .is_some()
            {
                let [r, g, b, _] = choice.rgba;
                edited.rgb = [r, g, b];
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(ink.muted(t!("three_d.segments.style")));
            egui::ComboBox::from_id_salt(("view3d_segment_style", id))
                .selected_text(style_label(edited.style))
                .show_ui(ui, |ui| {
                    for style in SegmentStyle::ALL {
                        ui.selectable_value(&mut edited.style, style, style_label(style));
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(ink.muted(t!("three_d.segments.scale")));
            HoverSlider::new(t!("three_d.segments.scale"), &mut edited.scale, SCALE_RANGE)
                .decimals(2)
                .suffix(" ×")
                .width(110.0)
                .show(ui);
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(ink.muted(t!("three_d.segments.opacity")));
            let mut percent = edited.opacity * 100.0;
            let (_, changed) =
                HoverSlider::new(t!("three_d.segments.opacity"), &mut percent, 0.0..=100.0)
                    .decimals(0)
                    .suffix(" %")
                    .width(110.0)
                    .show(ui);
            if changed.is_some() {
                edited.opacity = percent / 100.0;
            }
        });
        if ui
            .add(Button::new(t!("three_d.segments.release")).small())
            .on_hover_text(t!("three_d.segments.release_tip"))
            .clicked()
        {
            out.push(Command::Segments(Action::Release(id)));
        }
    });
    edited
}

/// A short text field for `value` of segment `id`, at most `limit` characters: what is typed
/// stays in `draft` while the field has the focus, so a field emptied to type anew is not
/// filled again at once. The text when it was changed this frame.
fn typed(
    ui: &mut egui::Ui,
    draft: &mut Option<(u32, String)>,
    id: u32,
    value: &str,
    limit: usize,
    what: &str,
) -> Option<String> {
    let mut text = match draft {
        Some((d, text)) if *d == id => text.clone(),
        _ => value.to_owned(),
    };
    let field = ui.add(
        egui::TextEdit::singleline(&mut text)
            .id_salt(("view3d_segment_field", what, id))
            .char_limit(limit)
            .desired_width(12.0 * limit as f32 + 8.0),
    );
    if field.has_focus() {
        *draft = Some((id, text.clone()));
    } else if draft.as_ref().is_some_and(|(d, _)| *d == id) {
        *draft = None;
    }
    field.changed().then_some(text)
}

/// A segment style's name: following the view, or the style's own.
fn style_label(style: SegmentStyle) -> &'static str {
    match style {
        SegmentStyle::FollowView => t!("three_d.segments.style_follow_view"),
        SegmentStyle::BallAndStick => Style3d::BallAndStick.label(),
        SegmentStyle::Spheres => Style3d::Spheres.label(),
        SegmentStyle::Wireframe => Style3d::Wireframe.label(),
    }
}

/// The buttons that make segments — from the atoms selected (greyed out, saying how to select
/// them, while there are none), by molecule, by the drawing's labels — and, with some, the
/// one that lets them all go.
fn buttons(ui: &mut egui::Ui, has_selection: bool, has_segments: bool, out: &mut Vec<Command>) {
    ui.horizontal_wrapped(|ui| {
        let from = ui
            .add_enabled(
                has_selection,
                Button::new(t!("three_d.segments.from_selection")).small(),
            )
            .on_hover_text(t!("three_d.segments.from_selection_tip"))
            .on_disabled_hover_text(t!("three_d.segments.select_first"));
        if from.clicked() {
            out.push(Command::Segments(Action::FromSelection));
        }
        if ui
            .add(Button::new(t!("three_d.segments.by_molecule")).small())
            .on_hover_text(t!("three_d.segments.by_molecule_tip"))
            .clicked()
        {
            out.push(Command::Segments(Action::ByMolecule));
        }
        if ui
            .add(Button::new(t!("three_d.segments.by_label")).small())
            .on_hover_text(t!("three_d.segments.by_label_tip"))
            .clicked()
        {
            out.push(Command::Segments(Action::ByLabel));
        }
        if has_segments
            && ui
                .add(Button::new(t!("three_d.segments.release_all")).small())
                .on_hover_text(t!("three_d.segments.release_all_tip"))
                .clicked()
        {
            out.push(Command::Segments(Action::ReleaseAll));
        }
    });
}
