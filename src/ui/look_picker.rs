//! The look list of the 3D and assembly views (see [`super::viewport3d::ViewLook`]): which
//! renderer and preset draws the model, and beside it, for the schematic and the sketch, a
//! second list with their options (ring mode and palette; the medium). Also their 輪郭線
//! checkbox, which works in every look.

use super::viewport3d::{LookKind, RingStyle, SchematicColors, SketchMedium, ViewLook};

/// The 輪郭線 checkbox, checked when `on` (the setting of the look shown); its new state, if
/// it was clicked. Greyed out unless `enabled` (in the standard renderer's wireframe, which
/// draws no atoms to outline).
pub fn outline(ui: &mut egui::Ui, on: bool, enabled: bool) -> Option<bool> {
    let mut checked = on;
    ui.add_enabled(
        enabled,
        egui::Checkbox::new(&mut checked, t!("three_d.view.outline")),
    )
    .on_hover_text(t!("three_d.view.outline_tip"))
    .on_disabled_hover_text(t!("three_d.view.outline_wireframe_tip"))
    .changed()
    .then_some(checked)
}

/// The lists for `look`, `id` telling them apart from another view's; the look picked, if
/// one was.
pub fn show(ui: &mut egui::Ui, id: &str, look: ViewLook) -> Option<ViewLook> {
    let mut picked = None;
    egui::ComboBox::from_id_salt((id, "kind"))
        .selected_text(look.kind.label())
        .show_ui(ui, |ui| {
            for kind in LookKind::ALL {
                if ui
                    .selectable_label(kind == look.kind, kind.label())
                    .clicked()
                {
                    picked = Some(ViewLook { kind, ..look });
                }
            }
        })
        .response
        .on_hover_text(t!("three_d.look.tip"));
    match look.kind {
        LookKind::Schematic => {
            let text = format!("{} · {}", look.rings.label(), look.palette.label());
            egui::ComboBox::from_id_salt((id, "schematic"))
                .selected_text(text)
                .show_ui(ui, |ui| {
                    ui.label(t!("three_d.look.rings"));
                    for rings in RingStyle::ALL {
                        if ui
                            .selectable_label(rings == look.rings, rings.label())
                            .clicked()
                        {
                            picked = Some(ViewLook { rings, ..look });
                        }
                    }
                    ui.separator();
                    ui.label(t!("three_d.look.palette"));
                    for palette in SchematicColors::ALL {
                        if ui
                            .selectable_label(palette == look.palette, palette.label())
                            .clicked()
                        {
                            picked = Some(ViewLook { palette, ..look });
                        }
                    }
                })
                .response
                .on_hover_text(t!("three_d.look.schematic_tip"));
        }
        LookKind::Sketch => {
            egui::ComboBox::from_id_salt((id, "sketch"))
                .selected_text(look.sketch.label())
                .show_ui(ui, |ui| {
                    for sketch in SketchMedium::ALL {
                        if ui
                            .selectable_label(sketch == look.sketch, sketch.label())
                            .clicked()
                        {
                            picked = Some(ViewLook { sketch, ..look });
                        }
                    }
                })
                .response
                .on_hover_text(t!("three_d.look.sketch_tip"));
        }
        _ => {}
    }
    picked.filter(|p| *p != look)
}
