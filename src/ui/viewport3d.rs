//! The 3D viewport: moleucle_3dview_rs's renderer and camera, assembled here rather
//! than through its `InteractiveMoleculeViewport`.
//!
//! That widget reports atom clicks only (the bond a pick hits is dropped), binds the wheel to
//! the camera and keeps the camera to itself. Editing needs bond clicks (to choose a bond to
//! turn), a right click (to fix an atom), the wheel (to turn the bond) and the camera (to put
//! labels next to atoms), so the render half of its `show` is reproduced here from the crate's
//! public parts — `MoleculeViewer`, `OrbitalCamera`, `OffscreenRenderer`, `RenderFrameState` —
//! as chem_3d_builder_rs's viewport does, and the input half is this app's own. Picking is
//! its own too ([`pick`]): the library's tests every atom as a ball-and-stick ball, whatever
//! radius the style draws it at.
//!
//! The renderer is the standard `OffscreenRenderer` unless another look is chosen ([`look`]):
//! the presentation, schematic and sketch renderers take the same frames.

use chembuider_rs::input::{View, ViewAction};
use eframe::egui_wgpu;
use egui::{PointerButton, Pos2, Rect, Sense};
use lin_alg::f32::{Vec2, Vec3};
use moleucle_3dview_rs::{
    AdditionalRender, Atom, AtomGroup, AtomGroupRender, AtomGroupState, AtomMode, AtomPairRender,
    AtomPairState, AtomStyle, Bond, Element, GpuPipeline, Molecule, MoleculeRenderer,
    MoleculeViewer, Outline, PeriodicImages, RenderFrameState, RenderStyle, SharedRenderStates,
    SimulationCellRender, SimulationCellState,
    camera::{Camera, OrbitalCamera},
    look::Theme,
    new_shared_states, set_state_by_type, vdw_radius,
};
use serde::{Deserialize, Serialize};

use crate::ole_server::model3d::Look3d;
use crate::three_d::segments::{SegmentColor, SegmentStyle};
use crate::three_d::{Atom3d, Bond3d, Model3d, Segments};
use crate::ui::glide::{self, Glide};

#[cfg(test)]
mod feel_tests;
mod look;
mod pick;
mod shaders;

use look::{ActiveRenderer, theme_for};
pub use look::{
    LookKind, OutlineMode, Outlines, Paint, RingStyle, SchematicColors, SketchMedium, ViewLook,
    deserialize_saved,
};
use shaders::Shaders;

/// Å → nm, the viewer's unit.
const NM_PER_ANGSTROM: f32 = 0.1;

/// How the model is drawn. The app's own enum (the library's is not serialisable) so the choice
/// is remembered between runs.
///
/// Names saved by earlier versions load as the style that draws them now: `Light` (which was
/// ball-and-stick with small atoms) and `BallStick` as [`Style3d::BallAndStick`],
/// `SpaceFilling` as [`Style3d::Spheres`]; any other unknown name as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Style3d {
    /// Each atom a sphere at its van der Waals radius, no bonds.
    #[serde(alias = "SpaceFilling")]
    Spheres,
    /// Bonds as lines only.
    Wireframe,
    /// Small spheres joined by thin sticks. Last, as serde requires of the catch-all.
    #[default]
    #[serde(alias = "Light", alias = "BallStick", other)]
    BallAndStick,
}

impl Style3d {
    pub const ALL: [Style3d; 3] = [Style3d::BallAndStick, Style3d::Spheres, Style3d::Wireframe];

    pub fn label(self) -> &'static str {
        match self {
            Style3d::BallAndStick => t!("three_d.view.style_ball_and_stick"),
            Style3d::Spheres => t!("three_d.view.style_spheres"),
            Style3d::Wireframe => t!("three_d.view.style_wireframe"),
        }
    }

    fn render_style(self) -> RenderStyle {
        match self {
            // Ball-and-stick with the atoms shrunk (`BALL_AND_STICK_ATOM_SCALE`). Balls and
            // sticks are ray-traced impostors: exact spheres and cylinders at any zoom, a few
            // bytes of instance data each, so large assemblies stay light.
            Style3d::BallAndStick => RenderStyle::BallStick,
            // The same sphere impostors at the van der Waals radius, without the sticks.
            Style3d::Spheres => RenderStyle::Circles,
            Style3d::Wireframe => RenderStyle::Wireframe,
        }
    }

    /// The style a segment set to `style` is drawn in, in a view drawn in `self`.
    pub fn of_segment(self, style: SegmentStyle) -> Style3d {
        match style {
            SegmentStyle::FollowView => self,
            SegmentStyle::BallAndStick => Style3d::BallAndStick,
            SegmentStyle::Spheres => Style3d::Spheres,
            SegmentStyle::Wireframe => Style3d::Wireframe,
        }
    }

    /// Atom radius as a fraction of the van der Waals radius. It sizes the drawn spheres and the
    /// spheres a click is tested against (wireframe draws none, so it keeps ball-and-stick's).
    fn atom_scale(self) -> f32 {
        match self {
            Style3d::Spheres => 1.0,
            Style3d::BallAndStick | Style3d::Wireframe => BALL_AND_STICK_ATOM_SCALE,
        }
    }
}

/// How the 3D view and the assembly view draw what they show: the style, the look, each look's
/// 輪郭線 checkbox and the background picked. One set for both views (kept, and remembered, in
/// [`super::view3d::View3d`]): changing it in either changes both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Display3d {
    pub style: Style3d,
    /// Which renderer and preset draws (the standard one unless chosen).
    pub look: ViewLook,
    /// The 輪郭線 checkbox of each look: lines on or off (none in the standard renderer's
    /// wireframe, which draws no atoms).
    pub outlines: Outlines,
    /// The background colour the user picked (straight RGB), shown in any look; `None` shows
    /// the look's own ([`ViewLook::screen_background`]).
    pub background: Option<[u8; 3]>,
}

impl Display3d {
    /// The 輪郭線 checkbox of the look shown.
    pub fn outline(&self) -> bool {
        self.outlines.get(self.look.kind)
    }

    /// Set the 輪郭線 checkbox of the look shown.
    pub fn set_outline(&mut self, on: bool) {
        self.outlines.set(self.look.kind, on);
    }

    /// The background shown (straight RGB): the colour picked, or the look's own.
    pub fn screen_background(&self) -> [u8; 3] {
        self.look.screen_background(self.background)
    }

    /// Whether the look shown can draw lines in the style shown.
    pub fn takes_outline(&self) -> bool {
        self.look.takes_outline(self.style == Style3d::Wireframe)
    }
}

/// The rim drawn around each atom when the outline is on ([`Viewport3d::set_outline`]):
/// 1.5 logical points (egui points on screen) of near-black. It parts touching atoms and edges
/// light atoms (hydrogen, carbon) on a light background as well as on the dark default
/// (0.08, 0.10, 0.14), where it reads as the edge of the lit sphere it bounds.
/// [`Viewport3d::set_outline_scale`] turns the width into pixels of the target drawn into.
const OUTLINE: Outline = Outline {
    width_px: 1.5,
    color: [0.05, 0.05, 0.05],
};

/// Atom radius in ball-and-stick, as a fraction of the van der Waals radius: carbon 0.43 Å,
/// hydrogen 0.30 Å, against the library ball-and-stick's 0.3 (0.51 Å for carbon). A single
/// bond is the library's 0.18 Å stick (`default_ball_stick_bond_radius`; a double or triple
/// bond is two or three sticks of half that), so this keeps the atoms clearly wider than the
/// bonds.
const BALL_AND_STICK_ATOM_SCALE: f32 = 0.25;

/// The radius (nm) of the sphere a highlighted atom is wrapped in. It has to clear the atom:
/// 0.85 Å is about twice a ball-and-stick carbon; in spheres it clears the largest van der
/// Waals radius the library knows (iodine, 1.98 Å).
fn highlight_radius(style: RenderStyle) -> f32 {
    match style {
        RenderStyle::Circles => 0.21,
        _ => 0.085,
    }
}

/// The highlight spheres (selection, fixed atom, the side that moves, clashes), sized for the
/// style drawn: the library's overlay takes one radius, and a ball-and-stick highlight would
/// vanish inside a van der Waals sphere. The style is part of the overlay's revision, so a
/// change of style redraws it.
struct Highlights {
    ball_and_stick: AtomGroupRender,
    spheres: AtomGroupRender,
    /// Always the small spheres: for the schematic, which draws no atoms (and asks overlays
    /// for the spheres style), so a van der Waals-sized highlight would bury its strokes.
    small_only: bool,
}

impl Highlights {
    fn new(small_only: bool) -> Self {
        let sized = |style| {
            let mut groups = AtomGroupRender::new();
            groups.set_radius(highlight_radius(style));
            groups
        };
        Self {
            ball_and_stick: sized(RenderStyle::BallStick),
            spheres: sized(RenderStyle::Circles),
            small_only,
        }
    }
}

impl AdditionalRender for Highlights {
    fn update_scene(&self, scene: &mut moleucle_3dview_rs::Scene, frame: &RenderFrameState<'_>) {
        match frame.render_style {
            RenderStyle::Circles if !self.small_only => self.spheres.update_scene(scene, frame),
            _ => self.ball_and_stick.update_scene(scene, frame),
        }
    }

    fn gpu_pipeline(&self) -> GpuPipeline {
        self.ball_and_stick.gpu_pipeline()
    }

    fn revision(&self, frame: &RenderFrameState<'_>) -> Option<u64> {
        frame.overlay_revision::<AtomGroupState>()
    }
}

/// Generic display data, for anything other than the 3D model: atoms and bonds with a
/// source and revision that say when they changed. The assembly viewer shows its build
/// through this (molecule membership and colouring are the caller's).
#[derive(Debug, Clone, Copy)]
pub struct Scene<'a> {
    /// What is shown, as the caller tells its contents apart. Another source is framed anew.
    pub source: u64,
    /// Changes whenever the atoms or bonds do; the viewer reloads only then.
    pub revision: u64,
    pub atoms: &'a [Atom3d],
    pub bonds: &'a [Bond3d],
    /// The atoms' segments (none: every atom as the view draws it). Like the atoms, read only
    /// when the source or revision changes.
    pub segments: &'a Segments,
}

/// What a ray through the pointer hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Atom(usize),
    /// A bond, by index into the model's bonds.
    Bond(usize),
    Nothing,
}

/// What the user did to the view this frame.
#[derive(Debug, Clone, Copy)]
pub struct Frame3d {
    pub rect: Rect,
    pub primary: Option<Hit>,
    /// A right click (not the end of a right drag, which pans).
    pub secondary: Option<Hit>,
    pub hovered: Option<Hit>,
    /// Wheel travel in notches, when the caller claimed the wheel (the camera did not zoom).
    pub wheel_notches: f32,
    /// This frame's primary drag in points, when the caller claimed the drag (see
    /// [`Viewport3d::claim_drag`]; the camera did not move).
    pub drag: Option<egui::Vec2>,
}

/// Everything a hover pick depends on, so a still pointer over a still scene reuses the last
/// answer instead of ray-testing every atom and bond each frame.
#[derive(Clone, Copy, PartialEq, Eq)]
struct HoverKey {
    pointer: [u32; 2],
    view_proj: [u32; 16],
    revision: u64,
}

/// The structure on screen, to tell an edit (move the atoms) from a new structure (rebuild and
/// reframe).
#[derive(Debug, Clone, PartialEq, Default)]
struct Shown {
    elements: Vec<String>,
    bonds: Vec<(usize, usize, u8)>,
    coords: Vec<[f64; 3]>,
}

/// Where the camera is, as it is saved with an embedded 3D object (see
/// [`crate::ole_server::model3d`]) so the object opens again as it was shown.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CameraState {
    /// The point the camera turns about, in nm (the viewer's unit).
    pub center: [f32; 3],
    /// The camera's orientation, a unit quaternion (w, x, y, z).
    pub rotation: [f32; 4],
    /// The camera's distance from [`CameraState::center`], in nm.
    pub radius: f32,
}

impl CameraState {
    /// Whether every number is finite and the distance positive (a state read from a document
    /// may be anything).
    pub fn is_usable(&self) -> bool {
        self.center
            .iter()
            .chain(&self.rotation)
            .chain([&self.radius])
            .all(|v| v.is_finite())
            && self.radius > 0.0
            && self.rotation.iter().any(|v| *v != 0.0)
    }
}

/// The camera glides to a centre and a distance while it turns, at the same trapezoid's speed
/// about one axis, to a direction.
impl glide::View for CameraState {
    fn towards(self, to: Self, s: f32) -> Self {
        let (radius, along) = glide::scale_towards(self.radius, to.radius, s);
        let center = std::array::from_fn(|k| {
            let (from, to) = (self.center[k], to.center[k]);
            from + (to - from) * along
        });
        Self {
            center,
            radius,
            rotation: turned_towards(self.rotation, to.rotation, s),
        }
    }
}

/// The rotation (a unit quaternion) the part `s` of the way from `from` to `to`, turning about
/// one axis at an even rate, the shorter way round.
fn turned_towards(from: [f32; 4], to: [f32; 4], s: f32) -> [f32; 4] {
    let dot: f32 = from.iter().zip(&to).map(|(a, b)| a * b).sum();
    // A quaternion and its negative are the same rotation.
    let sign = if dot < 0.0 { -1.0 } else { 1.0 };
    let angle = dot.abs().min(1.0).acos();
    let (a, b) = if angle < 1e-3 {
        (1.0 - s, s)
    } else {
        let sin = angle.sin();
        (((1.0 - s) * angle).sin() / sin, (s * angle).sin() / sin)
    };
    let mixed: [f32; 4] = std::array::from_fn(|k| a * from[k] + b * sign * to[k]);
    let length = mixed.iter().map(|v| v * v).sum::<f32>().sqrt();
    mixed.map(|v| v / length)
}

pub struct Viewport3d {
    viewer: MoleculeViewer,
    camera: OrbitalCamera,
    /// The camera on its way to framing the model ([`Viewport3d::fit_view`]).
    glide: Glide<CameraState>,
    /// What draws the view: the standard renderer, or the one of the look chosen.
    renderer: ActiveRenderer,
    /// Whether that renderer has its shaders ([`Viewport3d::compile_shaders`]).
    shaders: Shaders,
    look: ViewLook,
    /// Renderers replaced by another look, whose egui textures go at the next
    /// [`Viewport3d::show`] (or [`Viewport3d::free`]), where the GPU is at hand.
    retired: Vec<ActiveRenderer>,
    /// What each shown atom is coloured by, and the theme the standard renderer colours it
    /// for (from the background).
    paints: Vec<Paint>,
    /// What each shown atom is coloured by when its segment does not say (it has none, or one
    /// that follows the view): by element for a model, as the caller says for a [`Scene`].
    base_paints: Vec<Paint>,
    theme: Theme,
    shared: SharedRenderStates,
    last_hover: Option<(HoverKey, Hit)>,
    /// The atoms bucketed for picking at the radii they are drawn at, rebuilt when the
    /// viewer's revision (geometry or radii) moves on.
    pick_grid: Option<pick::AtomGrid>,
    shown: Option<Shown>,
    /// Frame the model on the next draw, once the view's aspect ratio is known.
    reframe: bool,
    style: Style3d,
    /// The 輪郭線 checkbox of the look shown: lines on ([`OUTLINE`] for the standard renderer)
    /// or off. The standard renderer's wireframe, which draws no atoms, never has any.
    outline: bool,
    /// The pixels drawn a point in the last [`Viewport3d::show`]: the display scale, as the view
    /// renders at physical pixels, or less where the GPU cannot hold that many
    /// ([`target_size`]). A rim given in points is this many pixels wide.
    pixels_per_point: f32,
    clear_color: [f32; 4],
    /// The clear colour is one the user picked, shown in any look; otherwise each look shows
    /// its own background on screen.
    picked_background: bool,
    /// The [`Scene`] shown (source, revision) and the key of its colours.
    scene: Option<(u64, u64)>,
    scene_colors: Option<u64>,
    /// The unit cell last handed to the renderer (see [`Viewport3d::set_cell`]).
    cell: Option<SimulationCellState>,
    /// The caller takes this frame's primary drag (moving a molecule) instead of the camera.
    drag_claimed: bool,
    /// Where to put the camera instead of framing a newly loaded model (see
    /// [`Viewport3d::prefer_camera`]).
    preferred_camera: Option<CameraState>,
    /// The size the view was last shown at, in points.
    shown_points: Option<egui::Vec2>,
    /// How many overlays the renderer was given ([`add_overlays`]).
    overlays: usize,
    /// The segments of the atoms shown, as last given ([`Viewport3d::set_segments`] for a
    /// model, [`Scene::segments`] for a scene): their colours, sizes, visibility, styles and
    /// opacity are in the paints, the radii, the visible atoms and the viewer's atom styles.
    segments: Segments,
}

