//! Copying what the 3D and the assembly view show, as it is shown.

use super::OpenDrawApp;
use crate::theme;
use crate::ui;

impl OpenDrawApp {
    /// Copy the 3D view as it is shown: the model, its style and camera, and its picture with a
    /// transparent background (see [`crate::ole::copy_3d`]).
    pub(super) fn copy_3d(&mut self, ctx: &egui::Context) {
        let Some(model) = self.active_doc().and_then(|d| d.three_d.model()) else {
            self.status = t!("app.status.no_3d_model_to_export").to_owned();
            return;
        };
        let Some(render_state) = &self.render_state else {
            self.status = t!("three_d.error.no_gpu").to_owned();
            return;
        };
        let look = self.shown_look_3d();
        let copied = ui::viewport3d::Viewport3d::render_picture(render_state, model, &look)
            .and_then(|picture| {
                crate::ole_server::model3d::Object3d::new(model, look, Some(&picture))
                    .map_err(|e| e.to_string())
            })
            .and_then(|object| crate::ole::copy_3d(&object, ctx));
        self.status = match copied {
            Ok(message) => message.to_owned(),
            Err(e) => t!("app.status.copy_failed", error = e),
        };
    }

    /// Copy the assembly view as it was last drawn: its picture with a transparent background,
    /// the one 画像を保存 writes. (An assembly has no embedded-object form, as the 3D model's
    /// MOL2 object is: pasted, it is a picture.)
    pub(super) fn copy_assembly(&mut self, ctx: &egui::Context) {
        let shown = self
            .active_doc_mut()
            .is_some_and(|doc| doc.assembly.built().is_ok_and(|b| !b.is_empty()));
        if !shown {
            self.status = t!("app.status.no_assembly_to_export").to_owned();
            return;
        }
        let Some(render_state) = &self.render_state else {
            self.status = t!("three_d.error.no_gpu").to_owned();
            return;
        };
        let picture = self.assembly_view.render_png(render_state).and_then(|png| {
            image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                .map(|image| image.to_rgba8())
                .map_err(|e| e.to_string())
        });
        self.status = match picture {
            Ok(rgba) => {
                let size = [rgba.width() as usize, rgba.height() as usize];
                ctx.copy_image(egui::ColorImage::from_rgba_unmultiplied(size, &rgba));
                t!("ole.clipboard.copied_assembly_image").to_owned()
            }
            Err(e) => t!("app.status.copy_failed", error = e),
        };
    }

    /// The look of the 3D view as it is shown: its style, outline and camera, and its size.
    pub(super) fn shown_look_3d(&self) -> crate::ole_server::model3d::Look3d {
        // The camera only when the viewer is showing this model (it frames it otherwise).
        let (camera, points) = match self.view3d.camera() {
            Some((camera, points)) if self.view.is_3d() => (Some(camera), [points.x, points.y]),
            _ => (None, [0.0, 0.0]),
        };
        crate::ole_server::model3d::Look3d {
            look: self.view3d.look,
            light_background: self.light_3d_background(),
            segments: self
                .active_doc()
                .map(|d| d.three_d.edit.segments.clone())
                .unwrap_or_default(),
            ..crate::ole_server::model3d::Look3d::of_view(
                self.view3d.style,
                self.view3d.outlines.get(self.view3d.look.kind),
                camera,
                points,
            )
        }
    }

    /// Whether the 3D view shows its model on a light background (its look's, or the one
    /// picked): the standard renderer then takes the light background's atom colours.
    pub(super) fn light_3d_background(&self) -> bool {
        let shown = self.view3d.look.screen_background(self.view3d.background);
        theme::is_light_ground(ui::background::color(shown))
    }

    /// The background the 3D and the assembly viewers show (straight RGB): they share it.
    pub(super) fn viewer_background(&self) -> [u8; 3] {
        self.view3d.display().screen_background()
    }
}
