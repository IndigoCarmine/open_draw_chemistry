//! The 3D view's looks: which of moleucle_3dview_rs's renderers draws the model, with which of
//! its presets, and the atom colours each one takes.
//!
//! [`LookKind::Standard`] is the fast interactive `OffscreenRenderer`, the default; the others
//! are opt-in: the presentation renderer's six looks, the abstract schematic and the hand-drawn
//! sketch. They have their own pipelines and targets, so the standard renderer's speed does not
//! depend on them. [`ActiveRenderer`] holds whichever is chosen and implements
//! [`MoleculeRenderer`] by delegating to it (a `match`, no virtual call on the render path).

use eframe::egui_wgpu;
use egui::TextureId;
use lin_alg::f32::Vec3;
use moleucle_3dview_rs::look::{self, Look, Theme};
use moleucle_3dview_rs::presentation::Quality;
use moleucle_3dview_rs::schematic::{PalettePreset, RingMode, UnitColoring};
use moleucle_3dview_rs::{
    AdditionalRender, MoleculeRenderer, OffscreenRenderer, Outline, PresentationRenderer,
    PresentationStyle, RenderFrameState, RenderStyle, SchematicRenderer, SchematicStyle,
    SketchRenderer, SketchStyle,
};
use serde::{Deserialize, Serialize};

/// Which renderer and preset draws the view. Names saved by a later version that this one
/// does not know load as [`LookKind::Standard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LookKind {
    /// The presentation renderer's looks (see moleucle_3dview_rs's `look` module): white,
    /// matte, dark carbons, outlines.
    Paper,
    /// Black, slightly glossy, light carbons.
    Stage,
    /// Warm off-white, glazed balls, soft shadows.
    Porcelain,
    /// Charcoal, brushed-metal spheres.
    Titanium,
    /// Navy, translucent glass beads.
    FrostedGlass,
    /// White, flat fills and an ink line round every atom.
    Editorial,
    /// The abstract coarse-grained schematic: rings, chains and polar groups as capsules.
    Schematic,
    /// The hand-drawn renderer, in one of [`SketchMedium`]'s media.
    Sketch,
    /// The interactive renderer, on the background the user picked. Last, as serde requires
    /// of the catch-all.
    #[default]
    #[serde(other)]
    Standard,
}

impl LookKind {
    /// In menu order.
    pub const ALL: [LookKind; 9] = [
        LookKind::Standard,
        LookKind::Paper,
        LookKind::Stage,
        LookKind::Porcelain,
        LookKind::Titanium,
        LookKind::FrostedGlass,
        LookKind::Editorial,
        LookKind::Schematic,
        LookKind::Sketch,
    ];

    pub fn label(self) -> &'static str {
        match self {
            LookKind::Standard => t!("three_d.look.standard"),
            LookKind::Paper => t!("three_d.look.paper"),
            LookKind::Stage => t!("three_d.look.stage"),
            LookKind::Porcelain => t!("three_d.look.porcelain"),
            LookKind::Titanium => t!("three_d.look.titanium"),
            LookKind::FrostedGlass => t!("three_d.look.frosted_glass"),
            LookKind::Editorial => t!("three_d.look.editorial"),
            LookKind::Schematic => t!("three_d.look.schematic"),
            LookKind::Sketch => t!("three_d.look.sketch"),
        }
    }

    /// The presentation renderer's preset of this look; `None` for the other renderers.
    pub fn presentation(self) -> Option<Look> {
        Some(match self {
            LookKind::Paper => Look::paper(),
            LookKind::Stage => Look::stage(),
            LookKind::Porcelain => Look::porcelain(),
            LookKind::Titanium => Look::titanium(),
            LookKind::FrostedGlass => Look::frosted_glass(),
            LookKind::Editorial => Look::editorial(),
            LookKind::Standard | LookKind::Schematic | LookKind::Sketch => return None,
        })
    }
}

/// How the schematic segments rings (moleucle_3dview_rs's `RingMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RingStyle {
    /// Each ring one closed stroke.
    Loop,
    /// Each ring a filled plate rimmed by its loop.
    Plate,
    /// Strokes of two ring bonds each. Last, as serde requires of the catch-all.
    #[default]
    #[serde(other)]
    Pairs,
}

