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
use moleucle_3dview_rs::sketch::SketchBackground;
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
    /// which are names (as a font's is) and stay as they are, without the number the library
    /// gives them ("01 Muted Botanical" is "Muted Botanical").
    pub fn label(self) -> &'static str {
        match self {
            SchematicColors::Light => t!("three_d.look.palette_light"),
            SchematicColors::Dark => t!("three_d.look.palette_dark"),
            other => without_number(other.preset().name()),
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

/// `name` without a leading number and the space after it ("01 Muted Botanical" →
/// "Muted Botanical"); as it is when it has none.
fn without_number(name: &str) -> &str {
    match name.split_once(' ') {
        Some((number, rest))
            if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) =>
        {
            rest
        }
        _ => name,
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

impl LookKind {
    /// Whether the look draws lines as it is designed: the presentation looks with an ink line
    /// of their own (paper, stage, editorial) and the sketch's pen; not the standard renderer,
    /// the schematic, or porcelain, titanium and frosted glass. A view's 輪郭線 checkbox starts
    /// so in each look ([`Outlines::designed`]).
    pub fn designed_outline(self) -> bool {
        match self {
            LookKind::Standard | LookKind::Schematic => false,
            LookKind::Sketch => true,
            kind => kind
                .presentation()
                .is_some_and(|look| look.silhouette.width_px > 0.0),
        }
    }
}

/// A view's 輪郭線 checkbox, remembered for each look apart, so picking a look shows it with
/// the lines last chosen for it — at first, as it is designed ([`LookKind::designed_outline`]).
/// On draws lines in any look, off none ([`ActiveRenderer::scaled_outline`]). Looks missing
/// from what was saved take their designed value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outlines {
    pub standard: bool,
    pub paper: bool,
    pub stage: bool,
    pub porcelain: bool,
    pub titanium: bool,
    pub frosted_glass: bool,
    pub editorial: bool,
    pub schematic: bool,
    pub sketch: bool,
}

impl Default for Outlines {
    fn default() -> Self {
        Self::designed()
    }
}

impl Outlines {
    /// Every look as it is designed.
    pub fn designed() -> Self {
        Self::from_fn(LookKind::designed_outline)
    }

    /// Each look's checkbox as `on` gives it.
    pub fn from_fn(on: impl Fn(LookKind) -> bool) -> Self {
        let mut outlines = Self {
            standard: false,
            paper: false,
            stage: false,
            porcelain: false,
            titanium: false,
            frosted_glass: false,
            editorial: false,
            schematic: false,
            sketch: false,
        };
        for kind in LookKind::ALL {
            *outlines.slot(kind) = on(kind);
        }
        outlines
    }

    /// The checkbox of `kind`.
    pub fn get(mut self, kind: LookKind) -> bool {
        *self.slot(kind)
    }

    /// Check or clear the checkbox of `kind`; the other looks' stay.
    pub fn set(&mut self, kind: LookKind, on: bool) {
        *self.slot(kind) = on;
    }

    fn slot(&mut self, kind: LookKind) -> &mut bool {
        match kind {
            LookKind::Standard => &mut self.standard,
            LookKind::Paper => &mut self.paper,
            LookKind::Stage => &mut self.stage,
            LookKind::Porcelain => &mut self.porcelain,
            LookKind::Titanium => &mut self.titanium,
            LookKind::FrostedGlass => &mut self.frosted_glass,
            LookKind::Editorial => &mut self.editorial,
            LookKind::Schematic => &mut self.schematic,
            LookKind::Sketch => &mut self.sketch,
        }
    }

    /// The checkboxes of settings saved by earlier versions, in a view that showed `kind`: the
    /// list of the version before (`mode`, saved as `outline_mode`), or else the checkbox of
    /// the versions before it (`checkbox`, saved as `outline`); `None` when neither was saved.
    /// Each look then draws what it drew ([`OutlineMode::outlines`]).
    pub fn saved(
        mode: Option<OutlineMode>,
        checkbox: Option<bool>,
        kind: LookKind,
    ) -> Option<Self> {
        mode.or_else(|| checkbox.map(|on| OutlineMode::from_checkbox(on, kind)))
            .map(OutlineMode::outlines)
    }
}

/// The 輪郭線 list of the version before the checkbox, one setting for every look: the look's
/// own lines, or lines on or off whatever the look. Read from what it saved (`outline_mode`),
/// and still written into embedded 3D objects (as on or off) for it. Names this version does
/// not know load as [`OutlineMode::LookDefault`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OutlineMode {
    /// Lines in every look: what the checkbox draws when on.
    On,
    /// No lines in any look: what the checkbox draws when off.
    Off,
    /// What the look draws by itself, which is what its checkbox draws as designed
    /// ([`LookKind::designed_outline`]). Last, as serde requires of the catch-all.
    #[default]
    #[serde(other)]
    LookDefault,
}