/// The renderer's mode for an atom drawn in `style`.
fn atom_mode(style: Style3d) -> AtomMode {
    match style {
        Style3d::BallAndStick => AtomMode::BallStick,
        Style3d::Spheres => AtomMode::Spheres,
        Style3d::Wireframe => AtomMode::Wireframe,
    }
}

/// Each atom's style and opacity from `segments` (of a model of `atoms` atoms) in a view drawn
/// in `view`, for the renderers (moleucle_3dview_rs's per-atom styles): an atom in a segment
/// set to its own style or an opacity below 1 takes them, any other the view's style, opaque.
/// `None` when no atom has either (or the segments are of another model), so the view draws
/// every atom in its one style as it did before there were segments.
pub fn segment_atom_styles(
    segments: &Segments,
    atoms: usize,
    view: Style3d,
) -> Option<Vec<AtomStyle>> {
    if segments.is_empty()
        || !segments.fits(atoms)
        || segments
            .list
            .iter()
            .all(|s| s.style == SegmentStyle::FollowView && s.opacity >= 1.0)
    {
        return None;
    }
    Some(
        (0..atoms)
            .map(|i| match segments.of(i) {
                Some(s) => AtomStyle::new(atom_mode(view.of_segment(s.style)), s.opacity),
                None => AtomStyle::opaque(atom_mode(view)),
            })
            .collect(),
    )
}

/// Periodic images: the repeated cell's vectors in Å and the copies per axis.
pub type CellImages = ([[f64; 3]; 3], [u32; 3]);

/// The unit cell's outline: a warm grey that reads on the dark background without competing
/// with the atoms.
const CELL_COLOR: (f32, f32, f32) = (0.86, 0.78, 0.52);

/// The radius (nm) of the unit cell's edges.
const CELL_EDGE_RADIUS: f32 = 0.006;

/// The width and height in pixels to draw a view of `points` at, and the pixels a point that
/// makes: `pixels_per_point`, or fewer for a view with a side over `max_side` pixels, the most
/// the GPU can draw. Such a view is drawn smaller in both directions and shown stretched, so it
/// keeps its proportions. (wgpu ends the process when asked for a larger texture.)
fn target_size(points: egui::Vec2, pixels_per_point: f32, max_side: u32) -> (u32, u32, f32) {
    let longest = points.max_elem() * pixels_per_point;
    let ppp = if longest > max_side as f32 {
        pixels_per_point * (max_side as f32 / longest)
    } else {
        pixels_per_point
    };
    // The cast rounds down; the `min` is for a product that rounding took just over the limit.
    let side = |points: f32| ((points * ppp).max(1.0) as u32).min(max_side);
    (side(points.x), side(points.y), ppp)
}

impl Default for Viewport3d {
    fn default() -> Self {
        Self::new()
    }
}

/// The overlays every renderer draws: the highlights (selection, fixed atom, the side that
/// moves, clashes), the bond axis and a crystal's unit cell. Their state is the viewport's
/// shared state, so a renderer given them afresh (another look) draws what the last one did.
/// Returns how many it added. `look` is the look the renderer draws.
fn add_overlays(renderer: &mut impl MoleculeRenderer, look: ViewLook) -> usize {
    let small = look.kind == LookKind::Schematic;
    renderer.add_additional_render(Box::new(Highlights::new(small)));
    let mut pairs = AtomPairRender::new();
    pairs.set_color((0.95, 0.55, 0.20));
    pairs.set_radius(0.028);
    renderer.add_additional_render(Box::new(pairs));
    // A crystal's unit cell (draws nothing until `set_cell` gives it one). Its edges are solid
    // ray-traced rods; 0.006 nm (0.06 Å) is the radius the mesh drawn as lines had before, so
    // they cover as much of the screen as its lines did: a thin line around the cell at any
    // zoom, well under the 0.18 Å bond sticks.
    let mut cell = SimulationCellRender::new();
    cell.set_color(CELL_COLOR);
    cell.set_edge_radius(CELL_EDGE_RADIUS);
    renderer.add_additional_render(Box::new(cell));
    3
}

/// The view's background until [`Viewport3d::set_background`] gives it one, as the renderer
/// takes it (the dark blue of moleucle_3dview_rs).
const DEFAULT_BACKGROUND: [f32; 4] = [0.08, 0.10, 0.14, 1.0];

impl Viewport3d {
    pub fn new() -> Self {
        let look = ViewLook::default();
        let mut renderer = ActiveRenderer::new(look);
        let overlays = add_overlays(&mut renderer, look);
        renderer.set_render_style(Style3d::default().render_style());
        let mut camera = OrbitalCamera::default();
        camera.set_aspect(1.0);
        Self {
            viewer: MoleculeViewer::new(),
            camera,
            glide: Glide::default(),
            renderer,
            shaders: Shaders::None,
            look,
            retired: Vec::new(),
            paints: Vec::new(),
            base_paints: Vec::new(),
            theme: Theme::Stage,
            overlays,
            shared: new_shared_states(),
            last_hover: None,
            pick_grid: None,
            shown: None,
            reframe: false,
            style: Style3d::default(),
            outline: false,
            pixels_per_point: 1.0,
            clear_color: DEFAULT_BACKGROUND,
            picked_background: false,
            scene: None,
            scene_colors: None,
            cell: None,
            drag_claimed: false,
            preferred_camera: None,
            shown_points: None,
            segments: Segments::default(),
        }
    }

    /// Where the camera is now.
    pub fn camera_state(&self) -> CameraState {
        let c = &self.camera;
        CameraState {
            center: [c.center.x, c.center.y, c.center.z],
            rotation: [c.rotation.w, c.rotation.x, c.rotation.y, c.rotation.z],
            radius: c.radius,
        }
    }

    /// Put the camera at `state` (ignored when it is not usable).
    pub fn set_camera_state(&mut self, state: &CameraState) {
        // Where it is already (panes linked together): a glide goes on.
        if !state.is_usable() || *state == self.camera_state() {
            return;
        }
        self.glide.stop();
        self.place_camera(state);
    }

    fn place_camera(&mut self, state: &CameraState) {
        let [x, y, z] = state.center;
        let [w, qx, qy, qz] = state.rotation;
        self.camera.center = Vec3::new(x, y, z);
        self.camera.rotation = lin_alg::f32::Quaternion::new(w, qx, qy, qz).to_normalized();
        self.camera.radius = state.radius;
    }

    /// When a model is next loaded, put the camera at `state` instead of framing the model (an
    /// embedded object opens as it was shown). `None` frames it as usual.
    pub fn prefer_camera(&mut self, state: Option<CameraState>) {
        self.preferred_camera = state.filter(CameraState::is_usable);
    }

    /// Frame the model again on the next [`Viewport3d::show`], once the view's aspect ratio is
    /// known: where [`Viewport3d::prefer_camera`] asked, or framing the whole model.
    pub fn frame_on_next_show(&mut self) {
        self.reframe = true;
    }

    /// The size the view was last shown at, in points; `None` before it has been shown.
    pub fn shown_points(&self) -> Option<egui::Vec2> {
        self.shown_points
    }

    /// Whether the next [`Viewport3d::show`] hands a primary drag to the caller
    /// ([`Frame3d::drag`]) instead of orbiting or panning the camera.
    pub fn claim_drag(&mut self, claim: bool) {
        self.drag_claimed = claim;
    }

    /// The point the camera turns about, in ångström.
    pub fn view_center(&self) -> [f64; 3] {
        let c = self.camera.center;
        [c.x, c.y, c.z].map(|v| f64::from(v / NM_PER_ANGSTROM))
    }

    /// The camera's directions in the scene and the ångström a screen point spans at the depth
    /// of `at` (Å), for moving things with the pointer in `rect`.
    pub fn screen_basis(&self, rect: Rect, at: [f64; 3]) -> crate::assembly::place::ScreenBasis {
        let rotation = self.camera.camera_rotation();
        let axis = |v: Vec3| {
            let w = rotation.rotate_vec(v);
            [f64::from(w.x), f64::from(w.y), f64::from(w.z)]
        };
        // Camera space: +x right, +y up, +z into the screen (see `project`).
        let forward = axis(Vec3::new(0.0, 0.0, 1.0));
        let depth_nm = (to_nm(at) - self.camera.position())
            .dot(rotation.rotate_vec(Vec3::new(0.0, 0.0, 1.0)))
            .max(1e-3);
        let tan_half = (self.camera.fov_y() * 0.5).tan();
        let angstrom_per_point = f64::from(2.0 * depth_nm * tan_half / NM_PER_ANGSTROM)
            / f64::from(rect.height().max(1.0));
        crate::assembly::place::ScreenBasis {
            right: axis(Vec3::new(1.0, 0.0, 0.0)),
            up: axis(Vec3::new(0.0, 1.0, 0.0)),
            toward_viewer: forward.map(|v| -v),
            angstrom_per_point,
        }
    }

    /// The screen's directions in the scene as the camera now looks at it: what 配座を保ったまま
    /// 2Dへ draws the model as seen through.
    pub fn view_axes(&self) -> crate::three_d::to_2d::ViewAxes {
        let rotation = self.camera.camera_rotation();
        let axis = |v: Vec3| {
            let w = rotation.rotate_vec(v);
            [f64::from(w.x), f64::from(w.y), f64::from(w.z)]
        };
        // Camera space: +x right, +y up (see `project`).
        crate::three_d::to_2d::ViewAxes {
            right: axis(Vec3::new(1.0, 0.0, 0.0)),
            up: axis(Vec3::new(0.0, 1.0, 0.0)),
        }
    }

    /// Draw as `display` says, on `ground` (its background as egui paints it).
    pub fn set_display(&mut self, display: &Display3d, ground: egui::Color32) {
        self.set_style(display.style);
        self.set_look(display.look);
        self.set_outline(display.outline());
        self.set_background(ground, display.background.is_some());
    }

    pub fn set_style(&mut self, style: Style3d) {
        if style != self.style {
            self.style = style;
            self.renderer.set_render_style(style.render_style());
            self.set_outline_scale(self.pixels_per_point);
            self.size_atoms();
            self.style_atoms();
        }
    }

    /// Draw the view in `look`: its renderer is set up (a new one, given the overlays, when
    /// the look needs another renderer) and the atoms recoloured from its palette.
    pub fn set_look(&mut self, look: ViewLook) {
        if look == self.look {
            return;
        }
        self.look = look;
        if !self.renderer.draws(look) {
            self.replace_renderer(ActiveRenderer::new(look));
            if let Shaders::Ready = self.shaders {
                self.shaders = Shaders::None;
            }
        }
        // The new renderer at the screen's scale, with its colours.
        self.set_outline_scale(self.pixels_per_point);
        self.recolor();
    }

    /// Draw with `renderer`, a new one for the look, given the overlays and the style.
    fn replace_renderer(&mut self, mut renderer: ActiveRenderer) {
        self.overlays = add_overlays(&mut renderer, self.look);
        renderer.set_render_style(self.style.render_style());
        let old = std::mem::replace(&mut self.renderer, renderer);
        self.retired.push(old);
    }

    /// Compile the shaders the look is drawn with on a thread of their own, unless they are:
    /// whether they are, so that [`Viewport3d::show`] draws at once. When they are done `ctx` is
    /// asked for a frame. Without this the first frame drawn compiles them.
    pub fn compile_shaders(
        &mut self,
        render_state: &egui_wgpu::RenderState,
        ctx: &egui::Context,
    ) -> bool {
        self.take_compiled(false);
        if let Shaders::None = self.shaders {
            self.shaders = Shaders::compile(self.look, render_state, ctx);
        }
        matches!(self.shaders, Shaders::Ready)
    }

    /// Take over the renderer whose shaders were being compiled, if it has arrived or, with
    /// `wait`, once it has.
    fn take_compiled(&mut self, wait: bool) {
        let Some(renderer) = self.shaders.arrived(wait) else {
            return;
        };
        if renderer.draws(self.look) {
            self.replace_renderer(renderer);
            self.set_outline_scale(self.pixels_per_point);
            self.recolor();
        } else {
            // Another look was chosen meanwhile.
            self.retired.push(renderer);
            self.shaders = Shaders::None;
        }
    }