impl RingStyle {
    pub const ALL: [RingStyle; 3] = [RingStyle::Pairs, RingStyle::Loop, RingStyle::Plate];

    pub fn label(self) -> &'static str {
        match self {
            RingStyle::Pairs => t!("three_d.look.rings_pairs"),
            RingStyle::Loop => t!("three_d.look.rings_loop"),
            RingStyle::Plate => t!("three_d.look.rings_plate"),
        }
    }

    fn mode(self) -> RingMode {
        match self {
            RingStyle::Pairs => RingMode::Pairs,
            RingStyle::Loop => RingMode::Loop,
            RingStyle::Plate => RingMode::Plate,
        }
    }
}

/// The schematic's colours and background (moleucle_3dview_rs's `PalettePreset`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SchematicColors {
    Dark,
    MutedBotanical,
    DeepOcean,
    Nordic,
    HighContrast,
    WarmGraphite,
    EditorialTeal,
    /// Off-white paper, the reference. Last, as serde requires of the catch-all.
    #[default]
    #[serde(other)]
    Light,
}

impl SchematicColors {
    pub const ALL: [SchematicColors; 8] = [
        SchematicColors::Light,
        SchematicColors::Dark,
        SchematicColors::MutedBotanical,
        SchematicColors::DeepOcean,
        SchematicColors::Nordic,
        SchematicColors::HighContrast,
        SchematicColors::WarmGraphite,
        SchematicColors::EditorialTeal,
    ];

    /// The light and dark palettes by a translated word; the six designs by their names,
    /// which are names (as a font's is) and stay as they are.
    pub fn label(self) -> &'static str {
        match self {
            SchematicColors::Light => t!("three_d.look.palette_light"),
            SchematicColors::Dark => t!("three_d.look.palette_dark"),
            other => other.preset().name(),
        }
    }

    fn preset(self) -> PalettePreset {
        match self {
            SchematicColors::Light => PalettePreset::Light,
            SchematicColors::Dark => PalettePreset::Dark,
            SchematicColors::MutedBotanical => PalettePreset::MutedBotanical,
            SchematicColors::DeepOcean => PalettePreset::DeepOcean,
            SchematicColors::Nordic => PalettePreset::Nordic,
            SchematicColors::HighContrast => PalettePreset::HighContrast,
            SchematicColors::WarmGraphite => PalettePreset::WarmGraphite,
            SchematicColors::EditorialTeal => PalettePreset::EditorialTeal,
        }
    }
}

/// The sketch renderer's medium (moleucle_3dview_rs's `SketchStyle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SketchMedium {
    ColoredPencil,
    /// Technical pen stippling.
    Stipple,
    Crosshatch,
    /// Alcohol marker.
    Marker,
    /// Graphite pencil. Last, as serde requires of the catch-all.
    #[default]
    #[serde(other)]
    Graphite,
}

impl SketchMedium {
    pub const ALL: [SketchMedium; 5] = [
        SketchMedium::Graphite,
        SketchMedium::ColoredPencil,
        SketchMedium::Stipple,
        SketchMedium::Crosshatch,
        SketchMedium::Marker,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SketchMedium::Graphite => t!("three_d.look.sketch_graphite"),
            SketchMedium::ColoredPencil => t!("three_d.look.sketch_colored_pencil"),
            SketchMedium::Stipple => t!("three_d.look.sketch_stipple"),
            SketchMedium::Crosshatch => t!("three_d.look.sketch_crosshatch"),
            SketchMedium::Marker => t!("three_d.look.sketch_marker"),
        }
    }

    fn style(self) -> SketchStyle {
        match self {
            SketchMedium::Graphite => SketchStyle::GraphitePencil,
            SketchMedium::ColoredPencil => SketchStyle::ColoredPencil,
            SketchMedium::Stipple => SketchStyle::TechnicalPen,
            SketchMedium::Crosshatch => SketchStyle::CrosshatchInk,
            SketchMedium::Marker => SketchStyle::AlcoholMarker,
        }
    }
}

