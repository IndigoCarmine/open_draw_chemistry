//! How the 3D and assembly views answer the mouse and the trackpad, frame by frame, against the
//! traces recorded in `tests/data/feel/` (see [`chembuider_rs::feel`]). No GPU is needed.
//!
//! `view3d_mouse.txt` is not to change when the trackpad is tuned: only `view3d_trackpad.txt`
//! is. To record a trace anew, delete its file and run the tests twice.

use chembuider_rs::feel::{Script, Trace, check, mouse_scripts, trackpad_scripts};
use egui::{Pos2, Rect, Sense};
use moleucle_3dview_rs::Camera as _;

use super::Viewport3d;

const SCREEN: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(800.0, 600.0));

/// What the view's owner claims of the input.
#[derive(Clone, Copy)]
struct Claims {
    /// A bond is picked: the wheel turns it.
    wheel: bool,
    /// There is something to move or select: the left drag does that.
    drag: bool,
}

/// Play `script` to an empty view, and what the frames leave behind: the camera, and what was
/// handed to the view's owner.
fn play(name: String, claims: Claims, script: Script) -> Trace {
    let ctx = egui::Context::default();
    let mut view = Viewport3d::new();
    view.camera.radius = 4.0;
    view.camera.set_aspect(SCREEN.aspect_ratio());
    view.claim_drag(claims.drag);
    let mut states = Vec::new();
    for raw in script.play(SCREEN) {
        let mut state = String::new();
        ctx.run_ui(raw, |ui| {
            let rect = SCREEN.shrink(20.0);
            let response = ui.interact(rect, ui.scope_id().with("view"), Sense::click_and_drag());
            let frame = view.interact(ui.ctx(), &response, claims.wheel);
            let (c, r) = (view.camera.center, view.camera.rotation);
            state = format!(
                "centre {:.4} {:.4} {:.4} turned {:.4} {:.4} {:.4} {:.4} distance {:.4}",
                c.x, c.y, c.z, r.w, r.x, r.y, r.z, view.camera.radius
            );
            if frame.wheel_notches != 0.0 {
                state += &format!(" notches {:.4}", frame.wheel_notches);
            }
            if let Some(drag) = frame.drag {
                state += &format!(" drag {:.4} {:.4}", drag.x, drag.y);
            }
            if let Some(hit) = frame.primary {
                state += &format!(" click {hit:?}");
            }
            if let Some(hit) = frame.secondary {
                state += &format!(" right-click {hit:?}");
            }
        })
        .textures_delta
        .clear();
        states.push(state);
    }
    (name, states)
}

fn traces(scripts: fn(Pos2) -> Vec<(String, Script)>) -> Vec<Trace> {
    let at = Pos2::new(300.0, 200.0);
    let mut traces = Vec::new();
    for (what, wheel, drag) in [
        ("nothing claimed", false, false),
        ("wheel and drag claimed", true, true),
    ] {
        for (name, script) in scripts(at) {
            traces.push(play(
                format!("{name}, {what}"),
                Claims { wheel, drag },
                script,
            ));
        }
    }
    traces
}

#[test]
fn the_mouse_feels_as_recorded() {
    let file = "tests/data/feel/view3d_mouse.txt";
    check(env!("CARGO_MANIFEST_DIR"), file, &traces(mouse_scripts));
}

#[test]
fn the_trackpad_feels_as_recorded() {
    let file = "tests/data/feel/view3d_trackpad.txt";
    check(env!("CARGO_MANIFEST_DIR"), file, &traces(trackpad_scripts));
}
