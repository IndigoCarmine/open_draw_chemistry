//! The scale of the whole UI: how it starts, and Ctrl + and Ctrl -.

use crate::ui;

/// The UI scale on top of the OS's own (egui's zoom factor) until the user changes it with
/// Ctrl + / Ctrl - : slightly roomier than egui's default.
pub(super) const DEFAULT_UI_ZOOM: f32 = 1.1;

/// The range a remembered UI scale is kept to, so a bad state file cannot make the UI unusable.
pub(super) const UI_ZOOM_RANGE: std::ops::RangeInclusive<f32> = ui::UiZoom::RANGE;

/// `zoom` when it is usable as a UI scale, else the default.
pub(super) fn sanitized_ui_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(*UI_ZOOM_RANGE.start(), *UI_ZOOM_RANGE.end())
    } else {
        DEFAULT_UI_ZOOM
    }
}

/// Ctrl++ (or Ctrl+=) and Ctrl+- scale the whole UI, as egui's keyboard zoom did, taken at the
/// end of the frame like it so that whatever read them first keeps them. Ctrl+0 is not among
/// them: it fits the view (see [`OpenDrawApp::prepare_context`]).
pub(super) fn ui_zoom_keys(ctx: &egui::Context) {
    let (larger, smaller) = crate::input::take_ui_zoom_keys(ctx);
    if larger {
        set_ui_zoom(ctx, ui::UiZoom::In);
    }
    if smaller {
        set_ui_zoom(ctx, ui::UiZoom::Out);
    }
}

/// Change the UI scale by `change`, from the next frame on (when [`OpenDrawApp::ui`] also
/// remembers it).
pub(super) fn set_ui_zoom(ctx: &egui::Context, change: ui::UiZoom) {
    ctx.set_zoom_factor(change.after(ctx.zoom_factor()));
}

/// Scale the UI by `zoom` from the first frame on; only before that. A zoom factor multiplies
/// the OS's scale factor. (`set_pixels_per_point` would replace it instead, leaving the UI tiny
/// on a display scaled to 150% or 200%.)
///
/// Not by `set_zoom_factor`: that changes the zoom in the next pass, which egui then lays out for
/// the size of the pass before, rescaled, and not for the window's. Before the first pass that is
/// egui's placeholder of 10000 × 10000 points.
pub(super) fn start_ui_zoom(ctx: &egui::Context, zoom: f32) {
    ctx.options_mut(|o| o.zoom_factor = zoom);
}