/// The look chosen for a view: its kind, and the schematic's and the sketch's options (kept
/// while another kind is shown, so they come back with it). Settings saved before looks
/// existed have none and load as the standard renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewLook {
    pub kind: LookKind,
    pub rings: RingStyle,
    pub palette: SchematicColors,
    pub sketch: SketchMedium,
}

/// The library sketch renderer's paper tone (sRGB), which it draws under the drawing on screen.
const SKETCH_PAPER: [u8; 3] = [0xFB, 0xF9, 0xF2];

impl ViewLook {
    /// The standard renderer.
    pub const STANDARD: ViewLook = ViewLook {
        kind: LookKind::Standard,
        rings: RingStyle::Pairs,
        palette: SchematicColors::Light,
        sketch: SketchMedium::Graphite,
    };

    /// The background the view shows on screen: the one the user picked (`user`) in the
    /// standard look; the look's own in the others, which are designed with it. Text and
    /// marks drawn over the view take their colours from this.
    pub fn screen_background(self, user: [u8; 3]) -> [u8; 3] {
        let to_u8 = |c: [f32; 3]| c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        match self.kind {
            LookKind::Standard => user,
            LookKind::Schematic => self
                .palette
                .preset()
                .palette()
                .background
                .map_or(user, to_u8),
            LookKind::Sketch => SKETCH_PAPER,
            kind => {
                let look = kind.presentation().expect("a presentation look");
                let [r, g, b, _] = look.background;
                to_u8([r, g, b])
            }
        }
    }

    /// Whether the view's 輪郭線 setting means something in this look with `style`: the
    /// standard renderer rims the atoms (none in wireframe), the schematic its capsules. The
    /// presentation and sketch looks draw their own lines.
    pub fn takes_outline(self, wireframe: bool) -> bool {
        match self.kind {
            LookKind::Standard => !wireframe,
            LookKind::Schematic => true,
            _ => false,
        }
    }

    /// The schematic's style: the palette and ring mode chosen, unit colouring by the frame's
    /// per-atom colours when `units`, and its halo `scale` times the screen's.
    fn schematic_style(self, units: bool, scale: f32) -> SchematicStyle {
        let mut style = SchematicStyle::with_preset(self.palette.preset());
        style.skeleton.ring_mode = self.rings.mode();
        style.unit_coloring = if units {
            UnitColoring::AtomColors
        } else {
            UnitColoring::Off
        };
        style.halo_px *= scale;
        style
    }
}

/// What an atom is coloured by: its element, or the unit (a molecule or a monomer of an
/// assembly) it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    Element,
    Unit(usize),
}

/// The colour theme for the standard renderer's atoms on `background` (straight RGB): the
/// light background's palette (dark carbons) on a light one, the dark one's (light carbons)
/// otherwise.
pub fn theme_for(background: egui::Color32) -> Theme {
    if crate::theme::is_light_ground(background) {
        Theme::Paper
    } else {
        Theme::Stage
    }
}

/// The renderer drawing the view, whichever look is chosen. Each is boxed: they differ
/// widely in size, and the box is one pointer away on the few calls a frame makes.
pub enum ActiveRenderer {
    Standard(Box<OffscreenRenderer>),
    Presentation(Box<PresentationRenderer>),
    Schematic(Box<SchematicRenderer>),
    Sketch(Box<SketchRenderer>),
}

/// `$body` with `$r` bound to the active renderer, whichever it is.
macro_rules! each {
    ($self:expr, $r:ident => $body:expr) => {
        match $self {
            ActiveRenderer::Standard($r) => $body,
            ActiveRenderer::Presentation($r) => $body,
            ActiveRenderer::Schematic($r) => $body,
            ActiveRenderer::Sketch($r) => $body,
        }
    };
}

/// The colours of the frame's atoms for the per-atom `paints` (as [`Paint`]): `None` leaves
/// the renderer to its own colours.
pub type AtomColors = Option<Vec<[f32; 4]>>;