    /// Where [`Viewport3d::show`] would draw, while the shaders are being compiled: say so in
    /// `ui` instead (in its text colour). Whether it did.
    pub fn show_compiling(
        &mut self,
        ui: &mut egui::Ui,
        render_state: &egui_wgpu::RenderState,
    ) -> bool {
        if self.compile_shaders(render_state, ui.ctx()) {
            return false;
        }
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() / 2.0 - 24.0).max(0.0));
                ui.spinner();
                ui.label(t!("three_d.view.compiling_shaders"));
            });
        });
        true
    }

    /// The look the view is drawn in.
    pub fn look(&self) -> ViewLook {
        self.look
    }

    /// Whether the atoms are coloured by unit (molecule or monomer) or some in colours of
    /// their own (a segment's) rather than all by element.
    fn by_unit(&self) -> bool {
        self.paints.iter().any(|p| p.is_own_color())
    }

    /// Colour the shown atoms as their paints say, from the palette of the look (the
    /// standard renderer's for the background's theme).
    fn recolor(&mut self) {
        let Some(molecule) = self.viewer.molecule() else {
            return;
        };
        let elements: Vec<&str> = molecule.atoms.iter().map(|a| a.element.as_str()).collect();
        let colors = self
            .renderer
            .atom_colors(self.theme, &elements, &self.paints);
        // The schematic takes unit hues from the colours only when told to.
        let units = self.by_unit();
        self.renderer.configure(
            self.look,
            units,
            self.pixels_per_point,
            !self.picked_background,
        );
        if self.viewer.atom_colors != colors {
            self.viewer.set_atom_colors(colors);
        }
    }

    /// Draw lines (`outline` on) or none, in any look: a thin dark rim ([`OUTLINE`]) around
    /// every atom of the standard renderer, the schematic's capsules rimmed in its ink, a
    /// presentation look's ink line, the sketch's pen ([`ActiveRenderer::scaled_outline`]).
    /// The standard renderer's wireframe draws no atoms and so has none; the setting is kept
    /// for the next style that does.
    pub fn set_outline(&mut self, outline: bool) {
        if outline != self.outline {
            self.outline = outline;
            self.set_outline_scale(self.pixels_per_point);
        }
    }

    /// Whether the current style, look and setting draw lines.
    fn outline(&self) -> bool {
        self.outline && self.look.takes_outline(self.style == Style3d::Wireframe)
    }

    /// Hand the renderer its lines at `pixels_per_point` pixels of the render target a logical
    /// point, so they keep their width in points whatever the display scale or the export's
    /// magnification: the rim (the schematic's in its ink), or the look's lines (the sketch's
    /// marks follow the same scale). The schematic's halo is in pixels too.
    fn set_outline_scale(&mut self, pixels_per_point: f32) {
        let units = self.by_unit();
        self.renderer
            .configure(self.look, units, pixels_per_point, !self.picked_background);
        let outline = self
            .renderer
            .scaled_outline(self.outline(), OUTLINE, pixels_per_point);
        self.renderer.set_outline(outline);
    }

    /// Give the shown atoms the radii of the current style; an atom of a segment the radius of
    /// its segment's style, times its segment's size.
    fn size_atoms(&mut self) {
        let scale = self.style.atom_scale();
        let segments = self.model_segments();
        let radii = self.viewer.molecule().map(|molecule| {
            molecule
                .atoms
                .iter()
                .enumerate()
                .map(|(i, a)| match segments.and_then(|s| s.of(i)) {
                    Some(s) => {
                        vdw_radius(&a.element)
                            * self.style.of_segment(s.style).atom_scale()
                            * s.scale
                    }
                    None => vdw_radius(&a.element) * scale,
                })
                .collect()
        });
        if radii.is_some() {
            self.viewer.set_atom_radii(radii);
            self.last_hover = None;
        }
    }

    /// The colour behind the model, as egui paints it (the renderer wants linear values), and
    /// whether the user `picked` it: a picked colour is shown in any look, otherwise each look
    /// shows its own background (the colour given is then that one). The standard renderer's
    /// atom colours follow it: the light background's palette on a light one, the dark one's
    /// on a dark one. The other looks keep their own palettes.
    pub fn set_background(&mut self, color: egui::Color32, picked: bool) {
        if picked != self.picked_background {
            self.picked_background = picked;
            self.set_outline_scale(self.pixels_per_point);
        }
        let theme = theme_for(color);
        if theme != self.theme {
            self.theme = theme;
            self.recolor();
        }
        // The colour target is not sRGB, so the gamma-encoded values go in as they are.
        let [r, g, b, _] = color.to_array();
        self.clear_color = [
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
            1.0,
        ];
    }

    /// How many atoms are shown (a model's or a [`Scene`]'s), when there are any.
    fn atom_count(&self) -> Option<usize> {
        self.viewer.molecule().map(|m| m.atoms.len())
    }

    /// The segments of the atoms shown, when they are of them.
    fn model_segments(&self) -> Option<&Segments> {
        let atoms = self.atom_count()?;
        (!self.segments.is_empty() && self.segments.fits(atoms)).then_some(&self.segments)
    }

    /// Show the model's `segments` (see [`crate::three_d::segments`]): each atom of a segment
    /// coloured, sized and shown or hidden as it says, the others as the view draws them. Call
    /// it after [`Viewport3d::sync`] each frame; it does nothing while they are the same.
    /// Segments of another model, and none, leave every atom as the view draws it.
    pub fn set_segments(&mut self, segments: &Segments) {
        if *segments != self.segments {
            self.segments = segments.clone();
            self.apply_segments();
        }
    }

    /// Each atom's style and opacity from its segment, as [`segment_atom_styles`] gives them;
    /// `None` while every atom is drawn as the view draws it.
    pub fn atom_styles(&self) -> Option<&[AtomStyle]> {
        self.viewer.atom_styles()
    }

    /// What the viewer was given for each atom: its colour, its radius, whether it is shown
    /// (`None`: every one) and its style (`None`: the view's, opaque).
    #[cfg(test)]
    #[allow(clippy::type_complexity)]
    pub(crate) fn drawn_atoms(
        &self,
    ) -> (
        Option<Vec<[f32; 4]>>,
        Option<Vec<f32>>,
        Option<Vec<bool>>,
        Option<Vec<AtomStyle>>,
    ) {
        (
            self.viewer.atom_colors.clone(),
            self.viewer.atom_radii.clone(),
            self.viewer.visible_atoms().map(<[bool]>::to_vec),
            self.atom_styles().map(<[AtomStyle]>::to_vec),
        )
    }

    /// Give the viewer the atoms' styles from their segments.
    fn style_atoms(&mut self) {
        let styles = self
            .atom_count()
            .and_then(|atoms| segment_atom_styles(self.model_segments()?, atoms, self.style));
        if self.viewer.atom_styles() != styles.as_deref() {
            self.viewer.set_atom_styles(styles);
            self.last_hover = None;
        }
    }

    /// Bring the paints, radii, visible atoms and atom styles of the atoms shown to
    /// [`Self::segments`]: an atom of a segment with a colour rule of its own is painted by
    /// it, any other as [`Self::base_paints`] say (the view's colouring).
    fn apply_segments(&mut self) {
        let Some(atoms) = self.atom_count() else {
            return;
        };
        let segments = self.model_segments();
        let base = |i: usize| self.base_paints.get(i).copied().unwrap_or(Paint::Element);
        let paints: Vec<Paint> = (0..atoms)
            .map(|i| match segments.and_then(|s| s.of(i)) {
                Some(s) => match s.color {
                    SegmentColor::FollowView => base(i),
                    SegmentColor::Element => Paint::Element,
                    SegmentColor::Uniform => Paint::Color(s.rgb),
                    SegmentColor::Carbon => Paint::Carbon(s.rgb),
                },
                None => base(i),
            })
            .collect();
        // A hidden segment, or one quite clear, is not drawn and cannot be clicked.
        let shown = |s: &crate::three_d::Segment| s.visible && s.opacity > 0.0;
        let visible = segments
            .filter(|s| s.list.iter().any(|s| !shown(s)))
            .map(|s| (0..atoms).map(|i| s.of(i).is_none_or(shown)).collect());
        if paints != self.paints {
            self.paints = paints;
            self.recolor();
        }
        if self.viewer.visible_atoms() != visible.as_deref() {
            self.viewer.set_visible_atoms(visible);
            self.last_hover = None;
        }
        self.size_atoms();
        self.style_atoms();
    }

    /// Show `model`: a new structure is loaded and framed; the same structure with atoms moved
    /// (an edit, an optimisation) keeps the camera where the user put it.
    pub fn sync(&mut self, model: Option<&Model3d>) {
        self.scene = None;
        let Some(model) = model else {
            if self.shown.take().is_some() {
                self.viewer.take_molecule();
                self.last_hover = None;
            }
            return;
        };
        let coords: Vec<[f64; 3]> = model.atoms.iter().map(|a| a.pos).collect();
        if let Some(shown) = &mut self.shown
            && shown.elements.len() == model.atoms.len()
            && shown
                .elements
                .iter()
                .zip(&model.atoms)
                .all(|(e, a)| *e == a.element)
            && shown.bonds.len() == model.bonds.len()
            && shown
                .bonds
                .iter()
                .zip(&model.bonds)
                .all(|(s, b)| *s == (b.begin, b.end, b.order))
        {
            if shown.coords != coords {
                let angstrom: Vec<[f32; 3]> = coords
                    .iter()
                    .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
                    .collect();
                if self.viewer.update_positions_angstrom(&angstrom).is_ok() {
                    shown.coords = coords;
                    self.last_hover = None;
                }
            }
            return;
        }

        let atoms = model
            .atoms
            .iter()
            .map(|a| Atom::new(to_nm(a.pos), Element::new(&a.element)))
            .collect();
        let bonds = model
            .bonds
            .iter()
            .map(|b| Bond::new(b.begin, b.end, b.order.min(3)))
            .collect();
        self.viewer
            .set_molecule(Molecule::from_atoms_bonds(atoms, bonds));
        self.shown = Some(Shown {
            elements: model.atoms.iter().map(|a| a.element.clone()).collect(),
            bonds: model
                .bonds
                .iter()
                .map(|b| (b.begin, b.end, b.order))
                .collect(),
            coords,
        });
        self.base_paints = vec![Paint::Element; model.atoms.len()];
        self.paints = self.base_paints.clone();
        self.recolor();
        if self.viewer.visible_atoms().is_some() {
            self.viewer.set_visible_atoms(None);
        }
        // The segments given for the last model, when they are of this one too.
        self.apply_segments();
        self.last_hover = None;
        self.reframe = true;
    }

    /// Show `scene`, reloading only when its source or revision changed: comparing every atom
    /// each frame would cost more than drawing a large assembly. `paints` (what each atom is
    /// coloured by) is called for new atoms or a new `colors_key` (the colouring changed); the
    /// colours come from the look's palette. The scene's segments are drawn as a model's are
    /// ([`Viewport3d::set_segments`]), a segment that follows the view in `paints`' colours.
    pub fn sync_scene(
        &mut self,
        scene: Option<Scene<'_>>,
        colors_key: u64,
        paints: impl FnOnce() -> Vec<Paint>,
    ) {
        self.shown = None;
        let Some(scene) = scene else {
            if self.scene.take().is_some() {
                self.viewer.take_molecule();
                self.last_hover = None;
            }
            return;
        };
        let key = (scene.source, scene.revision);
        if self.scene == Some(key) {
            if self.scene_colors != Some(colors_key) {
                self.base_paints = paints();
                self.apply_segments();
                self.scene_colors = Some(colors_key);
            }
            return;
        }
        let new_source = self.scene.is_none_or(|(source, _)| source != scene.source);
        // A different number of atoms (a step added, a count changed) is framed anew, so the
        // whole assembly stays in view; moved atoms (a radius changed) keep the camera.
        let resized = self
            .viewer
            .molecule()
            .is_none_or(|m| m.atoms.len() != scene.atoms.len());
        let atoms = scene
            .atoms
            .iter()
            .map(|a| Atom::new(to_nm(a.pos), Element::new(&a.element)))
            .collect();
        let bonds = scene
            .bonds
            .iter()
            .map(|b| Bond::new(b.begin, b.end, b.order.min(3)))
            .collect();
        self.viewer
            .set_molecule(Molecule::from_atoms_bonds(atoms, bonds));
        self.base_paints = paints();
        self.paints = self.base_paints.clone();
        self.recolor();
        if self.viewer.visible_atoms().is_some() {
            self.viewer.set_visible_atoms(None);
        }
        if self.segments != *scene.segments {
            self.segments = scene.segments.clone();
        }
        self.apply_segments();
        self.scene = Some(key);
        self.scene_colors = Some(colors_key);
        self.last_hover = None;
        if new_source || resized {
            self.reframe = true;
        }
    }

    /// Place the camera for a model just loaded: where [`Viewport3d::prefer_camera`] asked, or
    /// framing the whole model.
    fn frame_new_model(&mut self) {
        self.glide.stop();
        match self.preferred_camera {
            Some(state) => self.set_camera_state(&state),
            None => self.reset_view(),
        }
    }

    /// Bring the whole model into view, seen from the direction the camera has at first: it
    /// glides and turns there over the next frames.
    pub fn fit_view(&mut self) {
        let from = self.camera_state();
        self.reset_view();
        self.camera.rotation = OrbitalCamera::default().rotation;
        let to = self.camera_state();
        self.place_camera(&from);
        self.glide.start(from, to);
    }

    /// Frame the whole model at once.
    fn reset_view(&mut self) {
        let Some(molecule) = self.viewer.molecule() else {
            return;
        };
        if molecule.atoms.is_empty() {
            return;
        }
        self.camera.center = molecule.center();
        // Far enough for the whole model (its radius includes the atoms' van der Waals spheres)
        // to fit the narrower side of the view, with a little margin.
        let tan_half = (self.camera.fov_y() * 0.5).tan() * self.camera.aspect.min(1.0);
        self.camera.radius = molecule.radius().max(0.2) / tan_half.max(0.05) * 1.1;
    }

    /// A crystal's display, given as cell vectors in Å (rows **a**, **b**, **c**): `outline`
    /// draws that cell's edges from the origin, and `images` repeats the whole scene along
    /// its cell's vectors, the given number of times per axis, the scene itself included (the
    /// copies sit on both sides, as moleucle_3dview_rs's `PeriodicImages` centres them).
    /// Clicking a copy reports the atom it copies. Kept apart from [`Scene`] because these
    /// are display options that change without the atoms changing.
    pub fn set_cell(&mut self, outline: Option<[[f64; 3]; 3]>, images: Option<CellImages>) {
        let state = outline.map_or_else(SimulationCellState::default, |v| {
            SimulationCellState::triclinic(v.map(to_nm))
        });
        // Stored only on a change: storing bumps the overlay's revision, which rebuilds it.
        if self.cell != Some(state) {
            set_state_by_type(&self.shared, state);
            self.cell = Some(state);
        }
        let images = images
            .map(|(v, n)| PeriodicImages::new(SimulationCellState::triclinic(v.map(to_nm)), n))
            .filter(|i| !i.is_trivial());
        if self.viewer.periodic_images() != images.as_ref() {
            self.viewer.set_periodic_images(images);
            self.last_hover = None;
        }
    }

    /// Highlight groups of atoms (each atom in at most one group) and draw `pairs` as rods.
    pub fn set_highlights(&mut self, groups: Vec<AtomGroup>, pairs: Vec<(usize, usize)>) {
        set_state_by_type(
            &self.shared,
            AtomGroupState {
                visible: !groups.is_empty(),
                groups,
                opacity: 0.45,
            },
        );
        set_state_by_type(&self.shared, AtomPairState::new(pairs));
    }

    /// Draw the view into the space left in `ui` and read the pointer. With `claim_wheel` the
    /// wheel is reported instead of zooming.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        render_state: &egui_wgpu::RenderState,
        claim_wheel: bool,
    ) -> Result<Frame3d, String> {
        self.free_retired(render_state);
        let available = ui.available_size_before_wrap();
        // Rendered at physical resolution so the model is sharp on a scaled display.
        let (width, height, ppp) = target_size(
            available,
            ui.ctx().pixels_per_point(),
            render_state.device.limits().max_texture_dimension_2d,
        );
        if ppp != self.pixels_per_point {
            self.pixels_per_point = ppp;
            self.set_outline_scale(ppp);
        }
        self.camera.set_aspect(width as f32 / height as f32);
        self.shown_points = Some(available);
        if std::mem::take(&mut self.reframe) {
            self.frame_new_model();
        }
        if let Some(state) = self.glide.step(ui.ctx()) {
            self.place_camera(&state);
        }
        self.render(render_state, width, height, false)?;
        // A look that drew a quicker frame while the camera moved draws the full one next,
        // though nothing else asks for a repaint.
        if self.renderer.wants_refinement() {
            ui.ctx().request_repaint();
        }

        let texture = self
            .renderer
            .texture_id()
            .ok_or_else(|| t!("three_d.error.texture").to_owned())?;
        let response = ui.add(
            egui::Image::from_texture(egui::load::SizedTexture::new(texture, available))
                .sense(Sense::click_and_drag()),
        );
        let glided = self.camera_state();
        let frame = self.interact(ui.ctx(), &response, claim_wheel);
        if self.camera_state() != glided {
            // The user moves it: it is theirs from there.
            self.glide.stop();
        }
        Ok(frame)
    }

    /// Draw the scene as the camera sees it at `width` × `height`: into the on-screen target,
    /// or with `export` for a picture — on a transparent background, at full quality, and read
    /// back.
    fn render(
        &mut self,
        render_state: &egui_wgpu::RenderState,
        width: u32,
        height: u32,
        export: bool,
    ) -> Result<Drawn, String> {
        // A picture asked for while they are compiled: that is under way already.
        self.take_compiled(true);
        self.shaders = Shaders::Ready;
        let view_proj = self.camera.view_projection().data;
        let rotation = self.camera.camera_rotation();
        // The presentation renderer sizes the atoms from their van der Waals radii itself.
        let radii = if self.renderer.sizes_atoms_itself() {
            None
        } else {
            self.viewer.atom_radii.as_deref()
        };
        let frame = RenderFrameState::new(
            self.viewer.molecule(),
            view_proj,
            Some(self.camera.position()),
            self.camera.fov_y(),
            rotation.rotate_vec(Vec3::new(1.0, 0.0, 0.0)),
            rotation.rotate_vec(Vec3::new(0.0, 1.0, 0.0)),
            rotation.rotate_vec(Vec3::new(0.0, 0.0, 1.0)),
            self.viewer.color_fn,
            Some(&self.shared),
            // The app's style, as the overlays size the highlights by it (the presentation
            // renderer reports its own presets' names for it).
            self.style.render_style(),
            self.renderer.mesh_resolution(),
            // A look's quicker frame while the camera moves; never in a picture.
            !export && self.renderer.is_low_mode(),
            self.viewer.molecule_opacity,
        )
        .with_geometry_revision(self.viewer.revision())
        .with_periodic_images(self.viewer.periodic_images())
        .with_visible_atoms(self.viewer.visible_atoms())
        .with_atom_styles(self.viewer.atom_styles())
        .with_atom_attrs(radii, self.viewer.atom_colors.as_deref())
        .with_clear_color(if export { [0.0; 4] } else { self.clear_color });
        if !export {
            self.renderer
                .ensure_resources(render_state, width, height)?;
            self.renderer
                .render_frame_with_state(render_state, &frame)?;
            return Ok(Drawn::Shown);
        }
        self.renderer.set_exporting(true);
        let drawn = match self
            .renderer
            .export_straight(render_state, &frame, width, height)
        {
            Some(straight) => straight.map(Drawn::Straight),
            None => self
                .renderer
                .ensure_resources(render_state, width, height)
                .and_then(|()| self.renderer.render_frame_with_state(render_state, &frame))
                .and_then(|()| self.renderer.read_rgba(render_state))
                .map(Drawn::Premultiplied),
        };
        self.renderer.set_exporting(false);
        drawn
    }

    /// Samples a side the app draws a picture's pixel with: [`IMAGE_SUPERSAMPLE`] (or fewer,
    /// down to what `fits`), or one for a renderer that supersamples on its own.
    fn supersample(&self, fits: impl Fn(u32) -> bool) -> u32 {
        if self.renderer.supersamples_itself() {
            return 1;
        }
        (1..=IMAGE_SUPERSAMPLE)
            .rev()
            .find(|&s| fits(s))
            .unwrap_or(1)
    }

    /// The view as last shown, as a PNG with a transparent background, whatever the look:
    /// [`IMAGE_SCALE`] times the on-screen size, supersampled. The highlights (picked, fixed,
    /// clashing atoms) are left out; the next [`Viewport3d::show`] puts them and the on-screen
    /// size back. `Err` before the view has been shown.
    pub fn render_png(&mut self, render_state: &egui_wgpu::RenderState) -> Result<Vec<u8>, String> {
        let (shown_w, shown_h) = self.renderer.size();
        if shown_w == 0 || shown_h == 0 || self.viewer.molecule().is_none() {
            return Err(t!("three_d.error.not_shown").to_owned());
        }
        let max_dim = render_state.device.limits().max_texture_dimension_2d;
        let fit = |factor: u32| shown_w * factor <= max_dim && shown_h * factor <= max_dim;
        let scale = (1..=IMAGE_SCALE).rev().find(|&s| fit(s)).unwrap_or(1);
        let supersample = self.supersample(|s| fit(scale * s));
        let (render_w, render_h) = (shown_w * scale * supersample, shown_h * scale * supersample);

        self.set_highlights(Vec::new(), Vec::new());
        // The view is shown at physical pixels; the export draws `scale * supersample` pixels
        // for each, so the rim widens by as much to match the screen once the supersampling is
        // filtered down (2 × 2 at a display scale of 1.5: 1.5 pt → 9 px drawn, 4.5 px in the
        // picture, which is twice the size of the 2.25 px rim on screen). A look's own lines,
        // marks and halo follow the same scale.
        self.set_outline_scale(self.pixels_per_point * (scale * supersample) as f32);
        let rendered = self.render(render_state, render_w, render_h, true);
        // Back to the on-screen size and rim whatever happened; the next frame redraws it.
        self.set_outline_scale(self.pixels_per_point);
        let _ = self
            .renderer
            .ensure_resources(render_state, shown_w, shown_h);
        let (width, height) = (shown_w * scale, shown_h * scale);
        match rendered? {
            // Exact straight alpha already (and not supersampled here).
            Drawn::Straight(rgba) if supersample == 1 => encode_straight_png(rgba, width, height),
            drawn => {
                let rgba = drawn.premultiplied();
                encode_png(
                    downsample_premultiplied(&rgba, render_w, render_h, supersample),
                    width,
                    height,
                )
            }
        }
    }

    /// Draw `model` as `look` shows it — its style, outline, look and colours, from its camera
    /// (framed as a newly loaded model is when `None`) — into a picture of the size of the view
    /// it was taken from ([`Look3d::view_points`]) at [`Look3d::picture_px_per_point`] pixels a
    /// point, with a transparent background, supersampled. The rim keeps its width in points,
    /// as on screen. A viewer of its own draws it, so the view on screen is left as it is and
    /// nothing needs to have been shown. The resolution is lowered when the GPU cannot hold the
    /// picture.
    pub fn render_picture(
        render_state: &egui_wgpu::RenderState,
        model: &Model3d,
        look: &Look3d,
    ) -> Result<Picture, String> {
        let points = egui::vec2(look.view_points[0], look.view_points[1]);
        let px_per_point = look.picture_px_per_point();
        if model.atoms.is_empty() || !(points.x >= 1.0 && points.y >= 1.0) {
            return Err(t!("three_d.error.not_shown").to_owned());
        }
        let max_dim = render_state.device.limits().max_texture_dimension_2d;
        let size = |ppp: f32| {
            (
                (points.x * ppp).round().max(1.0) as u32,
                (points.y * ppp).round().max(1.0) as u32,
            )
        };
        let mut ppp = px_per_point.max(0.1);
        let (mut width, mut height) = size(ppp);
        while (width > max_dim || height > max_dim) && ppp > 0.1 {
            ppp *= 0.5;
            (width, height) = size(ppp);
        }

        let mut view = Viewport3d::new();
        view.set_style(look.style);
        view.set_outline(look.outline);
        view.set_look(look.look);
        view.theme = if look.light_background {
            Theme::Paper
        } else {
            Theme::Stage
        };
        let supersample = view.supersample(|s| width * s <= max_dim && height * s <= max_dim);
        // `ppp` pixels a point, each drawn as `supersample` × `supersample`.
        view.pixels_per_point = ppp;
        view.set_outline_scale(ppp * supersample as f32);
        view.sync(Some(model));
        view.set_segments(&look.segments);
        view.camera.set_aspect(width as f32 / height as f32);
        view.prefer_camera(look.camera);
        view.frame_new_model();
        view.reframe = false;
        let (render_w, render_h) = (width * supersample, height * supersample);
        let rendered = view.render(render_state, render_w, render_h, true);
        view.free(render_state);
        Ok(Picture {
            rgba: downsample_premultiplied(
                &rendered?.premultiplied(),
                render_w,
                render_h,
                supersample,
            ),
            width,
            height,
            px_per_point: ppp,
        })
    }

    /// Move what is seen by `by` points on the screen (about: the camera's own scale).
    fn pan_by(&mut self, by: egui::Vec2) {
        self.camera.pan(Vec2::new(by.x * 0.01, by.y * 0.01));
    }

    /// Turn what is seen as a drag of `by` points does.
    fn orbit_by(&mut self, by: egui::Vec2) {
        self.camera.orbit(by.x * 0.006, by.y * 0.006);
    }

    /// Bring the camera nearer by `factor` (above 1; below 1 farther): a factor, so that it zooms
    /// as much on a small molecule as a large one.
    fn zoom_by(&mut self, factor: f32) {
        if factor != 1.0 {
            self.camera.radius = (self.camera.radius / factor).max(0.05);
        }
    }

    fn interact(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        claim_wheel: bool,
    ) -> Frame3d {
        let map = crate::input::map();
        let rect = response.rect;
        let mut out = Frame3d {
            rect,
            primary: None,
            secondary: None,
            hovered: None,
            wheel_notches: 0.0,
            drag: None,
        };

        if response.hovered()
            && !response.dragged()
            && let Some(pointer) = response.hover_pos()
        {
            let key = self.hover_key(pointer);
            let hit = match self.last_hover {
                Some((cached, hit)) if cached == key => hit,
                _ => {
                    let hit = self.pick(pointer, rect);
                    self.last_hover = Some((key, hit));
                    hit
                }
            };
            out.hovered = Some(hit);
        }

        if response.hovered() {
            let actions = if claim_wheel {
                let (notches, actions) = map.turn(ctx);
                out.wheel_notches = notches;
                actions
            } else {
                map.scroll(ctx, View::Space)
            };
            for action in actions {
                match action {
                    ViewAction::Pan(by) => self.pan_by(by),
                    ViewAction::Zoom(factor) => self.zoom_by(factor),
                    ViewAction::Orbit(by) => self.orbit_by(by),
                }
            }
        }

        let delta = response.drag_delta();
        if response.dragged_by(PointerButton::Primary) && self.drag_claimed {
            out.drag = Some(delta);
        } else if response.dragged_by(PointerButton::Primary)
            && !map.held(ctx.input(|i| i.modifiers)).moves_or_turns()
        {
            // Shift or Alt moves or turns what is selected, as in every view: with nothing that
            // the caller took the drag for, it does nothing.
            self.orbit_by(delta);
        }
        if let Some(by) = map.drag_pan(response, View::Space) {
            self.pan_by(by);
        }

        if response.double_clicked_by(PointerButton::Primary)
            && let Some(pointer) = response.interact_pointer_pos()
            && self.pick(pointer, rect) == Hit::Nothing
        {
            self.fit_view();
            ctx.request_repaint();
        } else if response.clicked_by(PointerButton::Primary)
            && let Some(pointer) = response.interact_pointer_pos()
        {
            out.primary = Some(self.pick(pointer, rect));
        }
        if response.clicked_by(PointerButton::Secondary)
            && let Some(pointer) = response.interact_pointer_pos()
        {
            out.secondary = Some(self.pick(pointer, rect));
        }
        out
    }

    /// What is under `pointer`, tested against the atoms at the radii they are drawn at (see
    /// [`pick`]).
    fn pick(&mut self, pointer: Pos2, rect: Rect) -> Hit {
        let local = pointer - rect.min;
        let (origin, dir) = self.camera.ray_from_screen(
            local.x,
            local.y,
            rect.width().max(1.0),
            rect.height().max(1.0),
        );
        let revision = self.viewer.revision();
        let grid = match self.pick_grid.take() {
            Some(grid) if grid.revision == revision => grid,
            _ => pick::AtomGrid::build(&self.viewer),
        };
        let hit = match pick::pick(&self.viewer, &grid, origin, dir) {
            Some(pick::Picked::Atom(i)) => Hit::Atom(i),
            Some(pick::Picked::Bond(i)) => Hit::Bond(i),
            None => Hit::Nothing,
        };
        self.pick_grid = Some(grid);
        hit
    }

    fn hover_key(&self, pointer: Pos2) -> HoverKey {
        let mut view_proj = [0u32; 16];
        for (bits, value) in view_proj.iter_mut().zip(self.camera.view_projection().data) {
            *bits = value.to_bits();
        }
        HoverKey {
            pointer: [pointer.x.to_bits(), pointer.y.to_bits()],
            view_proj,
            revision: self.viewer.revision(),
        }
    }

    /// Where the point `pos` (Å) appears in `rect`, or `None` behind the camera. The exact
    /// inverse of the camera's `ray_from_screen`, which picking uses.
    pub fn project(&self, rect: Rect, pos: [f64; 3]) -> Option<Pos2> {
        project(&self.camera, rect, pos)
    }

    pub fn free(&mut self, render_state: &egui_wgpu::RenderState) {
        self.free_retired(render_state);
        self.renderer.free_egui_texture(render_state);
    }

    /// Let the textures of the renderers earlier looks used go.
    fn free_retired(&mut self, render_state: &egui_wgpu::RenderState) {
        for mut renderer in self.retired.drain(..) {
            renderer.free_egui_texture(render_state);
        }
    }
}

