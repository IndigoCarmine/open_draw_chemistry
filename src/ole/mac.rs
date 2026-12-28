//! Copy on macOS: the general pasteboard gets our own text (paste-back here) and a picture of
//! the structure as PNG and TIFF, so Word, PowerPoint, Pages and Keynote paste it as an image.
//!
//! The editor widget's own copy (egui's `copy_text`) puts only the text there, which Word pastes
//! as a line of JSON. The picture is the SVG [`crate::acauda`] draws from the widget's scene,
//! rasterised with resvg at [`DPI`] and tagged with that resolution (a PNG `pHYs` chunk), so it
//! pastes at the drawing's size in points, as ChemDraw's does, and stays sharp when printed.

use std::sync::{Arc, OnceLock};

use chembuider_rs::Molecule;
use chembuider_rs::config::StyleConfig;
use objc2_app_kit::{
    NSBitmapImageRep, NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString,
    NSPasteboardTypeTIFF,
};
use objc2_foundation::{NSData, NSString};
use resvg::usvg::fontdb;

/// The picture's resolution: pixels per inch at the drawing's size in points.
const DPI: f32 = 300.0;
/// No side of the picture is larger, whatever the drawing's size.
const MAX_SIDE_PX: f32 = 8000.0;

/// Put `app_text` (our own format) and a picture of `mol` on the general pasteboard.
pub fn set(mol: &Molecule, style: &StyleConfig, app_text: &str) -> Result<(), String> {
    let png = png(mol, style);
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    // SAFETY: AppKit's constant pasteboard type names, valid for the life of the process.
    let (string, png_type, tiff_type) = unsafe {
        (
            NSPasteboardTypeString,
            NSPasteboardTypePNG,
            NSPasteboardTypeTIFF,
        )
    };
    if !board.setString_forType(&NSString::from_str(app_text), string) {
        return Err("the pasteboard refused the text".into());
    }
    let Some(png) = png else {
        return Ok(()); // nothing drawn: the text alone pastes back here
    };
    let data = NSData::with_bytes(&png);
    // TIFF too, for applications that read no PNG; AppKit converts it, keeping the resolution.
    if let Some(tiff) =
        NSBitmapImageRep::imageRepWithData(&data).and_then(|r| r.TIFFRepresentation())
    {
        board.setData_forType(Some(&tiff), tiff_type);
    }
    if !board.setData_forType(Some(&data), png_type) {
        return Err("the pasteboard refused the picture".into());
    }
    Ok(())
}

/// The text on the general pasteboard, if there is any: what Edit > Paste reads here. Cmd+V
/// does not need it, as egui hands over the text of that key itself. Never in the tests.
#[cfg(not(test))]
pub fn text() -> Option<String> {
    let board = NSPasteboard::generalPasteboard();
    // SAFETY: AppKit's constant pasteboard type name, valid for the life of the process.
    let string = unsafe { NSPasteboardTypeString };
    board.stringForType(string).map(|s| s.to_string())
}

/// A transparent PNG of `mol` at [`DPI`], tagged with it, or `None` when nothing is drawn.
pub(crate) fn png(mol: &Molecule, style: &StyleConfig) -> Option<Vec<u8>> {
    if mol.is_blank() {
        return None;
    }
    let (svg, _) = crate::acauda::svg_styled(mol, style);
    let options = resvg::usvg::Options {
        fontdb: fonts(),
        font_family: egui_family().to_owned(),
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_str(&svg, &options).ok()?;
    let size = tree.size();
    let wanted = crate::acauda::PT_PER_PX * DPI / 72.0;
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
    let dpi = 72.0 * scale / crate::acauda::PT_PER_PX;
    Some(with_resolution(png, dpi))
}

/// The system fonts and egui's own proportional font (the labels were laid out with it, so
/// they are drawn with the same glyphs), loaded once.
fn fonts() -> Arc<fontdb::Database> {
    font_setup().0.clone()
}

/// The family name of egui's proportional font in [`fonts`], or `sans-serif` without it.
fn egui_family() -> &'static str {
    &font_setup().1
}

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
}