impl ActiveRenderer {
    /// A renderer for `look` (no overlays yet: the viewport adds its own).
    pub fn new(look: ViewLook) -> Self {
        match look.kind {
            LookKind::Standard => ActiveRenderer::Standard(Box::new(OffscreenRenderer::new())),
            LookKind::Schematic => ActiveRenderer::Schematic(Box::new(
                SchematicRenderer::with_style(look.schematic_style(false, 1.0)),
            )),
            LookKind::Sketch => {
                ActiveRenderer::Sketch(Box::new(SketchRenderer::with_style(look.sketch.style())))
            }
            kind => {
                let look = kind.presentation().expect("a presentation look");
                ActiveRenderer::Presentation(Box::new(PresentationRenderer::with_look(look)))
            }
        }
    }

    /// Whether this renderer can show `look` by changing its settings ([`Self::configure`])
    /// rather than being replaced.
    pub fn draws(&self, look: ViewLook) -> bool {
        matches!(
            (self, look.kind),
            (ActiveRenderer::Standard(_), LookKind::Standard)
                | (ActiveRenderer::Schematic(_), LookKind::Schematic)
                | (ActiveRenderer::Sketch(_), LookKind::Sketch)
        ) || matches!(self, ActiveRenderer::Presentation(_)) && look.kind.presentation().is_some()
    }

    /// Bring the renderer's settings to `look` (one it [`Self::draws`]), with `units` saying
    /// whether the atoms are coloured by unit and `scale` the pixels of the target a point of
    /// the screen spans (the schematic's halo is in pixels).
    pub fn configure(&mut self, look: ViewLook, units: bool, scale: f32) {
        match self {
            ActiveRenderer::Standard(_) => {}
            ActiveRenderer::Presentation(r) => {
                if let Some(preset) = look.kind.presentation()
                    && r.look().name != preset.name
                {
                    r.set_look(preset);
                }
            }
            ActiveRenderer::Schematic(r) => r.set_style(look.schematic_style(units, scale)),
            ActiveRenderer::Sketch(r) => r.set_style(look.sketch.style()),
        }
    }

    /// The renderer's own lines at `scale` pixels of its target a point: the standard rim
    /// `rim` (in points) for the standard renderer; the same width in the palette's ink for
    /// the schematic's capsules; the presentation look's ink lines; the sketch medium's
    /// outline, which carries the sketch's pixel scale.
    pub fn scaled_outline(&self, rim: Option<Outline>, scale: f32) -> Option<Outline> {
        let scaled = |o: Outline| Outline {
            width_px: o.width_px * scale,
            ..o
        };
        match self {
            ActiveRenderer::Standard(_) => rim.map(scaled),
            ActiveRenderer::Schematic(r) => rim.map(|o| {
                scaled(Outline {
                    color: r.style().palette.ink,
                    ..o
                })
            }),
            ActiveRenderer::Presentation(r) => {
                // The preset's line, whatever an earlier scale made of it.
                let preset = LookKind::ALL
                    .into_iter()
                    .filter_map(LookKind::presentation)
                    .find(|l| l.name == r.look().name)?;
                let line = preset.silhouette;
                (line.width_px > 0.0).then(|| {
                    scaled(Outline {
                        width_px: line.width_px,
                        color: line.color,
                    })
                })
            }
            ActiveRenderer::Sketch(r) => Some(scaled(Outline {
                width_px: r.style().base_outline_px(),
                color: r.style().outline_color(),
            })),
        }
    }

    /// Whether the renderer supersamples on its own (an export then draws at the picture's
    /// size, not larger).
    pub fn supersamples_itself(&self) -> bool {
        matches!(
            self,
            ActiveRenderer::Presentation(_) | ActiveRenderer::Schematic(_)
        )
    }

    /// Whether the renderer sizes the atoms by its own presets from the van der Waals radius
    /// (the frame then carries no radii: the presentation renderer would shrink the shrunk
    /// ball-and-stick radii again).
    pub fn sizes_atoms_itself(&self) -> bool {
        matches!(self, ActiveRenderer::Presentation(_))
    }

