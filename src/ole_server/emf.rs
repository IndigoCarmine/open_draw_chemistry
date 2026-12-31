//! The size an object's picture says it is, in its metafile's header.

use chembuider_rs::molecule::image;
use windows::Win32::Graphics::Gdi::{
    ENHMETAHEADER, GetEnhMetaFileBits, GetEnhMetaFileHeader, HENHMETAFILE, SetEnhMetaFileBits,
};

/// The size (HIMETRIC) of what `emf`, a picture of a drawing, draws at the drawing's own scale.
/// The object is made just this large: a size of any other proportions stretches the picture.
fn drawn_extent(emf: HENHMETAFILE) -> Option<(i32, i32)> {
    let mut header = ENHMETAHEADER::default();
    // SAFETY: `header` is as large as said.
    if unsafe { GetEnhMetaFileHeader(emf, size_of::<ENHMETAHEADER>() as u32, Some(&mut header)) }
        == 0
    {
        return None;
    }
    // One of its device's units is one pixel of the picture.
    let b = header.rclBounds;
    let himetric = |px: i32| (px as f32 * image::PT_PER_PX * 2540.0 / 72.0).round() as i32;
    Some((himetric(b.right - b.left), himetric(b.bottom - b.top)))
        .filter(|&(cx, cy)| cx > 0 && cy > 0)
}

/// The space ChemDraw leaves round a drawing on each side when it says how large the object is
/// (measured, 2 pt). Where it is installed Word takes the size from it, so our picture has the
/// same space: without, it would be stretched to fill it.
pub(crate) const OBJECT_MARGIN: i32 = 71;

/// A copy of `emf`, a picture of a drawing, framed as large as the drawing is with
/// [`OBJECT_MARGIN`] round it, and that size.
/// (The frame GDI gives it goes by the size the monitor claims to have, which is often not
/// true, nor in proportion.)
pub(crate) fn at_drawn_size(emf: HENHMETAFILE) -> Option<((i32, i32), HENHMETAFILE)> {
    let (cx, cy) = drawn_extent(emf)?;
    let framed = with_frame(emf, cx, cy)?;
    Some(((cx + 2 * OBJECT_MARGIN, cy + 2 * OBJECT_MARGIN), framed))
}

/// A copy of `emf` whose picture is `cx` × `cy` HIMETRIC, and [`OBJECT_MARGIN`] more on each
/// side: the frame and the reference
/// device's physical size are scaled together in the header, so the drawing (kept in device
/// units) still fills the frame. (Replaying it into a new metafile instead gave a picture
/// PowerPoint refused to paste.)
fn with_frame(emf: HENHMETAFILE, cx: i32, cy: i32) -> Option<HENHMETAFILE> {
    // ENHMETAHEADER offsets: rclFrame 24..40, szlMillimeters 80..88, nSize 4..8 and, when the
    // header is that long, szlMicrometers 100..108.
    const FRAME: usize = 24;
    const MILLIMETERS: usize = 80;
    const MICROMETERS: usize = 100;
    let size = unsafe { GetEnhMetaFileBits(emf, None) } as usize;
    let mut bits = vec![0u8; size];
    if size < MILLIMETERS + 8
        || unsafe { GetEnhMetaFileBits(emf, Some(&mut bits)) } as usize != size
    {
        return None;
    }
    let read = |bits: &[u8], at: usize| i32::from_le_bytes(bits[at..at + 4].try_into().unwrap());
    let header_size = read(&bits, 4) as usize;
    let (left, top) = (read(&bits, FRAME), read(&bits, FRAME + 4));
    let (width, height) = (read(&bits, FRAME + 8) - left, read(&bits, FRAME + 12) - top);
    if width <= 0 || height <= 0 {
        return None;
    }
    let scale = |bits: &mut [u8], at: usize, to: i32, from: i32| {
        let value = (i64::from(read(bits, at)) * i64::from(to) / i64::from(from)) as i32;
        bits[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    // Every HIMETRIC quantity scales by the same factor, so the frame keeps covering the same
    // device units.
    scale(&mut bits, FRAME, cx, width);
    scale(&mut bits, FRAME + 4, cy, height);
    let (left, top) = (read(&bits, FRAME), read(&bits, FRAME + 4));
    let m = OBJECT_MARGIN;
    for (k, edge) in [left - m, top - m, left + cx + m, top + cy + m]
        .into_iter()
        .enumerate()
    {
        bits[FRAME + 4 * k..FRAME + 4 * k + 4].copy_from_slice(&edge.to_le_bytes());
    }
    scale(&mut bits, MILLIMETERS, cx, width);
    scale(&mut bits, MILLIMETERS + 4, cy, height);
    if header_size >= MICROMETERS + 8 {
        scale(&mut bits, MICROMETERS, cx, width);
        scale(&mut bits, MICROMETERS + 4, cy, height);
    }
    let scaled = unsafe { SetEnhMetaFileBits(&bits) };
    (!scaled.is_invalid()).then_some(scaled)
}
