//! The drawing as a picture: an SVG of the scene that the canvas draws, and a PNG made from it.
//! The export writes the PNG, on macOS a copy has it, and AcaudaOffice gets either.
//!
//! On Windows the PNG is the library's own, which the OLE objects have too. Elsewhere the SVG is
//! rasterised here by resvg, the renderer behind that one as well.

#[cfg(not(windows))]
use std::sync::{Arc, OnceLock};

use chembuider_rs::Molecule;
use chembuider_rs::config::StyleConfig;
use chembuider_rs::molecule::svg::{SvgFont, SvgOptions, molecule_to_svg_with};
use chembuider_rs::widget::SCALE_FACTOR;
#[cfg(not(windows))]
use resvg::usvg::fontdb;

/// Points per pixel of the drawing: its 1.5-unit bond is ChemDraw's 14.4 pt one.
pub(crate) const PT_PER_PX: f32 = 14.4 / (1.5 * SCALE_FACTOR);
/// The SVG of a drawing with nothing in it, in pixels (an inch by half an inch).
pub(crate) const BLANK_PX: [f32; 2] = [72.0 / PT_PER_PX, 36.0 / PT_PER_PX];
/// The PNG's resolution: pixels per inch at the drawing's size in points.
#[cfg(not(windows))]
const DPI: f32 = 300.0;
/// No side of the PNG is larger, whatever the drawing's size.
#[cfg(not(windows))]
const MAX_SIDE_PX: f32 = 8000.0;

/// `mol` as an SVG in `style`, and its size in pixels: the picture `chembuider_rs::molecule::svg`
/// draws from the shared scene at ChemDraw's scale.
pub(crate) fn svg_styled(mol: &Molecule, style: &StyleConfig) -> (String, [f32; 2]) {
    let options = SvgOptions {
        font: SvgFont::HostSansSerif,
        shadows: true,
    };
    let picture = molecule_to_svg_with(mol, style, &options);
    match picture.and_then(|svg| Some((svg_size(&svg)?, svg))) {
        Some((px, svg)) => (svg, px),
        None => {
            let [w, h] = BLANK_PX;
            (
                format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.0}" height="{h:.0}" viewBox="0 0 {w:.0} {h:.0}"/>"#
                ),
                BLANK_PX,
            )
        }
    }
}

/// The `width` and `height` of an SVG's root element, in pixels.
fn svg_size(svg: &str) -> Option<[f32; 2]> {
    let root = &svg[..svg.find('>')?];
    let attribute = |name: &str| -> Option<f32> {
        let start = root.find(&format!(" {name}=\""))? + name.len() + 3;
        root[start..].split('"').next()?.parse().ok()
    };
    Some([attribute("width")?, attribute("height")?])
}

/// A transparent PNG of `mol`, or `None` when nothing is drawn.
#[cfg(windows)]
pub fn png(mol: &Molecule, style: &StyleConfig) -> Option<Vec<u8>> {
    chembuider_rs::molecule::image::molecule_to_png_styled(mol, style)
}

/// A transparent PNG of `mol` at [`DPI`], tagged with it, or `None` when nothing is drawn.
#[cfg(not(windows))]
pub fn png(mol: &Molecule, style: &StyleConfig) -> Option<Vec<u8>> {
    if mol.is_blank() {
        return None;
    }
    let (svg, _) = svg_styled(mol, style);
    let options = resvg::usvg::Options {
        fontdb: fonts(),
        font_family: egui_family().to_owned(),
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_str(&svg, &options).ok()?;
    let size = tree.size();
    let wanted = PT_PER_PX * DPI / 72.0;
    let scale = wanted.min(MAX_SIDE_PX / size.width().max(size.height()));
    let w = (size.width() * scale).ceil().max(1.0) as u32;
    let h = (size.height() * scale).ceil().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let png = pixmap.encode_png().ok()?;
    // The resolution the picture was drawn at, so it keeps the drawing's size in points.
    let dpi = 72.0 * scale / PT_PER_PX;
    Some(with_resolution(png, dpi))
}

/// The system fonts and egui's own proportional font (the labels were laid out with it, so
/// they are drawn with the same glyphs), loaded once.
#[cfg(not(windows))]
fn fonts() -> Arc<fontdb::Database> {
    font_setup().0.clone()
}

/// The family name of egui's proportional font in [`fonts`], or `sans-serif` without it.
#[cfg(not(windows))]
fn egui_family() -> &'static str {
    &font_setup().1
}