    /// Full quality and no draft, for a picture; `false` back to the interactive frames.
    pub fn set_exporting(&mut self, exporting: bool) {
        if let ActiveRenderer::Presentation(r) = self {
            r.set_quality(if exporting {
                Quality::Full
            } else {
                Quality::Auto
            });
        }
        // The sketch draws exports on a transparent ground without paper and never as a
        // draft while locked; the others ignore it.
        MoleculeRenderer::set_lod_locked(self, exporting);
    }

    /// The per-atom colours for atoms of `elements` painted by `paints`, on the standard
    /// renderer's `theme`:
    ///
    /// - standard: the theme's element colours, or its unit colours with heteroatoms keeping
    ///   their element's (moleucle_3dview_rs's `unit_atom_color`);
    /// - presentation: the same from the look's own palette;
    /// - schematic and sketch: their own palettes by element (`None`); by unit, the plain unit
    ///   colour of every atom, which they apply as units themselves.
    pub fn atom_colors(&self, theme: Theme, elements: &[&str], paints: &[Paint]) -> AtomColors {
        let paint = |i: usize| paints.get(i).copied().unwrap_or(Paint::Element);
        let units = paints.iter().any(|p| matches!(p, Paint::Unit(_)));
        let each = |f: &dyn Fn(&str, Paint) -> [f32; 4]| {
            Some(
                elements
                    .iter()
                    .enumerate()
                    .map(|(i, e)| f(e, paint(i)))
                    .collect(),
            )
        };
        match self {
            ActiveRenderer::Standard(_) => each(&|element, paint| match paint {
                Paint::Element => look::element_color(theme, element),
                Paint::Unit(u) => look::unit_atom_color(theme, u, element),
            }),
            ActiveRenderer::Presentation(r) => {
                let look = r.look();
                each(&|element, paint| match paint {
                    Paint::Element => look.element_color(element),
                    Paint::Unit(u) => look.unit_atom_color(u, element),
                })
            }
            ActiveRenderer::Schematic(r) if units => {
                let theme = match r.style().palette.theme {
                    moleucle_3dview_rs::schematic::Theme::Light => Theme::Paper,
                    moleucle_3dview_rs::schematic::Theme::Dark => Theme::Stage,
                };
                each(&|_, paint| match paint {
                    Paint::Unit(u) => look::unit_color(theme, u),
                    Paint::Element => look::unit_color(theme, 0),
                })
            }
            ActiveRenderer::Sketch(_) if units => each(&|_, paint| match paint {
                Paint::Unit(u) => look::unit_color(Theme::Paper, u),
                Paint::Element => look::unit_color(Theme::Paper, 0),
            }),
            ActiveRenderer::Schematic(_) | ActiveRenderer::Sketch(_) => None,
        }
    }

    /// For the schematic only: [`SchematicRenderer::export_image`], a transparent picture in
    /// straight alpha.
    pub fn export_straight(
        &mut self,
        render_state: &egui_wgpu::RenderState,
        frame: &RenderFrameState<'_>,
        width: u32,
        height: u32,
    ) -> Option<Result<Vec<u8>, String>> {
        match self {
            ActiveRenderer::Schematic(r) => Some(
                r.export_image(render_state, frame, width, height)
                    .map(|image| image.rgba),
            ),
            _ => None,
        }
    }
}

// Every call names the trait: the standard renderer's inherent mesh/LOD accessors are
// deprecated, and its trait methods are the ones to use.
impl MoleculeRenderer for ActiveRenderer {
    fn ensure_resources(
        &mut self,
        render_state: &egui_wgpu::RenderState,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        each!(self, r => MoleculeRenderer::ensure_resources(&mut **r, render_state, width, height))
    }

    fn render_frame_with_state(
        &mut self,
        render_state: &egui_wgpu::RenderState,
        frame: &RenderFrameState<'_>,
    ) -> Result<(), String> {
        each!(self, r => MoleculeRenderer::render_frame_with_state(&mut **r, render_state, frame))
    }

    fn texture_id(&self) -> Option<TextureId> {
        each!(self, r => MoleculeRenderer::texture_id(&**r))
    }