impl OutlineMode {
    /// The list's value that draws what the checkbox `on` draws.
    pub fn of(on: bool) -> Self {
        if on {
            OutlineMode::On
        } else {
            OutlineMode::Off
        }
    }

    /// The checkbox that draws what this value drew in `kind`.
    pub fn draws(self, kind: LookKind) -> bool {
        match self {
            OutlineMode::On => true,
            OutlineMode::Off => false,
            OutlineMode::LookDefault => kind.designed_outline(),
        }
    }

    /// The checkbox of each look that draws what this value drew in it.
    pub fn outlines(self) -> Outlines {
        Outlines::from_fn(|kind| self.draws(kind))
    }

    /// The value the list's version read the 輪郭線 checkbox of earlier versions (`on`, in a
    /// view of `kind`) as, so it drew what that box had drawn. The box rimmed the standard
    /// renderer's atoms and the schematic's capsules, and nothing else: the presentation looks
    /// and the sketch drew their own lines whatever it said. So off was the look's default
    /// everywhere, and on was [`OutlineMode::On`] — except in the presentation looks without
    /// lines of their own (porcelain, titanium, frosted glass), where on would have added a
    /// line they did not have: there it was the look's default too.
    pub fn from_checkbox(on: bool, kind: LookKind) -> Self {
        let lineless = kind
            .presentation()
            .is_some_and(|look| look.silhouette.width_px <= 0.0);
        if on && !lineless {
            OutlineMode::On
        } else {
            OutlineMode::LookDefault
        }
    }
}

/// For a field earlier versions saved as a plain `T` and this one only reads (`None` when it
/// is missing, with `#[serde(default)]`): RON writes an `Option` as `Some(..)`, so the plain
/// value would not read as one.
pub fn deserialize_saved<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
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

    /// The background the look is designed with: the dark default of the standard renderer,
    /// the schematic palette's, the sketch's paper, a presentation look's own.
    pub fn own_background(self) -> [u8; 3] {
        let to_u8 = |c: [f32; 3]| c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        match self.kind {
            LookKind::Standard => crate::theme::VIEWER_BACKGROUND,
            LookKind::Schematic => self
                .palette
                .preset()
                .palette()
                .background
                .map_or(crate::theme::VIEWER_BACKGROUND, to_u8),
            LookKind::Sketch => SKETCH_PAPER,
            kind => {
                let look = kind.presentation().expect("a presentation look");
                let [r, g, b, _] = look.background;
                to_u8([r, g, b])
            }
        }
    }

    /// The background the view shows on screen: the colour the user picked (`chosen`), in any
    /// look, or the look's own ([`ViewLook::own_background`]) with `None`. Text and marks
    /// drawn over the view take their colours from this.
    pub fn screen_background(self, chosen: Option<[u8; 3]>) -> [u8; 3] {
        chosen.unwrap_or_else(|| self.own_background())
    }

    /// Whether the view's 輪郭線 setting means something in this look with `style`: in every
    /// look but the standard renderer's wireframe, which draws no atoms to rim.
    pub fn takes_outline(self, wireframe: bool) -> bool {
        !(self.kind == LookKind::Standard && wireframe)
    }

    /// The schematic's style: the palette and ring mode chosen, unit colouring by the frame's
    /// per-atom colours when `units`, its halo `scale` times the screen's, and the palette's
    /// background unless `own_background` is false (the frame's clear colour is then shown).
    fn schematic_style(self, units: bool, scale: f32, own_background: bool) -> SchematicStyle {
        let mut style = SchematicStyle::with_preset(self.palette.preset());
        style.skeleton.ring_mode = self.rings.mode();
        style.unit_coloring = if units {
            UnitColoring::AtomColors
        } else {
            UnitColoring::Off
        };
        style.halo_px *= scale;
        if !own_background {
            style.palette.background = None;
        }
        style
    }
}