/// A picture drawn by [`Viewport3d::render_picture`].
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// Premultiplied RGBA8, row by row from the top; the background is transparent.
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// The pixels a point of the view spans in it.
    pub px_per_point: f32,
}

/// What [`Viewport3d::render`] drew.
enum Drawn {
    /// The on-screen target, left on the GPU.
    Shown,
    /// A picture read back: RGBA8 rows from the top, premultiplied alpha…
    Premultiplied(Vec<u8>),
    /// …or straight alpha (the schematic's export).
    Straight(Vec<u8>),
}

impl Drawn {
    /// The picture's pixels with premultiplied alpha (none for [`Drawn::Shown`]).
    fn premultiplied(self) -> Vec<u8> {
        match self {
            Drawn::Shown => Vec::new(),
            Drawn::Premultiplied(rgba) => rgba,
            Drawn::Straight(mut rgba) => {
                for px in rgba.as_chunks_mut::<4>().0 {
                    let a = u32::from(px[3]);
                    for c in &mut px[..3] {
                        *c = ((u32::from(*c) * a + 127) / 255) as u8;
                    }
                }
                rgba
            }
        }
    }
}

/// An exported picture is this many times the on-screen size of the view…
const IMAGE_SCALE: u32 = 2;
/// …drawn at this many samples per pixel a side, for smooth edges.
const IMAGE_SUPERSAMPLE: u32 = 2;

/// Average each `factor` × `factor` block of premultiplied RGBA8 pixels into one. Averaging
/// premultiplied values keeps a transparent neighbour from darkening an edge.
fn downsample_premultiplied(rgba: &[u8], width: u32, height: u32, factor: u32) -> Vec<u8> {
    if factor <= 1 {
        return rgba.to_vec();
    }
    let (out_w, out_h) = ((width / factor) as usize, (height / factor) as usize);
    let (width, factor) = (width as usize, factor as usize);
    let samples = (factor * factor) as u32;
    let mut out = Vec::with_capacity(out_w * out_h * 4);
    for y in 0..out_h {
        for x in 0..out_w {
            let mut sum = [0u32; 4];
            for dy in 0..factor {
                let row = (y * factor + dy) * width;
                for dx in 0..factor {
                    let i = (row + x * factor + dx) * 4;
                    for (s, &v) in sum.iter_mut().zip(&rgba[i..i + 4]) {
                        *s += u32::from(v);
                    }
                }
            }
            out.extend(sum.map(|s| ((s + samples / 2) / samples) as u8));
        }
    }
    out
}