    fn size(&self) -> (u32, u32) {
        each!(self, r => MoleculeRenderer::size(&**r))
    }

    fn read_rgba(&self, render_state: &egui_wgpu::RenderState) -> Result<Vec<u8>, String> {
        each!(self, r => MoleculeRenderer::read_rgba(&**r, render_state))
    }

    fn free_egui_texture(&mut self, render_state: &egui_wgpu::RenderState) {
        each!(self, r => MoleculeRenderer::free_egui_texture(&mut **r, render_state))
    }

    fn render_style(&self) -> RenderStyle {
        each!(self, r => MoleculeRenderer::render_style(&**r))
    }

    /// The presentation renderer takes the style as its own preset: spheres for `Circles`
    /// (its trait mapping would draw ball-and-stick), licorice for wireframe.
    fn set_render_style(&mut self, render_style: RenderStyle) {
        match self {
            ActiveRenderer::Presentation(r) => r.set_style(match render_style {
                RenderStyle::BallStick => PresentationStyle::BallAndStick,
                RenderStyle::Wireframe => PresentationStyle::Licorice,
                _ => PresentationStyle::Spheres,
            }),
            _ => each!(self, r => MoleculeRenderer::set_render_style(&mut **r, render_style)),
        }
    }

    fn add_additional_render(&mut self, render: Box<dyn AdditionalRender>) {
        each!(self, r => MoleculeRenderer::add_additional_render(&mut **r, render))
    }

    fn mesh_resolution(&self) -> usize {
        each!(self, r => MoleculeRenderer::mesh_resolution(&**r))
    }

    fn set_lod_locked(&mut self, locked: bool) {
        each!(self, r => MoleculeRenderer::set_lod_locked(&mut **r, locked))
    }

    fn is_low_mode(&self) -> bool {
        each!(self, r => MoleculeRenderer::is_low_mode(&**r))
    }

    fn outline(&self) -> Option<Outline> {
        each!(self, r => MoleculeRenderer::outline(&**r))
    }

    fn set_outline(&mut self, outline: Option<Outline>) {
        each!(self, r => MoleculeRenderer::set_outline(&mut **r, outline))
    }

    fn wants_refinement(&self) -> bool {
        each!(self, r => MoleculeRenderer::wants_refinement(&**r))
    }

    fn overlay_bounding_sphere(&self) -> Option<(Vec3, f32)> {
        each!(self, r => MoleculeRenderer::overlay_bounding_sphere(&**r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Settings saved before looks existed (no `look`), or by a version with looks this one
    /// does not know, load as the standard renderer; known ones load as saved.
    #[test]
    fn saved_looks_load_as_saved_and_unknown_ones_as_standard() {
        #[derive(Deserialize)]
        struct Saved {
            #[serde(default)]
            look: ViewLook,
        }
        let load = |json: &str| serde_json::from_str::<Saved>(json).unwrap().look;
        assert_eq!(load("{}"), ViewLook::STANDARD);
        assert_eq!(ViewLook::default(), ViewLook::STANDARD);
        assert_eq!(
            load(r#"{"look": {"kind": "Holographic"}}"#).kind,
            LookKind::Standard
        );
        let look = load(
            r#"{"look": {"kind": "Schematic", "rings": "Plate", "palette": "DeepOcean",
                "sketch": "Stipple"}}"#,
        );
        assert_eq!(
            look,
            ViewLook {
                kind: LookKind::Schematic,
                rings: RingStyle::Plate,
                palette: SchematicColors::DeepOcean,
                sketch: SketchMedium::Stipple,
            }
        );
        // Options a later version adds load as the defaults.
        let look = load(
            r#"{"look": {"kind": "Sketch", "rings": "Spiral", "palette": "Neon",
                "sketch": "Charcoal"}}"#,
        );
        assert_eq!(look.kind, LookKind::Sketch);
        assert_eq!(
            (look.rings, look.palette, look.sketch),
            (
                RingStyle::Pairs,
                SchematicColors::Light,
                SketchMedium::Graphite
            )
        );
        for kind in LookKind::ALL {
            let look = ViewLook { kind, ..look };
            let text = serde_json::to_string(&look).unwrap();
            assert_eq!(
                serde_json::from_str::<ViewLook>(&text).unwrap(),
                look,
                "{text}"
            );
        }
    }