#[cfg(not(windows))]
fn font_setup() -> &'static (Arc<fontdb::Database>, String) {
    static FONTS: OnceLock<(Arc<fontdb::Database>, String)> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut db = chembuider_rs::widget::fonts::system_database().clone();
        let mut family = String::from("sans-serif");
        let defs = egui::FontDefinitions::default();
        let first = defs
            .families
            .get(&egui::FontFamily::Proportional)
            .and_then(|names| names.first())
            .and_then(|name| defs.font_data.get(name));
        if let Some(data) = first {
            let before: Vec<fontdb::ID> = db.faces().map(|f| f.id).collect();
            db.load_font_data((*data.font).as_ref().to_vec());
            if let Some((name, _)) = db
                .faces()
                .find(|f| !before.contains(&f.id))
                .and_then(|f| f.families.first())
            {
                family = name.clone();
            }
        }
        // The SVG names `sans-serif` for unnamed text: that is egui's font.
        db.set_sans_serif_family(family.clone());
        (Arc::new(db), family)
    })
}

/// `png` with a `pHYs` chunk saying it is `dpi` pixels per inch, right after its header.
#[cfg(not(windows))]
fn with_resolution(png: Vec<u8>, dpi: f32) -> Vec<u8> {
    // The 8-byte signature, then IHDR: length, type, 13 bytes of data and the CRC.
    const AFTER_IHDR: usize = 8 + 4 + 4 + 13 + 4;
    if png.len() < AFTER_IHDR || &png[12..16] != b"IHDR" {
        return png;
    }
    let per_metre = (f64::from(dpi) / 0.0254).round() as u32;
    let mut chunk = Vec::with_capacity(21);
    chunk.extend_from_slice(&9u32.to_be_bytes());
    chunk.extend_from_slice(b"pHYs");
    chunk.extend_from_slice(&per_metre.to_be_bytes());
    chunk.extend_from_slice(&per_metre.to_be_bytes());
    chunk.push(1); // the unit is the metre
    let crc = crc32fast::hash(&chunk[4..]);
    chunk.extend_from_slice(&crc.to_be_bytes());
    let mut out = Vec::with_capacity(png.len() + chunk.len());
    out.extend_from_slice(&png[..AFTER_IHDR]);
    out.extend_from_slice(&chunk);
    out.extend_from_slice(&png[AFTER_IHDR..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn benzene() -> Molecule {
        let mut mol = Molecule::default();
        let ids: Vec<u32> = (0..6)
            .map(|i| {
                let a = std::f32::consts::FRAC_PI_3 * i as f32;
                mol.add_atom("C".into(), [a.cos() * 1.5, a.sin() * 1.5], 0)
            })
            .collect();
        for i in 0..6 {
            mol.add_bond(ids[i], ids[(i + 1) % 6], chembuider_rs::BondOrder::Single);
        }
        mol
    }

    #[cfg(not(windows))]
    #[test]
    fn the_picture_is_a_png_tagged_with_its_resolution() {
        let png = png(&benzene(), &StyleConfig::default()).expect("a picture");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[37..41], b"pHYs");
        let per_metre = u32::from_be_bytes(png[41..45].try_into().unwrap());
        assert!((per_metre as f32 * 0.0254 - DPI).abs() < 1.0, "{per_metre}");
        let w = u32::from_be_bytes(png[16..20].try_into().unwrap());
        assert!(w > 100, "drawn at {DPI} dpi, not at screen size: {w}");
    }

    #[test]
    fn nothing_drawn_gives_no_picture() {
        assert!(png(&Molecule::default(), &StyleConfig::default()).is_none());
    }

    /// As large as the drawing at its resolution, with ink on a clear ground, and the ink where
    /// the drawing has it: a bond more to the right makes it wider and no higher.
    #[test]
    fn the_picture_has_the_drawing_s_size_and_is_not_blank() {
        let style = StyleConfig::default();
        let pixels = |mol: &Molecule| {
            let png = png(mol, &style).expect("a picture");
            image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                .expect("a PNG")
                .to_rgba8()
        };
        let ring = pixels(&benzene());
        #[cfg(not(windows))]
        {
            let (_, px) = svg_styled(&benzene(), &style);
            let side = |px: f32| (px * PT_PER_PX * DPI / 72.0).ceil() as u32;
            assert_eq!(ring.dimensions(), (side(px[0]), side(px[1])));
        }
        let ink = ring.pixels().filter(|p| p.0[3] > 128).count();
        let all = ring.pixels().len();
        assert!(ink > all / 500, "{ink} of {all} pixels drawn");
        assert!(ink < all / 2, "{ink} of {all}: the ground is not clear");
        assert_eq!(ring.get_pixel(0, 0).0[3], 0, "a clear corner");

        let mut longer = benzene();
        let first = longer.atoms[0].id;
        let end = longer.add_atom("C".into(), [3.0, 0.0], 0);
        longer.add_bond(first, end, chembuider_rs::BondOrder::Single);
        let longer = pixels(&longer);
        assert!(longer.width() > ring.width() * 5 / 4);
        assert_eq!(longer.height(), ring.height());
    }
}
