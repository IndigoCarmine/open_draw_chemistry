//! How a document is shown: the view, the 3D view's camera, style and look, and a picture taken
//! of it. Files and embedded objects keep these, and the window draws by them, so they are
//! apart from both.

pub mod look;

use serde::{Deserialize, Serialize};

use crate::three_d::segments::SegmentStyle;
pub use look::{
    LookKind, OutlineMode, Outlines, Paint, RingStyle, SchematicColors, SketchMedium, ViewLook,
};

/// What the window's central area shows: the 2D drawing, the 3D model or the molecular
/// assembly, one at a time. The right panel follows it (2D 構造 for the drawing, 3D 編集 for the
/// model, 集合体 for the assembly; see [`panel`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Hash)]
#[serde(from = "SavedViewMode")]
pub enum ViewMode {
    #[default]
    TwoD,
    ThreeD,
    Assembly,
}

/// A view mode as saved by any version: the 2D＋3D split view that once existed (`Split`), and
/// anything else unknown, opens the drawing.
#[derive(Deserialize)]
enum SavedViewMode {
    ThreeD,
    Assembly,
    #[serde(other)]
    Other,
}

impl From<SavedViewMode> for ViewMode {
    fn from(saved: SavedViewMode) -> Self {
        match saved {
            SavedViewMode::ThreeD => ViewMode::ThreeD,
            SavedViewMode::Assembly => ViewMode::Assembly,
            SavedViewMode::Other => ViewMode::TwoD,
        }
    }
}

impl ViewMode {
    pub const ALL: [ViewMode; 3] = [ViewMode::TwoD, ViewMode::ThreeD, ViewMode::Assembly];

    pub fn label(self) -> &'static str {
        match self {
            ViewMode::TwoD => "2D",
            ViewMode::ThreeD => "3D",
            ViewMode::Assembly => t!("view.assembly"),
        }
    }

    pub fn is_3d(self) -> bool {
        self == ViewMode::ThreeD
    }

    pub fn is_assembly(self) -> bool {
        self == ViewMode::Assembly
    }

    /// Whether the drawing (and its tool palette) is shown.
    pub fn is_drawing(self) -> bool {
        self == ViewMode::TwoD
    }
}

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

    /// The style a segment set to `style` is drawn in, in a view drawn in `self`.
    pub fn of_segment(self, style: SegmentStyle) -> Style3d {
        match style {
            SegmentStyle::FollowView => self,
            SegmentStyle::BallAndStick => Style3d::BallAndStick,
            SegmentStyle::Spheres => Style3d::Spheres,
            SegmentStyle::Wireframe => Style3d::Wireframe,
        }
    }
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
pub(crate) fn encode_straight_png(
    rgba: Vec<u8>,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let image = image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "pixel buffer does not match the image size".to_owned())?;
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(png)
}
