//! Copy on macOS: the general pasteboard gets our own text (paste-back here) and a picture of
//! the structure as PNG and TIFF, so Word, PowerPoint, Pages and Keynote paste it as an image.
//!
//! The editor widget's own copy (egui's `copy_text`) puts only the text there, which Word pastes
//! as a line of JSON. The picture is the one [`crate::picture`] exports, tagged with its
//! resolution, so it pastes at the drawing's size in points, as ChemDraw's does, and stays sharp
//! when printed.

use chembuider_rs::Molecule;
use chembuider_rs::config::StyleConfig;
use objc2_app_kit::{
    NSBitmapImageRep, NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString,
    NSPasteboardTypeTIFF,
};
use objc2_foundation::{NSData, NSString};

/// Put `app_text` (our own format) and a picture of `mol` on the general pasteboard.
pub fn set(mol: &Molecule, style: &StyleConfig, app_text: &str) -> Result<(), String> {
    let png = crate::picture::png(mol, style);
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