    /// Each look names its own renderer, and one renderer stays for the looks it can draw.
    #[test]
    fn each_look_has_its_renderer() {
        for kind in LookKind::ALL {
            let look = ViewLook {
                kind,
                ..ViewLook::STANDARD
            };
            let renderer = ActiveRenderer::new(look);
            assert!(renderer.draws(look), "{kind:?}");
            for other in LookKind::ALL {
                let same_renderer = (other.presentation().is_some()
                    && kind.presentation().is_some())
                    || other == kind;
                let other = ViewLook {
                    kind: other,
                    ..look
                };
                assert_eq!(renderer.draws(other), same_renderer, "{kind:?} {other:?}");
            }
            // Only the presentation and schematic supersample on their own.
            assert_eq!(
                renderer.supersamples_itself(),
                kind.presentation().is_some() || kind == LookKind::Schematic,
                "{kind:?}"
            );
        }
    }

    /// The standard renderer colours by the theme of the background (light carbons on a dark
    /// one, dark ones on a light one); by unit, a unit's carbons take its colour, hydrogens a
    /// lighter one and heteroatoms keep their element's. The presentation looks colour from
    /// their own palettes; the schematic and the sketch from theirs by element, and take plain
    /// unit colours by unit.
    #[test]
    fn atoms_are_coloured_from_the_look_s_palette() {
        let elements = ["C", "H", "O"];
        let by_element = [Paint::Element; 3];
        let by_unit = [Paint::Unit(2); 3];
        let standard = ActiveRenderer::new(ViewLook::STANDARD);
        for theme in [Theme::Paper, Theme::Stage] {
            let colors = standard.atom_colors(theme, &elements, &by_element).unwrap();
            for (c, e) in colors.iter().zip(elements) {
                assert_eq!(*c, look::element_color(theme, e));
            }
            let colors = standard.atom_colors(theme, &elements, &by_unit).unwrap();
            let unit = look::unit_color(theme, 2);
            assert_eq!(colors[0], unit, "carbon takes the unit's colour");
            assert_ne!(colors[1], unit, "hydrogen is a tint of it");
            assert!(
                colors[1][..3].iter().sum::<f32>() > unit[..3].iter().sum::<f32>(),
                "lighter"
            );
            assert_eq!(colors[2], look::element_color(theme, "O"), "oxygen stays");
        }
        // Light carbons on the dark background, dark ones on the light.
        let carbon = |theme| look::element_color(theme, "C")[..3].iter().sum::<f32>();
        assert!(carbon(Theme::Stage) > carbon(Theme::Paper));
        assert_eq!(theme_for(egui::Color32::WHITE), Theme::Paper);
        assert_eq!(
            theme_for(crate::ui::background::color(
                crate::theme::VIEWER_BACKGROUND
            )),
            Theme::Stage
        );

        let porcelain = ViewLook {
            kind: LookKind::Porcelain,
            ..ViewLook::STANDARD
        };
        let renderer = ActiveRenderer::new(porcelain);
        let colors = renderer
            .atom_colors(Theme::Stage, &elements, &by_element)
            .unwrap();
        assert_eq!(colors[0], Look::porcelain().element_color("C"));
        let colors = renderer
            .atom_colors(Theme::Stage, &elements, &by_unit)
            .unwrap();
        assert_eq!(colors[0], Look::porcelain().unit_atom_color(2, "C"));

        for kind in [LookKind::Schematic, LookKind::Sketch] {
            let renderer = ActiveRenderer::new(ViewLook {
                kind,
                ..ViewLook::STANDARD
            });
            assert_eq!(
                renderer.atom_colors(Theme::Stage, &elements, &by_element),
                None,
                "{kind:?}: its own palette"
            );
            let colors = renderer
                .atom_colors(Theme::Stage, &elements, &by_unit)
                .unwrap();
            assert!(colors.iter().all(|c| *c == colors[0]), "{kind:?}");
            assert_eq!(colors[0], look::unit_color(Theme::Paper, 2), "{kind:?}");
        }
    }