/// What an atom is coloured by: its element, the unit (a molecule or a monomer of an
/// assembly) it belongs to, or a colour of its own (a segment's, see
/// [`crate::three_d::segments`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    Element,
    Unit(usize),
    /// The atom in this colour (sRGB), whatever its element.
    Color([u8; 3]),
    /// A carbon in this colour (sRGB); any other atom by its element.
    Carbon([u8; 3]),
}

impl Paint {
    /// Whether the atom takes a colour of its own rather than its element's: the schematic and
    /// the sketch then take hues from the colours given ([`ActiveRenderer::atom_colors`]).
    pub fn is_own_color(self) -> bool {
        !matches!(self, Paint::Element)
    }
}

/// `rgb` (sRGB bytes) as an opaque colour of the renderers (sRGB floats).
fn rgb_color([r, g, b]: [u8; 3]) -> [f32; 4] {
    [
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
        1.0,
    ]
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
                SchematicRenderer::with_style(look.schematic_style(false, 1.0, true)),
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
    /// whether the atoms are coloured by unit, `scale` the pixels of the target a point of
    /// the screen spans (the schematic's halo is in pixels), and `own_background` whether the
    /// look shows its own background on screen or the frame's clear colour (the colour the
    /// user picked). Pictures are transparent either way.
    pub fn configure(&mut self, look: ViewLook, units: bool, scale: f32, own_background: bool) {
        match self {
            ActiveRenderer::Standard(_) => {}
            ActiveRenderer::Presentation(r) => {
                if let Some(preset) = look.kind.presentation()
                    && r.look().name != preset.name
                {
                    r.set_look(preset);
                }
                r.set_use_look_background(own_background);
            }
            ActiveRenderer::Schematic(r) => {
                r.set_style(look.schematic_style(units, scale, own_background));
            }
            ActiveRenderer::Sketch(r) => {
                r.set_style(look.sketch.style());
                r.set_background(if own_background {
                    SketchBackground::Paper
                } else {
                    SketchBackground::FrameClearColor
                });
            }
        }
    }

    /// The lines the 輪郭線 checkbox (`on`) draws with this renderer, at `scale` pixels of its
    /// target a point:
    ///
    /// | | on | off |
    /// |---|---|---|
    /// | standard | `rim` (in points) | none |
    /// | schematic | `rim`'s width in the palette's ink | none |
    /// | presentation | the preset's ink line, or `Look::outline_when_on` where it has none | none |
    /// | sketch | the medium's pen | hidden (a negative width) |
    ///
    /// The sketch's line is there either way: it carries the sketch's pixel scale.
    pub fn scaled_outline(&self, on: bool, rim: Outline, scale: f32) -> Option<Outline> {
        let scaled = |o: Outline| Outline {
            width_px: o.width_px * scale,
            ..o
        };
        match self {
            ActiveRenderer::Standard(_) => on.then(|| scaled(rim)),
            ActiveRenderer::Schematic(r) => on.then(|| {
                scaled(Outline {
                    color: r.style().palette.ink,
                    ..rim
                })
            }),
            ActiveRenderer::Presentation(r) => {
                if !on {
                    return None;
                }
                // The preset's line, whatever an earlier scale or setting made of it.
                let preset = LookKind::ALL
                    .into_iter()
                    .filter_map(LookKind::presentation)
                    .find(|l| l.name == r.look().name)?;
                let line = preset.outline_when_on();
                (line.width_px > 0.0).then(|| scaled(line))
            }
            ActiveRenderer::Sketch(r) => {
                let pen = scaled(Outline {
                    width_px: r.style().base_outline_px(),
                    color: r.style().outline_color(),
                });
                Some(if on {
                    pen
                } else {
                    Outline {
                        width_px: -pen.width_px,
                        ..pen
                    }
                })
            }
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
    ///   their element's (moleucle_3dview_rs's `unit_atom_color`); an atom's own colour as it
    ///   is, a carbon's for a carbon (the other atoms by element);
    /// - presentation: the same from the look's own palette;
    /// - schematic and sketch: their own palettes by element (`None`); with any atom by unit or
    ///   in a colour of its own, the plain unit colour or that colour of every atom (unit 0's
    ///   for one by element), which they apply as units themselves (the sketch keeps the
    ///   heteroatoms' element colours).
    pub fn atom_colors(&self, theme: Theme, elements: &[&str], paints: &[Paint]) -> AtomColors {
        let paint = |i: usize| paints.get(i).copied().unwrap_or(Paint::Element);
        let units = paints.iter().any(|p| p.is_own_color());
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
                Paint::Color(rgb) => rgb_color(rgb),
                Paint::Carbon(rgb) if element == "C" => rgb_color(rgb),
                Paint::Carbon(_) => look::element_color(theme, element),
            }),
            ActiveRenderer::Presentation(r) => {
                let look = r.look();
                each(&|element, paint| match paint {
                    Paint::Element => look.element_color(element),
                    Paint::Unit(u) => look.unit_atom_color(u, element),
                    Paint::Color(rgb) => rgb_color(rgb),
                    Paint::Carbon(rgb) if element == "C" => rgb_color(rgb),
                    Paint::Carbon(_) => look.element_color(element),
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
                    Paint::Color(rgb) | Paint::Carbon(rgb) => rgb_color(rgb),
                })
            }
            ActiveRenderer::Sketch(_) if units => each(&|_, paint| match paint {
                Paint::Unit(u) => look::unit_color(Theme::Paper, u),
                Paint::Element => look::unit_color(Theme::Paper, 0),
                Paint::Color(rgb) | Paint::Carbon(rgb) => rgb_color(rgb),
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

    /// A segment's colours: in every look an atom of its own colour takes it whatever its
    /// element, and a carbon of a carbon colour takes it while the other atoms keep their
    /// element's; the atoms by element beside them are as they were. The schematic and the
    /// sketch take the colours as hues, every atom's (unit 0's for one by element).
    #[test]
    fn a_segment_s_colours_paint_its_atoms_in_every_look() {
        let elements = ["C", "H", "O", "C"];
        let red = [200, 30, 40];
        let paints = [
            Paint::Carbon(red),
            Paint::Carbon(red),
            Paint::Color(red),
            Paint::Element,
        ];
        let own = rgb_color(red);
        for kind in LookKind::ALL {
            let look = ViewLook {
                kind,
                ..ViewLook::STANDARD
            };
            let renderer = ActiveRenderer::new(look);
            let by_element = renderer.atom_colors(Theme::Stage, &elements, &[Paint::Element; 4]);
            let colors = renderer
                .atom_colors(Theme::Stage, &elements, &paints)
                .unwrap();
            match renderer {
                ActiveRenderer::Standard(_) | ActiveRenderer::Presentation(_) => {
                    let by_element = by_element.unwrap();
                    assert_eq!(colors[0], own, "{kind:?}: the carbon");
                    assert_eq!(
                        colors[1], by_element[1],
                        "{kind:?}: the hydrogen by element"
                    );
                    assert_eq!(colors[2], own, "{kind:?}: the oxygen in the colour");
                    assert_eq!(colors[3], by_element[3], "{kind:?}: the atom by element");
                }
                ActiveRenderer::Schematic(_) | ActiveRenderer::Sketch(_) => {
                    assert!(by_element.is_none(), "{kind:?}");
                    assert_eq!(colors[..3], [own; 3], "{kind:?}");
                    assert_ne!(colors[3], own, "{kind:?}");
                }
            }
        }
        assert!(!Paint::Element.is_own_color());
        assert!(Paint::Unit(0).is_own_color() && Paint::Carbon(red).is_own_color());
    }

    /// On screen a look shows its own background, or the colour picked, in any look.
    #[test]
    fn a_look_brings_its_background_unless_one_is_picked() {
        let user = [1, 2, 3];
        let with = |kind| ViewLook {
            kind,
            ..ViewLook::STANDARD
        };
        assert_eq!(
            with(LookKind::Standard).screen_background(None),
            crate::theme::VIEWER_BACKGROUND
        );
        assert_eq!(with(LookKind::Paper).screen_background(None), [255; 3]);
        assert_eq!(with(LookKind::Stage).screen_background(None), [0; 3]);
        let schematic = ViewLook {
            palette: SchematicColors::DeepOcean,
            ..with(LookKind::Schematic)
        };
        assert_eq!(schematic.screen_background(None), [0x10, 0x1C, 0x2D]);
        assert_eq!(with(LookKind::Sketch).screen_background(None), SKETCH_PAPER);
        for kind in LookKind::ALL {
            assert_eq!(with(kind).screen_background(Some(user)), user, "{kind:?}");
            assert_eq!(
                with(kind).screen_background(None),
                with(kind).own_background()
            );
        }
    }

    /// The renderers show the look's own background, or the frame's clear colour (the colour
    /// picked) when told to: the presentation renderer stops replacing it, the schematic's
    /// palette has none, the sketch draws it flat.
    #[test]
    fn a_picked_background_reaches_every_renderer() {
        for kind in LookKind::ALL {
            let look = ViewLook {
                kind,
                ..ViewLook::STANDARD
            };
            let mut renderer = ActiveRenderer::new(look);
            for own in [false, true] {
                renderer.configure(look, false, 1.0, own);
                match &renderer {
                    ActiveRenderer::Standard(_) => {}
                    ActiveRenderer::Presentation(r) => {
                        assert_eq!(r.uses_look_background(), own, "{kind:?}");
                    }
                    ActiveRenderer::Schematic(r) => {
                        assert_eq!(r.style().palette.background.is_some(), own);
                    }
                    ActiveRenderer::Sketch(r) => assert_eq!(
                        r.background(),
                        if own {
                            SketchBackground::Paper
                        } else {
                            SketchBackground::FrameClearColor
                        }
                    ),
                }
            }
            // A new renderer starts on the look's own, as before.
            let fresh = ActiveRenderer::new(look);
            match &fresh {
                ActiveRenderer::Presentation(r) => assert!(r.uses_look_background()),
                ActiveRenderer::Schematic(r) => {
                    assert!(r.style().palette.background.is_some());
                }
                ActiveRenderer::Sketch(r) => assert_eq!(r.background(), SketchBackground::Paper),
                ActiveRenderer::Standard(_) => {}
            }
        }
    }

    /// The lines of the checkbox in each look, at the scale asked: on, the standard rim (the
    /// schematic's in its ink), the presentation look's own line or one in its theme's ink,
    /// the sketch's pen; off, none (the sketch's pen hidden, keeping the scale).
    #[test]
    fn lines_follow_the_checkbox_the_look_and_the_scale() {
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
            standard.scaled_outline(true, rim, 2.0),
            Some(Outline {
                width_px: 3.0,
                ..rim
            })
        );
        assert_eq!(standard.scaled_outline(false, rim, 2.0), None);

        let schematic = ActiveRenderer::new(with(LookKind::Schematic));
        let line = schematic.scaled_outline(true, rim, 2.0).unwrap();
        assert_eq!(line.width_px, 3.0);
        assert_eq!(line.color, SchematicStyle::default().palette.ink);
        assert_eq!(schematic.scaled_outline(false, rim, 2.0), None);

        for kind in LookKind::ALL {
            let Some(preset) = kind.presentation() else {
                continue;
            };
            let mut renderer = ActiveRenderer::new(with(kind));
            let own = preset.silhouette;
            // On: the line `outline_when_on` gives, at the scale; its own where it has one.
            let on = renderer.scaled_outline(true, rim, 2.0).unwrap();
            let when_on = preset.outline_when_on();
            assert_eq!(on.width_px, when_on.width_px * 2.0, "{kind:?}");
            assert_eq!(on.color, when_on.color, "{kind:?}");
            if own.width_px > 0.0 {
                assert_eq!((on.width_px, on.color), (own.width_px * 2.0, own.color));
            } else {
                assert_eq!(
                    when_on.width_px,
                    moleucle_3dview_rs::look::FORCED_OUTLINE_WIDTH_PX
                );
            }
            assert_eq!(renderer.scaled_outline(false, rim, 2.0), None, "{kind:?}");
            // Set and read again: the preset's width is the base, not the last scaled one.
            renderer.set_outline(Some(on));
            assert_eq!(renderer.scaled_outline(true, rim, 2.0), Some(on));
            renderer.set_outline(None);
            assert_eq!(renderer.scaled_outline(true, rim, 2.0), Some(on));
        }

        let mut sketch = ActiveRenderer::new(with(LookKind::Sketch));
        let pen = sketch.scaled_outline(true, rim, 4.0).unwrap();
        assert_eq!(
            pen.width_px,
            SketchStyle::GraphitePencil.base_outline_px() * 4.0
        );
        let hidden = sketch.scaled_outline(false, rim, 4.0).unwrap();
        assert_eq!(hidden.width_px, -pen.width_px, "hidden, at the same scale");
        sketch.set_outline(Some(hidden));
        assert_eq!(sketch.outline(), Some(hidden), "the sketch keeps both");
        sketch.set_outline(Some(pen));
        assert_eq!(sketch.outline(), Some(pen));

        // Every look takes the setting but the standard renderer's wireframe.
        for kind in LookKind::ALL {
            assert!(with(kind).takes_outline(false), "{kind:?}");
            assert_eq!(
                with(kind).takes_outline(true),
                kind != LookKind::Standard,
                "{kind:?}"
            );
        }
    }

    /// Each look's checkbox starts as the look is designed: lines in paper, stage, editorial
    /// and the sketch, which draw their own; none in the standard look, the schematic,
    /// porcelain, titanium and frosted glass. The two views' settings start so.
    #[test]
    fn each_look_starts_with_its_designed_lines() {
        for (kind, designed) in [
            (LookKind::Standard, false),
            (LookKind::Paper, true),
            (LookKind::Stage, true),
            (LookKind::Porcelain, false),
            (LookKind::Titanium, false),
            (LookKind::FrostedGlass, false),
            (LookKind::Editorial, true),
            (LookKind::Schematic, false),
            (LookKind::Sketch, true),
        ] {
            assert_eq!(kind.designed_outline(), designed, "{kind:?}");
            assert_eq!(Outlines::default().get(kind), designed, "{kind:?}");
        }
        // Each look's checkbox is its own.
        for kind in LookKind::ALL {
            let mut outlines = Outlines::designed();
            outlines.set(kind, !kind.designed_outline());
            for other in LookKind::ALL {
                assert_eq!(
                    outlines.get(other),
                    other.designed_outline() != (other == kind),
                    "{kind:?} set, {other:?}"
                );
            }
        }
    }

    /// The lines each look drew before the checkbox, as the list (on, off or the look's own)
    /// did — and before that, as the first checkbox did, which rimmed only the standard
    /// renderer and the schematic.
    fn lines_before(
        renderer: &ActiveRenderer,
        mode: OutlineMode,
        rim: Outline,
        scale: f32,
    ) -> Option<Outline> {
        let scaled = |o: Outline| Outline {
            width_px: o.width_px * scale,
            ..o
        };
        let on = mode == OutlineMode::On;
        match renderer {
            ActiveRenderer::Standard(_) => on.then(|| scaled(rim)),
            ActiveRenderer::Schematic(r) => on.then(|| {
                scaled(Outline {
                    color: r.style().palette.ink,
                    ..rim
                })
            }),
            ActiveRenderer::Presentation(r) => {
                let preset = LookKind::ALL
                    .into_iter()
                    .filter_map(LookKind::presentation)
                    .find(|l| l.name == r.look().name)?;
                let line = match mode {
                    OutlineMode::Off => return None,
                    OutlineMode::On => preset.outline_when_on(),
                    OutlineMode::LookDefault => Outline {
                        width_px: preset.silhouette.width_px,
                        color: preset.silhouette.color,
                    },
                };
                (line.width_px > 0.0).then(|| scaled(line))
            }
            ActiveRenderer::Sketch(r) => {
                let pen = scaled(Outline {
                    width_px: r.style().base_outline_px(),
                    color: r.style().outline_color(),
                });
                Some(match mode {
                    OutlineMode::Off => Outline {
                        width_px: -pen.width_px,
                        ..pen
                    },
                    OutlineMode::On | OutlineMode::LookDefault => pen,
                })
            }
        }
    }

    /// The lines of the first checkbox (`on`), which rimmed the standard renderer and the
    /// schematic only.
    fn lines_of_the_first_checkbox(
        renderer: &ActiveRenderer,
        on: bool,
        rim: Outline,
        scale: f32,
    ) -> Option<Outline> {
        match renderer {
            ActiveRenderer::Standard(_) | ActiveRenderer::Schematic(_) => {
                lines_before(renderer, OutlineMode::of(on), rim, scale)
            }
            _ => lines_before(renderer, OutlineMode::LookDefault, rim, scale),
        }
    }

    /// Whatever was saved — the list's on, off or the look's own, or the first checkbox on or
    /// off — loads as the checkbox that draws the same lines in every look (the renderer's
    /// own outline, at any scale): on and off as on and off, the look's own as the look's
    /// designed value, the first checkbox as the list read it.
    #[test]
    fn saved_settings_load_as_the_lines_they_drew() {
        let rim = Outline {
            width_px: 1.5,
            color: [0.05; 3],
        };
        for kind in LookKind::ALL {
            let renderer = ActiveRenderer::new(ViewLook {
                kind,
                ..ViewLook::STANDARD
            });
            for scale in [1.0, 2.0, 8.0] {
                let lines = |on: bool| renderer.scaled_outline(on, rim, scale);
                for mode in [OutlineMode::On, OutlineMode::Off, OutlineMode::LookDefault] {
                    // In the look shown, and in every other the view is switched to.
                    for shown in LookKind::ALL {
                        let outlines = Outlines::saved(Some(mode), None, shown).unwrap();
                        assert_eq!(
                            lines(outlines.get(kind)),
                            lines_before(&renderer, mode, rim, scale),
                            "{kind:?} {mode:?} {scale}"
                        );
                    }
                    assert_eq!(
                        OutlineMode::of(mode.draws(kind)).draws(kind),
                        mode.draws(kind)
                    );
                }
                for on in [false, true] {
                    let outlines = Outlines::saved(None, Some(on), kind).unwrap();
                    assert_eq!(
                        lines(outlines.get(kind)),
                        lines_of_the_first_checkbox(&renderer, on, rim, scale),
                        "{kind:?} first checkbox {on} {scale}"
                    );
                }
            }
        }
        // The list wins over the first checkbox; neither saved is none.
        assert_eq!(
            Outlines::saved(Some(OutlineMode::Off), Some(true), LookKind::Standard),
            Some(Outlines::from_fn(|_| false))
        );
        assert_eq!(Outlines::saved(None, None, LookKind::Paper), None);
        // The first checkbox on in the standard look was on in every look; in porcelain,
        // which it did not rim, the looks' own.
        assert_eq!(
            Outlines::saved(None, Some(true), LookKind::Standard),
            Some(Outlines::from_fn(|_| true))
        );
        assert_eq!(
            Outlines::saved(None, Some(true), LookKind::Porcelain),
            Some(Outlines::designed())
        );
    }

    /// The list's values load as saved, one this version does not know as the look's own;
    /// the checkboxes as saved, a look missing as designed and an unknown one ignored.
    #[test]
    fn saved_outlines_load_as_saved() {
        for mode in [OutlineMode::On, OutlineMode::Off, OutlineMode::LookDefault] {
            let text = serde_json::to_string(&mode).unwrap();
            assert_eq!(serde_json::from_str::<OutlineMode>(&text).unwrap(), mode);
        }
        assert_eq!(
            serde_json::from_str::<OutlineMode>(r#""Dashed""#).unwrap(),
            OutlineMode::LookDefault
        );
        let flipped = Outlines::from_fn(|kind| !kind.designed_outline());
        let text = serde_json::to_string(&flipped).unwrap();
        assert_eq!(serde_json::from_str::<Outlines>(&text).unwrap(), flipped);
        let partial: Outlines =
            serde_json::from_str(r#"{"porcelain": true, "neon": false}"#).unwrap();
        let mut expected = Outlines::designed();
        expected.set(LookKind::Porcelain, true);
        assert_eq!(partial, expected);
    }

    /// The palettes are listed by their names alone, each its own, without the library's
    /// numbers.
    #[test]
    fn palettes_are_named_without_numbers() {
        assert_eq!(without_number("01 Muted Botanical"), "Muted Botanical");
        assert_eq!(without_number("06 Editorial Teal"), "Editorial Teal");
        assert_eq!(without_number("Light"), "Light");
        assert_eq!(without_number("High Contrast"), "High Contrast");
        let labels: Vec<_> = SchematicColors::ALL.iter().map(|c| c.label()).collect();
        for label in &labels {
            assert!(!label.starts_with(|c: char| c.is_ascii_digit()), "{label}");
        }
        assert_eq!(SchematicColors::MutedBotanical.label(), "Muted Botanical");
        let unique: std::collections::HashSet<_> = labels.iter().collect();
        assert_eq!(unique.len(), labels.len());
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