/// PNG bytes of premultiplied RGBA8 pixels, the colour divided back out of the alpha (PNG's
/// alpha is straight).
pub(crate) fn encode_png(mut rgba: Vec<u8>, width: u32, height: u32) -> Result<Vec<u8>, String> {
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a == 0 {
            px[..3].fill(0);
        } else if a < 255 {
            for c in &mut px[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    encode_straight_png(rgba, width, height)
}

/// PNG bytes of straight-alpha RGBA8 pixels.
fn encode_straight_png(rgba: Vec<u8>, width: u32, height: u32) -> Result<Vec<u8>, String> {
    let image = image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "pixel buffer does not match the image size".to_owned())?;
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(png)
}

fn project(camera: &OrbitalCamera, rect: Rect, pos: [f64; 3]) -> Option<Pos2> {
    let world = to_nm(pos) - camera.position();
    let local = camera.camera_rotation().inverse().rotate_vec(world);
    if local.z <= 1e-6 {
        return None;
    }
    let (width, height) = (rect.width().max(1.0), rect.height().max(1.0));
    let tan_half = (camera.fov_y() * 0.5).tan();
    let ndc_x = local.x / (local.z * tan_half * (width / height));
    let ndc_y = local.y / (local.z * tan_half);
    Some(Pos2::new(
        rect.min.x + (ndc_x + 1.0) * 0.5 * width,
        rect.min.y + (1.0 - ndc_y) * 0.5 * height,
    ))
}

fn to_nm(p: [f64; 3]) -> Vec3 {
    Vec3::new(
        p[0] as f32 * NM_PER_ANGSTROM,
        p[1] as f32 * NM_PER_ANGSTROM,
        p[2] as f32 * NM_PER_ANGSTROM,
    )
}

/// Group `roles` (each a set of atoms and a colour, most important first) so every atom is in
/// one group only: overlapping groups would stack translucent spheres.
pub fn exclusive_groups(roles: &[Role<'_>]) -> Vec<AtomGroup> {
    let mut used = std::collections::HashSet::new();
    roles
        .iter()
        .filter_map(|(atoms, color)| {
            let fresh: Vec<usize> = atoms.iter().copied().filter(|a| used.insert(*a)).collect();
            (!fresh.is_empty()).then_some(AtomGroup {
                atom_indices: fresh,
                color: *color,
            })
        })
        .collect()
}

/// Atoms with one highlight role, and the role's colour.
pub type Role<'a> = (&'a [usize], (f32, f32, f32));

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_transparent_background() {
        // 2×2 premultiplied: one opaque red pixel, one half-transparent red, two empty.
        let rgba = [255, 0, 0, 255, 128, 0, 0, 128, 0, 0, 0, 0, 0, 0, 0, 0];
        let one = downsample_premultiplied(&rgba, 2, 2, 2);
        assert_eq!(one, vec![96, 0, 0, 96], "averaged while premultiplied");
        let png = encode_png(rgba.to_vec(), 2, 2).unwrap();
        let back = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(back.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(
            back.get_pixel(1, 0).0,
            [255, 0, 0, 128],
            "straight alpha in the file"
        );
        assert_eq!(
            back.get_pixel(0, 1).0,
            [0, 0, 0, 0],
            "the background stays clear"
        );
        assert_eq!(downsample_premultiplied(&rgba, 2, 2, 1), rgba.to_vec());
    }

    /// The view is drawn at the display's own pixels, but never larger than the GPU can draw;
    /// it keeps its proportions then.
    #[test]
    fn the_view_is_drawn_no_larger_than_the_gpu_can() {
        let size = |x, y, ppp| target_size(egui::vec2(x, y), ppp, 8192);
        assert_eq!(size(800.0, 600.0, 1.5), (1200, 900, 1.5));
        assert_eq!(size(8192.0, 100.0, 1.0), (8192, 100, 1.0), "just fits");
        assert_eq!(size(0.0, -5.0, 1.0), (1, 1, 1.0), "no room");
        assert_eq!(size(16384.0, 8192.0, 1.0), (8192, 4096, 0.5));
        assert_eq!(size(4096.0, 8192.0, 2.0), (4096, 8192, 1.0));
        // What egui 0.37 laid out the first frame for (see `start_ui_zoom` in `app.rs`).
        for (x, y) in [(8810.9, 8946.9), (9691.0, 9841.0), (1e7, 3.0)] {
            for ppp in [0.5, 1.0, 1.1, 1.25, 1.5, 3.0] {
                let (width, height, drawn) = size(x, y, ppp);
                assert!((1..=8192).contains(&width), "{x} × {y} at {ppp}: {width}");
                assert!((1..=8192).contains(&height), "{x} × {y} at {ppp}: {height}");
                assert!(drawn <= ppp);
            }
        }
    }

    /// Every look draws a view wider than the GPU's largest texture.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn a_view_wider_than_the_gpu_can_draw_is_shown_in_every_look() {
        let Some(render_state) = headless_render_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let max_side = render_state.device.limits().max_texture_dimension_2d;
        let model = crate::ole_server::model3d::tests::ethanol();
        // A strip, so that it is little to draw.
        let area = Rect::from_min_size(Pos2::ZERO, egui::vec2(max_side as f32 + 1500.0, 40.0));
        for kind in LookKind::ALL {
            let mut view = Viewport3d::new();
            view.set_look(ViewLook {
                kind,
                ..ViewLook::default()
            });
            view.sync(Some(&model));
            let ctx = egui::Context::default();
            let raw = egui::RawInput {
                screen_rect: Some(area),
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| {
                ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                    view.show(ui, &render_state, false).expect("drawn");
                });
            });
            output.textures_delta.clear();
            assert_eq!(view.renderer.size().0, max_side, "{kind:?}");
            assert_eq!(view.shown_points(), Some(area.size()), "{kind:?}");
            view.free(&render_state);
        }
    }

    /// Projecting a point and casting the picking ray back through that pixel must land on
    /// the point: labels and clicks agree on where an atom is.
    #[test]
    fn projection_is_the_inverse_of_the_picking_ray() {
        let mut camera = OrbitalCamera {
            center: Vec3::new(0.1, -0.2, 0.05),
            radius: 3.0,
            ..Default::default()
        };
        camera.orbit(0.7, -0.4);
        let rect = Rect::from_min_size(Pos2::new(40.0, 20.0), egui::vec2(400.0, 300.0));
        camera.set_aspect(400.0 / 300.0);

        for pos in [[1.0, 2.0, -0.5], [-3.0, 0.5, 2.0], [0.0, 0.0, 0.0]] {
            let screen = project(&camera, rect, pos).expect("in front");
            let local = screen - rect.min;
            let (origin, dir) = camera.ray_from_screen(local.x, local.y, 400.0, 300.0);
            let target = to_nm(pos) - origin;
            // The ray passes through the point: the target is parallel to the direction.
            let along = target.dot(dir);
            let off = (target - dir * along).magnitude();
            assert!(off < 1e-4, "{pos:?}: {off}");
        }
        // The centre of rotation is in the middle of the view.
        let centre = project(
            &camera,
            rect,
            [1.0, -2.0, 0.5], // camera.center in Å
        )
        .unwrap();
        assert!((centre - rect.center()).length() < 1e-2, "{centre:?}");
    }

    /// A swipe on a trackpad moves the view and a wheel or a pinch zooms; with the wheel claimed
    /// (a bond is picked) both turn the bond, without the momentum, and a pinch still zooms.
    #[test]
    fn swipes_pan_and_wheels_and_pinches_zoom() {
        use egui::MouseWheelSource::{Momentum, Trackpad, Wheel};
        // The centre's move on the screen (points), the radius' factor, and the notches.
        let scroll = |claim: bool, source, delta, modifiers| {
            let events = [
                egui::TouchPhase::Start,
                egui::TouchPhase::Move,
                egui::TouchPhase::End,
            ]
            .map(|phase| {
                let moves = phase == egui::TouchPhase::Move;
                (moves || source != Wheel).then_some(egui::Event::MouseWheel {
                    unit: match source {
                        Wheel => egui::MouseWheelUnit::Line,
                        _ => egui::MouseWheelUnit::Point,
                    },
                    delta: if moves { delta } else { egui::Vec2::ZERO },
                    phase,
                    source,
                    modifiers,
                })
            });
            played(claim, events.into_iter().flatten().collect())
        };
        let none = egui::Modifiers::NONE;
        for source in [Trackpad, Momentum] {
            let swipe = egui::vec2(40.0, -20.0);
            let (moved, zoom, _) = scroll(false, source, swipe, none);
            assert!(moved.x > 1.0 && moved.y < -1.0, "{source:?}: {moved:?}");
            assert!((moved.x / moved.y + 2.0).abs() < 0.05, "{moved:?}");
            assert_eq!(zoom, 1.0);
        }
        let up = egui::vec2(0.0, 1.0);
        let (moved, zoom, _) = scroll(false, Wheel, up, none);
        assert!(moved == egui::Vec2::ZERO && zoom < 0.99, "{moved:?} {zoom}");
        let command = egui::Modifiers::COMMAND | egui::Modifiers::CTRL;
        let (moved, zoom, _) = scroll(false, Trackpad, up * 40.0, command);
        assert!(moved == egui::Vec2::ZERO && zoom < 0.99, "{moved:?} {zoom}");
        for claim in [false, true] {
            let (moved, zoom, notches) = played(claim, vec![egui::Event::Zoom(1.25)]);
            assert!((zoom - 0.8).abs() < 1e-4, "{zoom}");
            assert!(moved == egui::Vec2::ZERO && notches == 0.0);
        }
        for (source, delta, turns) in [
            (Wheel, up, true),
            (Trackpad, up * 40.0, true),
            (Momentum, up * 40.0, false),
        ] {
            for modifiers in [none, command] {
                let (moved, zoom, notches) = scroll(true, source, delta, modifiers);
                assert_eq!(notches > 0.0, turns, "{source:?}");
                assert!(moved == egui::Vec2::ZERO && zoom == 1.0, "{source:?}");
            }
        }
    }

    /// A swipe with Shift turns the view as a left drag of the same length does.
    #[test]
    fn a_swipe_with_shift_turns_the_view_as_a_drag_does() {
        let by = egui::vec2(30.0, -20.0);
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(600.0, 400.0));
        let mut view = Viewport3d::new();
        let shift = egui::Modifiers::SHIFT;
        let swipe = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: by,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Trackpad,
            modifiers: shift,
        };
        let over = egui::Event::PointerMoved(rect.center());
        for events in [
            vec![over.clone()],
            vec![over, egui::Event::ModifiersChanged(shift)],
            vec![swipe],
            Vec::new(),
        ] {
            let raw = egui::RawInput {
                screen_rect: Some(rect),
                events,
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| {
                let response =
                    ui.interact(rect, ui.scope_id().with("view"), Sense::click_and_drag());
                view.interact(ui.ctx(), &response, false);
            })
            .textures_delta
            .clear();
        }
        let mut dragged = Viewport3d::new();
        dragged.orbit_by(by);
        let turned = |v: &Viewport3d| {
            let r = v.camera.rotation;
            [r.w, r.x, r.y, r.z]
        };
        assert_ne!(turned(&view), turned(&Viewport3d::new()));
        assert_eq!(turned(&view), turned(&dragged));
        assert_eq!(view.camera.center, Viewport3d::new().camera.center);
    }

    /// A pinch that is not a number, which macOS may give, leaves the view as it is.
    #[test]
    fn a_pinch_that_is_not_a_number_does_nothing() {
        for claim in [false, true] {
            let (moved, zoom, notches) = played(claim, vec![egui::Event::Zoom(f32::NAN)]);
            assert_eq!((moved, zoom, notches), (egui::Vec2::ZERO, 1.0, 0.0));
        }
    }

    /// `events`, one a frame, with the pointer on a view, and what they did: how far the centre
    /// moved on the screen, the factor on the camera's distance, and the notches reported.
    fn played(claim_wheel: bool, events: Vec<egui::Event>) -> (egui::Vec2, f32, f32) {
        let ctx = egui::Context::default();
        let mut view = Viewport3d::new();
        view.camera.radius = 4.0;
        view.camera.set_aspect(600.0 / 400.0);
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(600.0, 400.0));
        let over = egui::Event::PointerMoved(rect.center());
        let mut notches = 0.0;
        let frames = [over.clone(), over].into_iter().chain(events).map(Some);
        for event in frames.chain(std::iter::repeat_n(None, 60)) {
            let raw = egui::RawInput {
                screen_rect: Some(rect),
                events: event.into_iter().collect(),
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| {
                let response =
                    ui.interact(rect, ui.scope_id().with("view"), Sense::click_and_drag());
                notches += view
                    .interact(ui.ctx(), &response, claim_wheel)
                    .wheel_notches;
            })
            .textures_delta
            .clear();
        }
        // The view went one way, so what stood in the middle went the other.
        let origin = view.project(rect, [0.0; 3]).unwrap();
        (origin - rect.center(), view.camera.radius / 4.0, notches)
    }

    /// The screen basis agrees with the projection: a point moved by a Shift+drag's translation
    /// lands under the pointer, and the toward-the-viewer direction comes nearer the camera.
    #[test]
    fn the_screen_basis_follows_the_pointer() {
        use crate::assembly::place::drag_translation;
        let mut view = Viewport3d::new();
        view.camera.center = Vec3::new(0.2, 0.1, -0.3);
        view.camera.radius = 4.0;
        view.camera.orbit(0.9, -0.5);
        let rect = Rect::from_min_size(Pos2::new(10.0, 30.0), egui::vec2(500.0, 400.0));
        view.camera.set_aspect(500.0 / 400.0);
        let at = [3.0, -1.0, 2.0];
        let basis = view.screen_basis(rect, at);
        let before = view.project(rect, at).unwrap();
        let moved = crate::assembly::math::add(at, drag_translation(&basis, [25.0, -15.0]));
        let after = view.project(rect, moved).unwrap();
        let shift = after - before;
        assert!(
            (shift.x - 25.0).abs() < 0.5 && (shift.y + 15.0).abs() < 0.5,
            "{shift:?}"
        );
        let camera = view.camera.position();
        let distance = |p: [f64; 3]| (to_nm(p) - camera).magnitude();
        let nearer = crate::assembly::math::add(at, basis.toward_viewer);
        assert!(distance(nearer) < distance(at));
        let c = view.view_center();
        assert!((c[0] - 2.0).abs() < 1e-5 && (c[2] + 3.0).abs() < 1e-5);
    }

    /// Spheres and ball-and-stick are different drawings, not one style under two names.
    #[test]
    fn spheres_and_ball_and_stick_draw_differently() {
        assert_eq!(Style3d::BallAndStick.render_style(), RenderStyle::BallStick);
        assert_eq!(Style3d::Spheres.render_style(), RenderStyle::Circles);
        assert_eq!(Style3d::Wireframe.render_style(), RenderStyle::Wireframe);
        for (i, a) in Style3d::ALL.iter().enumerate() {
            for b in &Style3d::ALL[i + 1..] {
                assert_ne!(a.render_style(), b.render_style(), "{a:?} {b:?}");
            }
        }
    }

    /// The rim is given in points: the renderer gets it in pixels of its target, at the display
    /// scale on screen and widened by an export's magnification, and only while the outline is
    /// on and the style draws atoms.
    #[test]
    fn the_outline_follows_the_setting_the_style_and_the_pixel_scale() {
        let rim = |view: &Viewport3d| view.renderer.outline();
        let mut view = Viewport3d::new();
        assert_eq!(rim(&view), None);
        view.pixels_per_point = 2.0;
        view.set_outline(true);
        let shown = Outline {
            width_px: OUTLINE.width_px * 2.0,
            ..OUTLINE
        };
        assert_eq!(rim(&view), Some(shown));
        view.set_style(Style3d::Spheres);
        assert_eq!(rim(&view), Some(shown));
        // An export at 4 render pixels a screen pixel.
        view.set_outline_scale(2.0 * 4.0);
        assert_eq!(rim(&view).unwrap().width_px, OUTLINE.width_px * 8.0);
        view.set_outline_scale(view.pixels_per_point);
        assert_eq!(rim(&view), Some(shown));
        // Wireframe draws no atoms to rim, and the setting comes back with the next style.
        view.set_style(Style3d::Wireframe);
        assert_eq!(rim(&view), None);
        view.set_style(Style3d::BallAndStick);
        assert_eq!(rim(&view), Some(shown));
        view.set_outline(false);
        assert_eq!(rim(&view), None);
        view.set_style(Style3d::Spheres);
        assert_eq!(rim(&view), None);
    }

    /// Spheres draws each atom at its van der Waals radius and ball-and-stick at the small
    /// one, whichever is chosen first and whether a model or a scene is shown.
    #[test]
    fn the_atom_radii_follow_the_style() {
        let atoms = [
            Atom3d {
                element: "C".into(),
                pos: [0.0, 0.0, 0.0],
            },
            Atom3d {
                element: "H".into(),
                pos: [1.1, 0.0, 0.0],
            },
        ];
        let radii = |view: &Viewport3d| view.viewer.atom_radii.clone().unwrap();
        let expected = |scale: f32| vec![vdw_radius("C") * scale, vdw_radius("H") * scale];

        let mut view = Viewport3d::new();
        view.sync_scene(
            Some(Scene {
                source: 1,
                revision: 1,
                atoms: &atoms,
                bonds: &[],
                segments: Segments::none(),
            }),
            0,
            || vec![Paint::Element; 2],
        );
        assert_eq!(radii(&view), expected(BALL_AND_STICK_ATOM_SCALE));
        view.set_style(Style3d::Spheres);
        assert_eq!(radii(&view), expected(1.0));
        view.set_style(Style3d::BallAndStick);
        assert_eq!(radii(&view), expected(BALL_AND_STICK_ATOM_SCALE));

        // Chosen before the model arrives.
        let mut view = Viewport3d::new();
        view.set_style(Style3d::Spheres);
        view.sync(Some(&Model3d {
            atoms: atoms.to_vec(),
            bonds: Vec::new(),
            force_field: crate::three_d::ForceField::Uff,
            solvation: crate::three_d::Solvation::default(),
            energy: 0.0,
            energy_unit: String::new(),
            formula: String::new(),
            molfile: String::new(),
        }));
        assert_eq!(radii(&view), expected(1.0));
    }

    /// A click lands on the atom as drawn: in spheres the whole van der Waals sphere, in
    /// ball-and-stick only the small ball, and that still holds after the style changes once
    /// picking has run.
    #[test]
    fn clicks_hit_the_atoms_as_drawn() {
        let mut view = Viewport3d::new();
        view.sync(Some(&Model3d {
            atoms: vec![Atom3d {
                element: "C".into(),
                pos: [0.0, 0.0, 0.0],
            }],
            bonds: Vec::new(),
            force_field: crate::three_d::ForceField::Uff,
            solvation: crate::three_d::Solvation::default(),
            energy: 0.0,
            energy_unit: String::new(),
            formula: String::new(),
            molfile: String::new(),
        }));
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), egui::vec2(400.0, 300.0));
        view.camera.set_aspect(400.0 / 300.0);
        view.reset_view();
        // 1.0 Å beside the centre, across the line of sight: inside the carbon's 1.7 Å van der
        // Waals sphere, outside its ball-and-stick ball (0.43 Å).
        let basis = view.screen_basis(rect, [0.0; 3]);
        let beside = view.project(rect, basis.right).expect("in front");
        let centre = view.project(rect, [0.0; 3]).expect("in front");

        assert_eq!(view.pick(centre, rect), Hit::Atom(0));
        assert_eq!(view.pick(beside, rect), Hit::Nothing);
        view.set_style(Style3d::Spheres);
        assert_eq!(view.pick(beside, rect), Hit::Atom(0));
        view.set_style(Style3d::Wireframe);
        assert_eq!(view.pick(centre, rect), Hit::Atom(0));
        assert_eq!(view.pick(beside, rect), Hit::Nothing);
        view.set_style(Style3d::BallAndStick);
        assert_eq!(view.pick(beside, rect), Hit::Nothing);
    }

    /// A highlight shows outside the atom it marks: in spheres, around the largest van der
    /// Waals sphere; otherwise around the ball-and-stick atoms.
    #[test]
    fn highlights_are_wider_than_the_atoms() {
        let largest = ["H", "C", "N", "O", "F", "P", "S", "Cl", "Br", "I", "Xx"]
            .map(vdw_radius)
            .into_iter()
            .fold(0.0, f32::max);
        assert!(highlight_radius(RenderStyle::Circles) > largest);
        assert!(highlight_radius(RenderStyle::BallStick) > largest * BALL_AND_STICK_ATOM_SCALE);
    }

    #[test]
    fn each_atom_is_highlighted_once() {
        let groups = exclusive_groups(&[
            (&[1, 2], (1.0, 0.0, 0.0)),
            (&[2, 3], (0.0, 1.0, 0.0)),
            (&[1], (0.0, 0.0, 1.0)),
        ]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].atom_indices, vec![1, 2]);
        assert_eq!(groups[1].atom_indices, vec![3]);
    }

    /// A scene reloads only when its revision changes, recolours on a new colour key, and is
    /// reframed only when another source is shown or the atom count changes.
    #[test]
    fn a_scene_reloads_on_a_new_revision_and_reframes_on_a_new_source() {
        let mut atoms = vec![
            Atom3d {
                element: "C".into(),
                pos: [0.0, 0.0, 0.0],
            },
            Atom3d {
                element: "N".into(),
                pos: [10.0, 0.0, 0.0],
            },
        ];
        fn scene(source: u64, revision: u64, atoms: &[Atom3d]) -> Scene<'_> {
            Scene {
                source,
                revision,
                atoms,
                bonds: &[],
                segments: Segments::none(),
            }
        }
        let mut view = Viewport3d::new();
        let mut calls = 0;
        view.sync_scene(Some(scene(1, 1, &atoms)), 0, || {
            calls += 1;
            vec![Paint::Element; 2]
        });
        assert!(std::mem::take(&mut view.reframe));
        view.camera.radius = 42.0;
        // Same revision: nothing is reloaded, even though the atoms moved.
        atoms[1].pos = [20.0, 0.0, 0.0];
        view.sync_scene(Some(scene(1, 1, &atoms)), 0, || unreachable!());
        let x = view.viewer.molecule().unwrap().atoms[1].position.x;
        assert!((x - 1.0).abs() < 1e-6);
        // A new colour key recolours only.
        view.sync_scene(Some(scene(1, 1, &atoms)), 5, || {
            calls += 1;
            vec![Paint::Unit(1); 2]
        });
        assert_eq!(
            view.viewer.atom_colors.as_deref().unwrap()[0],
            moleucle_3dview_rs::look::unit_atom_color(Theme::Stage, 1, "C")
        );
        // A new revision reloads, keeping the camera.
        view.sync_scene(Some(scene(1, 2, &atoms)), 5, || {
            calls += 1;
            vec![Paint::Unit(1); 2]
        });
        let x = view.viewer.molecule().unwrap().atoms[1].position.x;
        assert!((x - 2.0).abs() < 1e-6);
        assert!(!view.reframe && view.camera.radius == 42.0);
        assert_eq!(calls, 3);
        // Another source is framed, and so is another atom count.
        view.sync_scene(Some(scene(2, 2, &atoms)), 5, || vec![Paint::Unit(1); 2]);
        assert!(std::mem::take(&mut view.reframe));
        view.sync_scene(Some(scene(2, 3, &atoms[..1])), 5, || {
            vec![Paint::Unit(1); 1]
        });
        assert!(view.reframe);
        view.sync_scene(None, 0, Vec::new);
        assert!(view.viewer.molecule().is_none());
    }

    #[test]
    fn a_cell_is_outlined_and_repeated_only_when_asked() {
        let mut view = Viewport3d::new();
        let cell = [[10.0, 0.0, 0.0], [0.0, 12.0, 0.0], [1.0, 0.0, 8.0]];
        view.set_cell(Some(cell), Some((cell, [3, 1, 1])));
        let stored =
            moleucle_3dview_rs::with_state_by_type::<SimulationCellState, _>(&view.shared, |s| *s)
                .unwrap();
        assert!((stored.vectors[2].x - 0.1).abs() < 1e-6, "Å → nm");
        let images = view.viewer.periodic_images().unwrap();
        assert_eq!(images.len(), 3);
        // One copy per axis is no images; no outline is an empty cell.
        view.set_cell(None, Some((cell, [1, 1, 1])));
        assert!(view.viewer.periodic_images().is_none());
        let stored =
            moleucle_3dview_rs::with_state_by_type::<SimulationCellState, _>(&view.shared, |s| *s)
                .unwrap();
        assert!(stored.is_empty());
    }

    #[test]
    fn a_preferred_camera_replaces_the_framing_of_a_new_model() {
        use crate::three_d::{Atom3d, Bond3d, ForceField};
        let atom = |element: &str, x: f64| Atom3d {
            element: element.into(),
            pos: [x, 0.0, 0.0],
        };
        let model = Model3d {
            atoms: vec![atom("C", 0.0), atom("O", 1.4)],
            bonds: vec![Bond3d {
                begin: 0,
                end: 1,
                order: 2,
            }],
            force_field: ForceField::Uff,
            solvation: crate::three_d::Solvation::default(),
            energy: 0.0,
            energy_unit: String::new(),
            formula: String::new(),
            molfile: String::new(),
        };
        let mut view = Viewport3d::new();
        view.sync(Some(&model));
        view.frame_new_model();
        let framed = view.camera_state();
        let mut turned = Viewport3d::new();
        turned.camera.orbit(0.8, -0.3);
        turned.camera.radius = 7.5;
        turned.camera.center = Vec3::new(0.1, 0.2, 0.3);
        let wanted = turned.camera_state();
        assert_ne!(wanted, framed);

        let mut view = Viewport3d::new();
        view.prefer_camera(Some(wanted));
        view.sync(Some(&model));
        view.frame_new_model();
        let got = view.camera_state();
        assert_eq!(got.center, wanted.center);
        assert_eq!(got.radius, wanted.radius);
        for (a, b) in got.rotation.iter().zip(wanted.rotation) {
            assert!((a - b).abs() < 1e-5, "{got:?} vs {wanted:?}");
        }

        // A state that is not usable frames the model instead.
        let broken = CameraState {
            radius: f32::NAN,
            ..wanted
        };
        assert!(!broken.is_usable());
        let mut view = Viewport3d::new();
        view.prefer_camera(Some(broken));
        view.sync(Some(&model));
        view.frame_new_model();
        assert_eq!(view.camera_state(), framed);
    }

    #[test]
    fn a_model_is_framed_once_and_then_only_moved() {
        use crate::three_d::{Atom3d, Bond3d, ForceField};
        let mut model = Model3d {
            atoms: vec![
                Atom3d {
                    element: "C".into(),
                    pos: [0.0, 0.0, 0.0],
                },
                Atom3d {
                    element: "O".into(),
                    pos: [1.4, 0.0, 0.0],
                },
            ],
            bonds: vec![Bond3d {
                begin: 0,
                end: 1,
                order: 1,
            }],
            force_field: ForceField::Uff,
            solvation: crate::three_d::Solvation::default(),
            energy: 0.0,
            energy_unit: String::new(),
            formula: String::new(),
            molfile: String::new(),
        };
        let mut view = Viewport3d::new();
        view.sync(Some(&model));
        let framed = (view.camera.center, view.camera.radius);
        view.camera.radius *= 3.0;
        model.atoms[1].pos = [1.6, 0.0, 0.0];
        view.sync(Some(&model));
        assert_eq!(
            view.camera.radius,
            framed.1 * 3.0,
            "an edit keeps the camera"
        );
        let atoms = &view.viewer.molecule().unwrap().atoms;
        assert!((atoms[1].position.x - 0.16).abs() < 1e-6);
        view.sync(None);
        assert!(view.viewer.molecule().is_none());
    }

    /// A GPU device of its own, with no window; `None` on a machine without one.
    pub(crate) fn headless_render_state() -> Option<egui_wgpu::RenderState> {
        fn block_on<F: std::future::Future>(future: F) -> F::Output {
            let mut future = std::pin::pin!(future);
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            loop {
                if let std::task::Poll::Ready(out) = future.as_mut().poll(&mut context) {
                    return out;
                }
                std::thread::yield_now();
            }
        }
        block_on(egui_wgpu::RenderState::create(
            &egui_wgpu::WgpuConfiguration::default(),
            &eframe::wgpu::Instance::default(),
            None,
            egui_wgpu::RendererOptions::default(),
        ))
        .ok()
    }

    /// The pixels of [`OUTLINE`]'s near-black rim in RGBA8 rows (straight or premultiplied:
    /// they are opaque): nothing the model's atom colours, their shading or the dark
    /// background is drawn in comes this dark.
    pub(crate) fn rim_pixels(rgba: &[u8]) -> usize {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] >= 250 && p[0].max(p[1]).max(p[2]) < 20)
            .count()
    }

    /// The view on screen at a display scale of 2, drawn by [`Viewport3d::show`] as the 3D view
    /// draws it (dark background), read back with the size it was shown at in points.
    fn shown_on_screen(
        render_state: &egui_wgpu::RenderState,
        model: &Model3d,
        style: Style3d,
        outline: bool,
    ) -> (Viewport3d, Vec<u8>) {
        let mut view = Viewport3d::new();
        view.set_style(style);
        view.set_outline(outline);
        view.sync(Some(model));
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(240.0, 180.0))),
            ..Default::default()
        };
        ctx.set_pixels_per_point(2.0);
        let mut output = ctx.run_ui(raw, |ui| {
            let area = Rect::from_min_size(Pos2::ZERO, egui::vec2(240.0, 180.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                view.show(ui, render_state, false).expect("drawn");
            });
        });
        output.textures_delta.clear();
        let rgba = view.renderer.read_rgba(render_state).expect("read back");
        (view, rgba)
    }

    /// How a premultiplied picture the size of the `screen` compares with it, laid over the
    /// screen's `background` (the target is not sRGB, so the blend is in the stored values, as
    /// the GPU's): the mean difference of the channels, and the rim pixels on screen and in it.
    fn against_screen(screen: &[u8], picture: &[u8], background: [f32; 4]) -> (f64, usize, usize) {
        let background = background.map(|c| (c * 255.0).round() as u32);
        let over: Vec<u8> = picture
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| {
                let a = u32::from(p[3]);
                let mut out = [255u8; 4];
                for k in 0..3 {
                    out[k] =
                        (u32::from(p[k]) + (background[k] * (255 - a) + 127) / 255).min(255) as u8;
                }
                out
            })
            .collect();
        assert_eq!(screen.len(), over.len(), "the same size");
        let differ: u64 = screen
            .iter()
            .zip(&over)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum();
        let mean = differ as f64 / screen.len() as f64;
        (mean, rim_pixels(screen), rim_pixels(&over))
    }

    /// A camera on its way turns at an even rate about one axis, the shorter way round, whichever
    /// sign the quaternions have.
    #[test]
    fn a_camera_turns_evenly_the_shorter_way() {
        let about_z = |degrees: f32| {
            let half = degrees.to_radians() / 2.0;
            [half.cos(), 0.0, 0.0, half.sin()]
        };
        let same = |a: [f32; 4], b: [f32; 4]| {
            let dot: f32 = a.iter().zip(&b).map(|(a, b)| a * b).sum();
            assert!(dot.abs() > 1.0 - 1e-6, "{a:?} {b:?}");
        };
        let origin = about_z(0.0);
        for (degrees, turn) in [
            (100.0, 100.0),
            (170.0, 170.0),
            (260.0, -100.0),
            (0.01, 0.01),
        ] {
            for from in [about_z(degrees), about_z(degrees).map(|v| -v)] {
                for s in [0.0, 0.25, 0.5, 1.0] {
                    same(turned_towards(from, origin, s), about_z(turn * (1.0 - s)));
                }
            }
        }
        // Half a turn has no shorter way, but is one all the same.
        let half = turned_towards(about_z(180.0), origin, 0.5);
        assert!(
            (half[3].abs() - 45f32.to_radians().sin()).abs() < 1e-5,
            "{half:?}"
        );
    }

    /// Fitting the view brings the whole model into it from the first direction.
    #[test]
    fn fitting_the_view_turns_it_back_too() {
        let mut view = Viewport3d::new();
        view.sync(Some(&crate::ole_server::model3d::tests::ethanol()));
        view.frame_new_model();
        let first = view.camera_state();
        view.camera.orbit(1.2, -0.7);
        view.camera.radius *= 3.0;
        view.camera.center.x += 0.4;
        let away = view.camera_state();
        view.fit_view();
        assert_eq!(view.camera_state(), away, "nothing jumps");
        let ctx = egui::Context::default();
        let mut angles = Vec::new();
        for k in 0..=30 {
            let raw = egui::RawInput {
                time: Some(1.0 + f64::from(k) / 60.0),
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| {
                if let Some(state) = view.glide.step(ui.ctx()) {
                    view.place_camera(&state);
                }
            });
            output.textures_delta.clear();
            let [w, ..] = view.camera_state().rotation;
            angles.push(2.0 * w.abs().min(1.0).acos().to_degrees());
        }
        assert_eq!(view.camera_state(), first);
        assert!(
            angles[0] > 60.0 && angles.is_sorted_by(|a, b| a >= b),
            "{angles:?}"
        );
        let longest = angles.windows(2).map(|a| a[0] - a[1]).fold(0.0, f32::max);
        assert!(longest < angles[0] / 10.0, "{angles:?}");
    }

    /// The shaders are compiled off the UI thread, the view saying so meanwhile; then it draws
    /// what it draws when it compiles them itself. A look chosen while another's are compiled
    /// gets its own, and a picture asked for meanwhile is drawn.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn shaders_are_compiled_beside_the_ui() {
        let Some(render_state) = headless_render_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let model = crate::ole_server::model3d::tests::ethanol();
        let ctx = egui::Context::default();
        let kinds = [
            LookKind::Standard,
            LookKind::ALL
                .into_iter()
                .find(|k| k.presentation().is_some())
                .unwrap(),
            LookKind::Schematic,
            LookKind::Sketch,
        ];
        // The longest frame while they are compiled, the frame that then draws, the pixels.
        let shown = |view: &mut Viewport3d, wait: bool| {
            view.sync(Some(&model));
            let (mut compiling, mut longest) = (0, std::time::Duration::ZERO);
            loop {
                let start = std::time::Instant::now();
                let mut drawn = false;
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(240.0, 180.0))),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(raw, |ui| {
                    drawn = !wait || !view.show_compiling(ui, &render_state);
                    if drawn {
                        view.show(ui, &render_state, false).expect("drawn");
                    }
                });
                output.textures_delta.clear();
                if drawn {
                    let last = start.elapsed();
                    let pixels = view.renderer.read_rgba(&render_state).expect("read back");
                    return (compiling, longest, last, pixels);
                }
                longest = longest.max(start.elapsed());
                compiling += 1;
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        for kind in kinds {
            let look = ViewLook {
                kind,
                ..ViewLook::STANDARD
            };
            let [mut view, mut plain] = [(); 2].map(|()| Viewport3d::new());
            view.set_look(look);
            plain.set_look(look);
            let (_, _, itself, expected) = shown(&mut plain, false);
            let (compiling, longest, first, pixels) = shown(&mut view, true);
            eprintln!(
                "{kind:?}: compiling in the frame {itself:?}; beside it {compiling} frames of at \
                 most {longest:?}, then {first:?}"
            );
            assert!(compiling > 0, "{kind:?}: said to be compiling");
            assert!(pixels == expected, "{kind:?}: the same picture");
            view.free(&render_state);
            plain.free(&render_state);
        }

        // Another look chosen meanwhile.
        let mut view = Viewport3d::new();
        assert!(!view.compile_shaders(&render_state, &ctx));
        view.set_look(ViewLook {
            kind: LookKind::Schematic,
            ..ViewLook::STANDARD
        });
        shown(&mut view, true);
        assert!(matches!(view.renderer, ActiveRenderer::Schematic(_)));
        view.free(&render_state);

        // A frame drawn without waiting.
        let mut view = Viewport3d::new();
        assert!(!view.compile_shaders(&render_state, &ctx));
        shown(&mut view, false);
        assert!(view.compile_shaders(&render_state, &ctx));
        view.free(&render_state);
    }

    /// Every picture drawn off screen shows the model as the screen does: the same framing,
    /// colours, radii and sticks, and the rim when the outline is on, as wide on the model.
    /// Laid over the screen's background they differ from it only by their smoother edges.
    /// The copy's picture (an embedded object's is drawn the same way, from its look) also
    /// keeps its rim through the object's PNG and the pictures Office is given; the PNG export
    /// of the view, at twice the size, is compared once brought down to it.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn pictures_are_drawn_as_the_screen_shows_the_model() {
        let Some(render_state) = headless_render_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let model = crate::ole_server::model3d::tests::ethanol();
        for style in [Style3d::BallAndStick, Style3d::Spheres, Style3d::Wireframe] {
            for outline in [true, false] {
                let rimmed = outline && style != Style3d::Wireframe;
                let (mut view, screen) = shown_on_screen(&render_state, &model, style, outline);
                let points = view.shown_points().expect("shown");
                let (width, height) = view.renderer.size();
                assert_eq!((width, height), (480, 360), "physical pixels");
                let check = |what: &str, (mean, on_screen, in_picture): (f64, usize, usize)| {
                    eprintln!(
                        "{style:?}, outline {outline}, {what}: rim {on_screen} px on screen, \
                         {in_picture} px in the picture; mean difference {mean:.2}"
                    );
                    assert!(mean < 3.0, "{style:?} {outline} {what}: {mean}");
                    if rimmed {
                        assert!(on_screen > 500, "{style:?} {what}: {on_screen}");
                        let ratio = in_picture as f64 / on_screen as f64;
                        assert!((0.75..1.33).contains(&ratio), "{style:?} {what}: {ratio}");
                    } else {
                        assert!(on_screen < 20 && in_picture < 20, "{style:?} {what}");
                    }
                    in_picture
                };

                // The copy's picture, from the look of the view.
                let look = Look3d::of_view(
                    style,
                    view.outline,
                    Some(view.camera_state()),
                    [points.x, points.y],
                );
                assert_eq!(look.picture_px_per_point(), 2.0, "the screen's scale");
                let picture = Viewport3d::render_picture(&render_state, &model, &look).unwrap();
                assert_eq!((picture.width, picture.height), (width, height));
                let in_picture = check(
                    "copy",
                    against_screen(&screen, &picture.rgba, view.clear_color),
                );

                // The rim survives the object's PNG and the pictures Office is given: the
                // alpha-blended bitmap of the EMF and the opaque one of the metafile and DIB.
                let object =
                    crate::ole_server::model3d::Object3d::new(&model, look, Some(&picture))
                        .unwrap();
                let pixels = object.pixels().unwrap();
                let alpha = pixels.premultiplied_bgra_bottom_up();
                let opaque = pixels.over_white_bgra_bottom_up();
                for (name, rgba) in [
                    ("png", &pixels.rgba),
                    ("alpha", &alpha),
                    ("opaque", &opaque),
                ] {
                    let rim = rim_pixels(rgba);
                    if rimmed {
                        assert!(rim * 10 >= in_picture * 9, "{style:?} {name}: {rim}");
                    } else {
                        assert!(rim < 20, "{style:?} {name}: {rim}");
                    }
                }

                // The PNG export: twice the size, premultiplied again and brought down.
                let png = view.render_png(&render_state).unwrap();
                let image = image::load_from_memory(&png).unwrap().to_rgba8();
                assert_eq!(image.dimensions(), (2 * width, 2 * height));
                let mut rgba = image.into_raw();
                for px in rgba.as_chunks_mut::<4>().0 {
                    let a = u32::from(px[3]);
                    for c in &mut px[..3] {
                        *c = ((u32::from(*c) * a + 127) / 255) as u8;
                    }
                }
                let exported = downsample_premultiplied(&rgba, 2 * width, 2 * height, 2);
                check(
                    "PNG export",
                    against_screen(&screen, &exported, view.clear_color),
                );
            }
        }
    }

    /// The highlights, the bond axis and the unit cell.
    const OVERLAYS: usize = 3;

    fn look(kind: LookKind) -> ViewLook {
        ViewLook {
            kind,
            ..ViewLook::STANDARD
        }
    }

    /// Choosing a look that needs another renderer replaces the renderer, gives the new one
    /// the overlays (highlights, bond axis, cell) and the style, and lets the old one's texture
    /// go at the next show; a look the renderer can draw keeps it. The atoms are recoloured
    /// from the new look's palette, and back again.
    #[test]
    fn a_new_look_brings_its_renderer_with_the_overlays_and_colours() {
        let mut view = Viewport3d::new();
        view.set_style(Style3d::Spheres);
        view.sync(Some(&crate::ole_server::model3d::tests::ethanol()));
        let standard = view.viewer.atom_colors.clone().unwrap();
        assert_eq!(
            standard[0],
            moleucle_3dview_rs::look::element_color(Theme::Stage, "C"),
            "the dark background's colours"
        );
        assert_eq!(view.overlays, OVERLAYS);

        view.set_look(look(LookKind::Paper));
        assert!(matches!(view.renderer, ActiveRenderer::Presentation(_)));
        assert_eq!(view.overlays, OVERLAYS, "the overlays again");
        assert_eq!(
            view.retired.len(),
            1,
            "the old texture goes at the next show"
        );
        assert_eq!(view.renderer.render_style(), {
            #[allow(deprecated)]
            let spheres = RenderStyle::BallOnly;
            spheres
        });
        let paper = view.viewer.atom_colors.clone().unwrap();
        assert_eq!(
            paper[0],
            moleucle_3dview_rs::Look::paper().element_color("C")
        );
        // Another presentation look: the same renderer.
        view.set_look(look(LookKind::Titanium));
        assert_eq!(view.retired.len(), 1);
        assert_ne!(view.viewer.atom_colors.clone().unwrap(), paper);

        view.set_look(look(LookKind::Schematic));
        assert!(matches!(view.renderer, ActiveRenderer::Schematic(_)));
        assert_eq!(view.overlays, OVERLAYS);
        assert_eq!(view.viewer.atom_colors, None, "its own palette");
        view.set_look(look(LookKind::Sketch));
        assert!(matches!(view.renderer, ActiveRenderer::Sketch(_)));
        assert_eq!(view.overlays, OVERLAYS);

        view.set_look(ViewLook::STANDARD);
        assert!(matches!(view.renderer, ActiveRenderer::Standard(_)));
        assert_eq!(view.renderer.render_style(), RenderStyle::Circles);
        assert_eq!(view.viewer.atom_colors.clone().unwrap(), standard);
        assert_eq!(view.retired.len(), 4);
        // On a light background the light background's colours.
        view.set_background(egui::Color32::WHITE, true);
        assert_eq!(
            view.viewer.atom_colors.clone().unwrap()[0],
            moleucle_3dview_rs::look::element_color(Theme::Paper, "C")
        );
    }

    /// The schematic colours by unit only when the atoms are: its style follows the paints.
    #[test]
    fn the_schematic_takes_units_from_the_colours() {
        use moleucle_3dview_rs::schematic::UnitColoring;
        let atoms = [
            Atom3d {
                element: "C".into(),
                pos: [0.0, 0.0, 0.0],
            },
            Atom3d {
                element: "C".into(),
                pos: [1.5, 0.0, 0.0],
            },
        ];
        let scene = |revision| Scene {
            source: 1,
            revision,
            atoms: &atoms,
            bonds: &[],
            segments: Segments::none(),
        };
        let coloring = |view: &Viewport3d| match &view.renderer {
            ActiveRenderer::Schematic(r) => r.style().unit_coloring,
            _ => unreachable!(),
        };
        let mut view = Viewport3d::new();
        view.set_look(look(LookKind::Schematic));
        view.sync_scene(Some(scene(1)), 0, || vec![Paint::Element; 2]);
        assert_eq!(coloring(&view), UnitColoring::Off);
        view.sync_scene(Some(scene(1)), 1, || vec![Paint::Unit(0), Paint::Unit(1)]);
        assert_eq!(coloring(&view), UnitColoring::AtomColors);
        let colors = view.viewer.atom_colors.clone().unwrap();
        assert_ne!(colors[0], colors[1], "two units");
    }

    /// The view drawn in `look` on screen (dark background, a display scale of 2).
    fn shown_in(
        render_state: &egui_wgpu::RenderState,
        view: &mut Viewport3d,
        groups: Vec<AtomGroup>,
    ) -> Vec<u8> {
        view.set_highlights(groups, Vec::new());
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(240.0, 180.0))),
            ..Default::default()
        };
        ctx.set_pixels_per_point(2.0);
        let mut output = ctx.run_ui(raw, |ui| {
            let area = Rect::from_min_size(Pos2::ZERO, egui::vec2(240.0, 180.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                view.show(ui, render_state, false).expect("drawn");
            });
        });
        output.textures_delta.clear();
        view.renderer.read_rgba(render_state).expect("read back")
    }

    /// Every look draws the overlays its renderer was given (a highlight changes the picture),
    /// and its saved and copied pictures have no background: transparent corners around an
    /// opaque model, in the PNG export and in the copy's picture alike.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn every_look_draws_the_overlays_and_exports_without_a_background() {
        let Some(render_state) = headless_render_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let model = crate::ole_server::model3d::tests::ethanol();
        let highlight = vec![AtomGroup {
            atom_indices: (0..model.atoms.len()).collect(),
            color: (1.0, 0.2, 0.8),
        }];
        let mut view = Viewport3d::new();
        view.sync(Some(&model));
        for kind in LookKind::ALL {
            let chosen = ViewLook {
                kind,
                rings: RingStyle::Plate,
                palette: SchematicColors::Nordic,
                sketch: SketchMedium::Crosshatch,
            };
            // Switched to from the last look, as the user would.
            view.set_look(chosen);
            let plain = shown_in(&render_state, &mut view, Vec::new());
            let marked = shown_in(&render_state, &mut view, highlight.clone());
            let changed = plain
                .as_chunks::<4>()
                .0
                .iter()
                .zip(marked.as_chunks::<4>().0)
                .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 24))
                .count();
            eprintln!("{kind:?}: the highlight changes {changed} px");
            assert!(changed > 300, "{kind:?}: {changed}");

            let png = view.render_png(&render_state).unwrap();
            let image = image::load_from_memory(&png).unwrap().to_rgba8();
            let (w, h) = image.dimensions();
            assert_eq!((w, h), (960, 720), "{kind:?}: twice the screen");
            for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
                assert_eq!(image.get_pixel(x, y).0[3], 0, "{kind:?}: corner {x} {y}");
            }
            // Frosted glass is translucent: the model counts where it is a quarter opaque.
            let drawn = image.pixels().filter(|p| p.0[3] >= 64).count();
            let clear = image.pixels().filter(|p| p.0[3] == 0).count();
            eprintln!("{kind:?}: PNG {drawn} drawn px, {clear} clear px");
            assert!(drawn > 2_000, "{kind:?}: the model is drawn ({drawn})");
            assert!(
                clear > (w * h) as usize / 2,
                "{kind:?}: no background ({clear})"
            );

            let points = view.shown_points().unwrap();
            let copied = Look3d {
                look: chosen,
                ..Look3d::of_view(
                    Style3d::BallAndStick,
                    chosen.kind.designed_outline(),
                    Some(view.camera_state()),
                    [points.x, points.y],
                )
            };
            let picture = Viewport3d::render_picture(&render_state, &model, &copied).unwrap();
            let alpha = |x: u32, y: u32| picture.rgba[((y * picture.width + x) * 4 + 3) as usize];
            assert_eq!(alpha(0, 0), 0, "{kind:?}: the copy has no background");
            assert_eq!(alpha(picture.width - 1, picture.height - 1), 0, "{kind:?}");
            let drawn = picture
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] >= 64);
            assert!(drawn.count() > 500, "{kind:?}: the copy shows the model");
        }
        view.free(&render_state);
    }

    /// A background colour none of the looks has, to pick.
    const PICKED: [u8; 3] = [0x30, 0x90, 0x60];

    /// Every look with the options [`every_look_draws_the_overlays_and_exports_without_a_background`]
    /// uses.
    fn every_look() -> impl Iterator<Item = ViewLook> {
        LookKind::ALL.into_iter().map(|kind| ViewLook {
            kind,
            rings: RingStyle::Plate,
            palette: SchematicColors::Nordic,
            sketch: SketchMedium::Crosshatch,
        })
    }

    /// `view` in `look` on `background` (the look's own with `None`, as the 3D view gives it)
    /// with its 輪郭線 checkbox `outline`, drawn on screen as the last of three frames (the looks that
    /// refine a frame have then refined it).
    fn shown_as(
        render_state: &egui_wgpu::RenderState,
        view: &mut Viewport3d,
        look: ViewLook,
        background: Option<[u8; 3]>,
        outline: bool,
    ) -> Vec<u8> {
        view.set_look(look);
        view.set_outline(outline);
        let ground = look.screen_background(background);
        view.set_background(
            super::super::background::color(ground),
            background.is_some(),
        );
        let mut rgba = Vec::new();
        for _ in 0..3 {
            rgba = shown_in(render_state, view, Vec::new());
        }
        rgba
    }

    /// How many pixels of two pictures of one size differ by more than a little.
    fn differing(a: &[u8], b: &[u8]) -> usize {
        a.as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .filter(|(p, q)| p.iter().zip(*q).any(|(x, y)| x.abs_diff(*y) > 8))
            .count()
    }

    /// The pixel at (`x`, `y`) of the 480 × 360 view.
    fn pixel(rgba: &[u8], x: usize, y: usize) -> [u8; 3] {
        let i = (y * 480 + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    }

    /// Every look shows a picked background on screen, flat in the corners, around the model
    /// (drawn as before); without one it shows its own, exactly as a view never given one does
    /// (with every choice of lines tried in between).
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn every_look_shows_a_picked_background_and_otherwise_its_own() {
        let Some(render_state) = headless_render_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let model = crate::ole_server::model3d::tests::ethanol();
        for look in every_look() {
            let kind = look.kind;
            // A view as the look always drew it, with its lines as designed.
            let designed = kind.designed_outline();
            let mut fresh = Viewport3d::new();
            fresh.sync(Some(&model));
            let before = shown_as(&render_state, &mut fresh, look, None, designed);
            fresh.free(&render_state);

            let mut view = Viewport3d::new();
            view.sync(Some(&model));
            let picked = shown_as(&render_state, &mut view, look, Some(PICKED), designed);
            let corners = [(1, 1), (478, 1), (1, 358), (478, 358)];
            for (x, y) in corners {
                let p = pixel(&picked, x, y);
                let off = p.iter().zip(PICKED).map(|(a, b)| a.abs_diff(b)).max();
                eprintln!("{kind:?}: picked corner {x} {y} {p:?}");
                assert!(off <= Some(6), "{kind:?}: corner {x} {y} is {p:?}");
            }
            let changed = differing(&before, &picked);
            eprintln!("{kind:?}: the picked background changes {changed} px");
            assert!(changed > 480 * 360 / 2, "{kind:?}: {changed}");
            // The model is still there, on it.
            let model_px = picked
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[..3].iter().zip(PICKED).any(|(a, b)| a.abs_diff(b) > 30))
                .count();
            assert!(model_px > 2_000, "{kind:?}: {model_px}");

            // The checkbox on and off, then back to the look's own background and lines.
            for outline in [true, false] {
                shown_as(&render_state, &mut view, look, Some(PICKED), outline);
                shown_as(&render_state, &mut view, look, None, outline);
            }
            let back = shown_as(&render_state, &mut view, look, None, designed);
            assert_eq!(
                differing(&before, &back),
                0,
                "{kind:?}: the look's own background and lines, as before"
            );
            let own = look.own_background();
            for (x, y) in corners {
                let p = pixel(&back, x, y);
                let off = p.iter().zip(own).map(|(a, b)| a.abs_diff(b)).max();
                eprintln!("{kind:?}: own corner {x} {y} {p:?}, the look's {own:?}");
                assert!(
                    off <= Some(16),
                    "{kind:?}: corner {x} {y} is {p:?}, not {own:?}"
                );
            }
            view.free(&render_state);
        }
    }

    /// The 輪郭線 checkbox in every look, on any background: on and off draw differently, each
    /// the lines [`ActiveRenderer::scaled_outline`] gives (the same lines as the list of the
    /// version before drew with on and off, see `look::tests`); the look's designed value
    /// draws exactly what on or off draws, whichever it is, and a fresh view of the look with
    /// it draws the same.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn every_look_draws_its_lines_on_or_off() {
        let Some(render_state) = headless_render_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let model = crate::ole_server::model3d::tests::ethanol();
        for look in every_look() {
            let kind = look.kind;
            let designed = kind.designed_outline();
            for background in [None, Some(PICKED)] {
                let mut view = Viewport3d::new();
                view.set_style(Style3d::Spheres);
                view.sync(Some(&model));
                let on = shown_as(&render_state, &mut view, look, background, true);
                let lines_on = view.renderer.outline();
                let off = shown_as(&render_state, &mut view, look, background, false);
                let lines_off = view.renderer.outline();
                assert_eq!(lines_on, view.renderer.scaled_outline(true, OUTLINE, 2.0));
                assert_eq!(lines_off, view.renderer.scaled_outline(false, OUTLINE, 2.0));
                let as_designed = shown_as(&render_state, &mut view, look, background, designed);
                let mut fresh = Viewport3d::new();
                fresh.set_style(Style3d::Spheres);
                fresh.sync(Some(&model));
                let fresh_designed =
                    shown_as(&render_state, &mut fresh, look, background, designed);
                let on_off = differing(&on, &off);
                eprintln!("{kind:?} on {background:?}: on/off {on_off} px");
                assert!(on_off > 100, "{kind:?} {background:?}: {on_off}");
                let same = if designed { &on } else { &off };
                assert_eq!(differing(&as_designed, same), 0, "{kind:?} {background:?}");
                assert_eq!(
                    differing(&fresh_designed, same),
                    0,
                    "{kind:?} {background:?}"
                );
                fresh.free(&render_state);
                view.free(&render_state);
            }
        }
    }

    /// Whatever the look, the background picked and the lines, the PNG export and the copy's
    /// picture have no background: transparent corners around an opaque model.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn exports_stay_transparent_with_any_background_and_lines() {
        let Some(render_state) = headless_render_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let model = crate::ole_server::model3d::tests::ethanol();
        for look in every_look() {
            let kind = look.kind;
            let mut view = Viewport3d::new();
            view.sync(Some(&model));
            for background in [None, Some(PICKED), Some([255; 3]), Some([0; 3])] {
                for outline in [false, true] {
                    shown_as(&render_state, &mut view, look, background, outline);
                    let what = format!("{kind:?} on {background:?}, {outline:?}");
                    let png = view.render_png(&render_state).unwrap();
                    let image = image::load_from_memory(&png).unwrap().to_rgba8();
                    let (w, h) = image.dimensions();
                    for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
                        assert_eq!(image.get_pixel(x, y).0[3], 0, "{what}: corner {x} {y}");
                    }
                    let drawn = image.pixels().filter(|p| p.0[3] >= 64).count();
                    let clear = image.pixels().filter(|p| p.0[3] == 0).count();
                    assert!(drawn > 2_000, "{what}: the model is drawn ({drawn})");
                    assert!(
                        clear > (w * h) as usize / 2,
                        "{what}: no background ({clear})"
                    );

                    let points = view.shown_points().unwrap();
                    let copied = Look3d {
                        look,
                        light_background: background == Some([255; 3]),
                        ..Look3d::of_view(
                            Style3d::BallAndStick,
                            outline,
                            Some(view.camera_state()),
                            [points.x, points.y],
                        )
                    };
                    let picture =
                        Viewport3d::render_picture(&render_state, &model, &copied).unwrap();
                    let alpha =
                        |x: u32, y: u32| picture.rgba[((y * picture.width + x) * 4 + 3) as usize];
                    assert_eq!(alpha(0, 0), 0, "{what}: the copy has no background");
                    assert_eq!(alpha(picture.width - 1, picture.height - 1), 0, "{what}");
                }
            }
            // The screen shows the picked background again after the exports.
            let shown = shown_as(
                &render_state,
                &mut view,
                look,
                Some(PICKED),
                kind.designed_outline(),
            );
            let corner = pixel(&shown, 1, 1);
            assert!(
                corner.iter().zip(PICKED).all(|(a, b)| a.abs_diff(b) <= 6),
                "{kind:?}: {corner:?}"
            );
            view.free(&render_state);
        }
    }

    /// Ethanol's first three atoms (its heavy atoms) as one segment, set by `set`.
    fn heavy_segment(model: &Model3d, set: impl FnOnce(&mut crate::three_d::Segment)) -> Segments {
        let (mut segments, id) = Segments::default()
            .with_new(&[0, 1, 2], model.atoms.len())
            .unwrap();
        set(segments.segment_mut(id).unwrap());
        segments
    }

    /// A segment's settings reach the viewer as its atoms' colours, radii, visibility and
    /// styles, and nothing else changes: without segments, or with one that follows the view,
    /// every atom is as it was. Segments of another model are not applied.
    #[test]
    fn segments_set_their_atoms_colours_sizes_visibility_and_styles() {
        let model = crate::ole_server::model3d::tests::ethanol();
        let mut view = Viewport3d::new();
        view.sync(Some(&model));
        let state = |v: &Viewport3d| {
            (
                v.viewer.atom_colors.clone(),
                v.viewer.atom_radii.clone(),
                v.viewer.visible_atoms().map(<[bool]>::to_vec),
                v.atom_styles().map(<[AtomStyle]>::to_vec),
            )
        };
        let before = state(&view);
        assert_eq!((before.2.clone(), before.3.clone()), (None, None));
        view.set_segments(&Segments::default());
        assert_eq!(state(&view), before);
        view.set_segments(&heavy_segment(&model, |_| {}));
        assert_eq!(state(&view), before, "a new segment changes nothing");

        let red = [220, 20, 20];
        view.set_segments(&heavy_segment(&model, |s| {
            s.color = SegmentColor::Uniform;
            s.rgb = red;
            s.scale = 2.0;
        }));
        let (colors, radii, _, styles) = state(&view);
        let (colors, radii) = (colors.unwrap(), radii.unwrap());
        let (old_colors, old_radii) = (before.0.clone().unwrap(), before.1.clone().unwrap());
        assert_eq!(colors[0], [220.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0]);
        assert_eq!(colors[3..], old_colors[3..], "the other atoms as they were");
        assert_eq!(radii[0], old_radii[0] * 2.0);
        assert_eq!(radii[3..], old_radii[3..]);
        assert!(styles.is_none(), "drawn in the view's style, opaque");

        view.set_segments(&heavy_segment(&model, |s| s.visible = false));
        let visible = view.viewer.visible_atoms().unwrap().to_vec();
        assert_eq!(visible[..3], [false; 3]);
        assert!(visible[3..].iter().all(|v| *v));

        view.set_segments(&heavy_segment(&model, |s| {
            s.style = SegmentStyle::Spheres;
            s.opacity = 0.5;
        }));
        let styles = view.atom_styles().unwrap().to_vec();
        assert_eq!(styles[0], AtomStyle::new(AtomMode::Spheres, 0.5));
        assert_eq!(styles[5], AtomStyle::opaque(AtomMode::BallStick));
        let radii = view.viewer.atom_radii.clone().unwrap();
        assert_eq!(
            radii[0],
            vdw_radius(&model.atoms[0].element),
            "a sphere's radius"
        );
        assert_eq!(radii[5], old_radii[5]);
        // The view's style changes the atoms that follow it.
        view.set_style(Style3d::Wireframe);
        assert_eq!(
            view.atom_styles().unwrap()[5],
            AtomStyle::opaque(AtomMode::Wireframe)
        );
        assert_eq!(view.atom_styles().unwrap()[0].mode, AtomMode::Spheres);
        view.set_style(Style3d::BallAndStick);

        // Another model: the segments do not fit it, and it is drawn as the view draws it.
        let acetate = crate::three_d::model_from_molfile(
            include_str!("../../tests/data/optimize/sodium_acetate_mmff94.mol"),
            crate::three_d::ForceField::Mmff94,
        );
        view.sync(Some(&acetate));
        assert!(view.viewer.visible_atoms().is_none());
        assert!(view.atom_styles().is_none());
        // And back.
        view.sync(Some(&model));
        assert_eq!(view.atom_styles().unwrap()[0].opacity, 0.5);
        view.set_segments(&Segments::default());
        assert_eq!(state(&view), before);
    }

    /// In every look a segment drawn its own way (as spheres, half clear, or hidden) changes
    /// the picture, while one that follows the view draws it pixel for pixel as a model without
    /// segments; a picture drawn from a look with segments draws them too.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn every_look_draws_a_segment_its_own_way() {
        let Some(render_state) = headless_render_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let model = crate::ole_server::model3d::tests::ethanol();
        let styled = [
            (
                "spheres",
                heavy_segment(&model, |s| s.style = SegmentStyle::Spheres),
            ),
            (
                "wireframe",
                heavy_segment(&model, |s| s.style = SegmentStyle::Wireframe),
            ),
            ("translucent", heavy_segment(&model, |s| s.opacity = 0.3)),
            ("hidden", heavy_segment(&model, |s| s.visible = false)),
            (
                "coloured",
                heavy_segment(&model, |s| {
                    s.color = SegmentColor::Uniform;
                    s.rgb = [30, 200, 60];
                }),
            ),
        ];
        for look in every_look() {
            let kind = look.kind;
            let mut view = Viewport3d::new();
            view.sync(Some(&model));
            let plain = shown_as(&render_state, &mut view, look, None, false);
            view.set_segments(&heavy_segment(&model, |_| {}));
            let following = shown_as(&render_state, &mut view, look, None, false);
            assert_eq!(differing(&plain, &following), 0, "{kind:?}");
            for (name, segments) in &styled {
                view.set_segments(segments);
                let drawn = shown_as(&render_state, &mut view, look, None, false);
                let changed = differing(&plain, &drawn);
                eprintln!("{kind:?} {name}: {changed} px");
                assert!(changed > 50, "{kind:?} {name}: {changed}");
            }
            view.set_segments(&Segments::default());
            let back = shown_as(&render_state, &mut view, look, None, false);
            assert_eq!(differing(&plain, &back), 0, "{kind:?}");
            view.free(&render_state);

            let picture = |segments: Segments| {
                let look = Look3d {
                    look,
                    segments,
                    ..Look3d::of_view(Style3d::BallAndStick, false, None, [240.0, 180.0])
                };
                Viewport3d::render_picture(&render_state, &model, &look)
                    .unwrap()
                    .rgba
            };
            let plain = picture(Segments::default());
            assert_eq!(
                differing(&plain, &picture(heavy_segment(&model, |_| {}))),
                0
            );
            let spheres = picture(styled[0].1.clone());
            assert!(differing(&plain, &spheres) > 50, "{kind:?} picture");
        }
    }
    /// An assembly's molecules are drawn with their monomer's segments on the GPU, in every
    /// look, by molecule as by element: a segment drawn its own way changes every copy, one
    /// that follows the view changes nothing.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn every_look_draws_an_assemblys_segments() {
        use crate::assembly::{AssemblyState, Component, Design, Step};
        use crate::ui::assembly::{ColorMode, atom_paints};
        let Some(render_state) = headless_render_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let model = crate::ole_server::model3d::tests::ethanol();
        let built = |segments: Segments| {
            let mut state = AssemblyState::with_design(Design {
                components: vec![Component {
                    segments,
                    ..Component::from_model("ethanol", &model)
                }],
                steps: vec![Step::new_ring()],
                ..Default::default()
            });
            state.built().unwrap()
        };
        let plain = built(Segments::default());
        let following = built(heavy_segment(&model, |_| {}));
        let hidden = built(heavy_segment(&model, |s| s.visible = false));
        let spheres = built(heavy_segment(&model, |s| s.style = SegmentStyle::Spheres));
        for look in every_look() {
            for mode in [ColorMode::Element, ColorMode::Molecule] {
                let mut view = Viewport3d::new();
                let mut draw = |source: u64, built: &crate::assembly::Built| {
                    view.sync_scene(
                        Some(Scene {
                            source,
                            revision: 1,
                            atoms: &built.atoms,
                            bonds: &built.bonds,
                            segments: &built.segments,
                        }),
                        mode as u64,
                        || atom_paints(built, mode),
                    );
                    // The same camera for every one: framed on the plain assembly.
                    shown_as(&render_state, &mut view, look, None, false)
                };
                let before = draw(1, &plain);
                let kind = look.kind;
                assert_eq!(differing(&before, &draw(2, &following)), 0, "{kind:?}");
                for (name, source, assembly) in [("hidden", 3, &hidden), ("spheres", 4, &spheres)] {
                    let changed = differing(&before, &draw(source, assembly));
                    eprintln!("{kind:?} {mode:?} {name}: {changed} px");
                    assert!(changed > 50, "{kind:?} {mode:?} {name}: {changed}");
                }
                view.free(&render_state);
            }
        }
    }
}
