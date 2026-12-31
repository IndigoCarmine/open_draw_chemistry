//! Gliding from one view to another: what fitting a view to its window (全体表示) does, in the
//! drawing, the 3D view and the assembly view, instead of jumping there.
//!
//! The speed follows a trapezoid: it rises evenly, holds, and falls evenly to a stop.

/// How long a glide takes, in seconds.
pub const DURATION: f64 = 0.4;
/// The part of it spent speeding up, and again slowing down.
const RAMP: f64 = 0.3;

/// How far along (0 to 1) a glide is at the part `t` of its time.
fn trapezoid(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    // The speed held, for the area under the trapezoid to be 1.
    let top = 1.0 / (1.0 - RAMP);
    if t < RAMP {
        top * t * t / (2.0 * RAMP)
    } else if t <= 1.0 - RAMP {
        top * (t - RAMP / 2.0)
    } else {
        1.0 - top * (1.0 - t) * (1.0 - t) / (2.0 * RAMP)
    }
}

/// A view that can glide to another.
pub trait View: Copy + PartialEq {
    /// The view the part `s` of the way from `self` to `to`.
    fn towards(self, to: Self, s: f32) -> Self;
}

/// A drawing's zoom and pan.
impl View for (f32, egui::Vec2) {
    fn towards(self, to: Self, s: f32) -> Self {
        let (zoom, along) = scale_towards(self.0, to.0, s);
        (zoom, self.1 + (to.1 - self.1) * along)
    }
}

/// The scale the part `s` of the way from `from` to `to` (both positive), and how far along
/// what is placed at that scale then is. A scale changes by equal factors in equal steps, as
/// zooming does; an offset that keeps up with it leaves one point of the picture where it is,
/// so everything moves in a straight line.
pub fn scale_towards(from: f32, to: f32, s: f32) -> (f32, f32) {
    let factor = to / from;
    let scale = from * factor.powf(s);
    // About the same scale: the quotient would be of two roundings.
    let along = if (factor - 1.0).abs() < 1e-3 {
        s
    } else {
        (scale - from) / (to - from)
    };
    (scale, along)
}

/// A view's glide, if one is under way.
#[derive(Debug, Clone, Copy)]
pub struct Glide<V> {
    path: Option<Path<V>>,
}

#[derive(Debug, Clone, Copy)]
struct Path<V> {
    from: V,
    to: V,
    /// When its first frame was shown.
    start: Option<f64>,
}

impl<V> Default for Glide<V> {
    fn default() -> Self {
        Self { path: None }
    }
}

impl<V: View> Glide<V> {
    /// Glide between these from the next [`Glide::step`] on (nothing to do if they are the same).
    pub fn start(&mut self, from: V, to: V) {
        self.path = (from != to).then_some(Path {
            from,
            to,
            start: None,
        });
    }

    /// Stay where it is.
    pub fn stop(&mut self) {
        self.path = None;
    }

    /// The view to show in this frame, asking for the next one until it has arrived; `None`
    /// with no glide under way. A press of the pointer takes hold of the view: it stops there.
    pub fn step(&mut self, ctx: &egui::Context) -> Option<V> {
        let (now, pressed) = ctx.input(|i| (i.time, i.pointer.any_pressed()));
        if pressed {
            self.stop();
        }
        let path = self.path.as_mut()?;
        let t = (now - *path.start.get_or_insert(now)) / DURATION;
        let Path { from, to, .. } = *path;
        if t >= 1.0 {
            self.stop();
            return Some(to);
        }
        ctx.request_repaint();
        Some(from.towards(to, trapezoid(t) as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    /// The speed rises evenly, holds and falls evenly, over the whole way.
    #[test]
    fn the_speed_is_a_trapezoid() {
        assert_eq!((trapezoid(0.0), trapezoid(1.0)), (0.0, 1.0));
        let n = 1000;
        let at = |k: i32| trapezoid(f64::from(k) / f64::from(n));
        let speed: Vec<f64> = (0..n).map(|k| (at(k + 1) - at(k)) * f64::from(n)).collect();
        let top = 1.0 / (1.0 - RAMP);
        for (k, v) in speed.iter().enumerate() {
            let t = (k as f64 + 0.5) / f64::from(n);
            let expected = top * (t / RAMP).min((1.0 - t) / RAMP).min(1.0);
            assert!((v - expected).abs() < 1e-2, "{t}: {v} {expected}");
        }
    }

    /// Zooming, one point of the drawing stays where it is all the way.
    #[test]
    fn a_zoom_is_about_one_point() {
        let (from, to) = ((8.0f32, vec2(300.0, -40.0)), (0.5f32, vec2(-20.0, 10.0)));
        // Where `zoom` · p + pan is the same in both.
        let still = (to.1 - from.1) / (from.0 - to.0);
        let place = from.1 + still * from.0;
        for k in 0..=10 {
            let (zoom, pan) = from.towards(to, k as f32 / 10.0);
            assert!((pan + still * zoom - place).length() < 1e-2, "{k}");
        }
        assert_eq!(from.towards(to, 0.0), from);
        // The same zoom: only the pan.
        let panned = (8.0, vec2(0.0, 0.0));
        assert_eq!(from.towards(panned, 0.5), (8.0, vec2(150.0, -20.0)));
    }

    fn step(glide: &mut Glide<(f32, egui::Vec2)>, time: f64, press: bool) -> Option<f32> {
        let ctx = egui::Context::default();
        let button = egui::Event::PointerButton {
            pos: egui::pos2(5.0, 5.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let raw = egui::RawInput {
            time: Some(time),
            events: press.then_some(button).into_iter().collect(),
            ..Default::default()
        };
        let mut shown = None;
        let mut output = ctx.run_ui(raw, |ui| shown = glide.step(ui.ctx()));
        output.textures_delta.clear();
        shown.map(|(zoom, _)| zoom)
    }

    /// It starts where it was, arrives exactly, and is then over; a press stops it on the way.
    #[test]
    fn a_glide_arrives_unless_the_view_is_taken_hold_of() {
        let (from, to) = ((1.0, vec2(0.0, 0.0)), (4.0, vec2(9.0, 0.0)));
        let mut glide = Glide::default();
        glide.start(from, to);
        assert_eq!(step(&mut glide, 10.0, false), Some(1.0));
        let half = step(&mut glide, 10.0 + DURATION / 2.0, false).unwrap();
        assert!((half - 2.0).abs() < 1e-3, "{half}");
        assert_eq!(step(&mut glide, 10.0 + DURATION, false), Some(4.0));
        assert_eq!(step(&mut glide, 11.0, false), None);

        glide.start(from, to);
        assert_eq!(step(&mut glide, 20.0, false), Some(1.0));
        assert_eq!(step(&mut glide, 20.1, true), None);
        assert_eq!(step(&mut glide, 20.2, false), None);
        glide.start(from, from);
        assert_eq!(step(&mut glide, 30.0, false), None);
    }
}
