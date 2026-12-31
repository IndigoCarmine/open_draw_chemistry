//! The 3D view's looks as they are chosen and saved: which renderer draws the model, with which
//! of its presets, lines and colours. Drawing by them is `ui::viewport3d`'s.
//!
//! [`LookKind::Standard`] is the fast interactive renderer, the default; the others are opt-in:
//! the presentation renderer's six looks, the abstract schematic and the hand-drawn sketch.

use moleucle_3dview_rs::look::Look;
use moleucle_3dview_rs::schematic::{PalettePreset, RingMode, UnitColoring};
use moleucle_3dview_rs::{SchematicStyle, SketchStyle};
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

    pub(crate) fn mode(self) -> RingMode {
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

    pub(crate) fn preset(self) -> PalettePreset {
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
pub(crate) fn without_number(name: &str) -> &str {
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

    pub(crate) fn style(self) -> SketchStyle {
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

    pub(crate) fn slot(&mut self, kind: LookKind) -> &mut bool {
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
pub(crate) const SKETCH_PAPER: [u8; 3] = [0xFB, 0xF9, 0xF2];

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
    pub(crate) fn schematic_style(
        self,
        units: bool,
        scale: f32,
        own_background: bool,
    ) -> SchematicStyle {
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
pub(crate) fn rgb_color([r, g, b]: [u8; 3]) -> [f32; 4] {
    [
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
        1.0,
    ]
}