    /// On screen a look shows its own background; the standard one the user's.
    #[test]
    fn a_look_brings_its_background() {
        let user = [1, 2, 3];
        let with = |kind| ViewLook {
            kind,
            ..ViewLook::STANDARD
        };
        assert_eq!(with(LookKind::Standard).screen_background(user), user);
        assert_eq!(with(LookKind::Paper).screen_background(user), [255; 3]);
        assert_eq!(with(LookKind::Stage).screen_background(user), [0; 3]);
        let schematic = ViewLook {
            palette: SchematicColors::DeepOcean,
            ..with(LookKind::Schematic)
        };
        assert_eq!(schematic.screen_background(user), [0x10, 0x1C, 0x2D]);
        assert_eq!(with(LookKind::Sketch).screen_background(user), SKETCH_PAPER);
    }

    /// The rim is the standard renderer's and the schematic's (in its ink); the presentation
    /// looks and the sketch draw their own lines, all at the scale asked.
    #[test]
    fn lines_follow_the_look_and_the_scale() {
        let rim = Outline {
            width_px: 1.5,
            color: [0.05; 3],
        };
        let with = |kind| ViewLook {
            kind,
            ..ViewLook::STANDARD
        };
        let standard = ActiveRenderer::new(with(LookKind::Standard));
        assert_eq!(
            standard.scaled_outline(Some(rim), 2.0).unwrap().width_px,
            3.0
        );
        assert_eq!(standard.scaled_outline(None, 2.0), None);

        let schematic = ActiveRenderer::new(with(LookKind::Schematic));
        let line = schematic.scaled_outline(Some(rim), 2.0).unwrap();
        assert_eq!(line.width_px, 3.0);
        assert_eq!(line.color, SchematicStyle::default().palette.ink);
        assert_eq!(schematic.scaled_outline(None, 2.0), None);

        // Paper's ink line, whatever the app's rim, at twice its width.
        let mut paper = ActiveRenderer::new(with(LookKind::Paper));
        let line = paper.scaled_outline(None, 2.0).unwrap();
        assert_eq!(line.width_px, Look::paper().silhouette.width_px * 2.0);
        // Set and read again: the preset's width is the base, not the last scaled one.
        paper.set_outline(Some(line));
        assert_eq!(paper.scaled_outline(None, 2.0), Some(line));

        let sketch = ActiveRenderer::new(with(LookKind::Sketch));
        let line = sketch.scaled_outline(None, 4.0).unwrap();
        assert_eq!(
            line.width_px,
            SketchStyle::GraphitePencil.base_outline_px() * 4.0
        );
        assert!(with(LookKind::Standard).takes_outline(false));
        assert!(!with(LookKind::Standard).takes_outline(true));
        assert!(with(LookKind::Schematic).takes_outline(true));
        assert!(!with(LookKind::Sketch).takes_outline(false));
        assert!(!with(LookKind::Editorial).takes_outline(false));
    }

    /// Wireframe is the presentation renderer's licorice, spheres its space-filling spheres
    /// (its own mapping of `Circles` would draw ball-and-stick).
    #[test]
    fn the_presentation_renderer_draws_the_style_chosen() {
        let mut renderer = ActiveRenderer::new(ViewLook {
            kind: LookKind::Stage,
            ..ViewLook::STANDARD
        });
        let style = |r: &ActiveRenderer| match r {
            ActiveRenderer::Presentation(p) => p.style(),
            _ => unreachable!(),
        };
        for (render_style, expected) in [
            (RenderStyle::Circles, PresentationStyle::Spheres),
            (RenderStyle::BallStick, PresentationStyle::BallAndStick),
            (RenderStyle::Wireframe, PresentationStyle::Licorice),
        ] {
            renderer.set_render_style(render_style);
            assert_eq!(style(&renderer), expected);
        }
    }
}
