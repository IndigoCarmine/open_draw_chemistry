//! Copy and paste on Linux. A copy offers our own text and a picture of the structure at once
//! (see `offer`), as on macOS, so that it pastes as a picture elsewhere and as the structure here.
//!
//! arboard, which egui copies with, offers one or the other, so the copy goes out beside it: on
//! Wayland through wl-clipboard-rs, which arboard uses too, and on X11 (or XWayland, where the
//! compositor has no data-control protocol, as arboard does) from a window of our own (`x11`).
//! Either answers the programs that paste from a thread of this process, so what was copied is
//! there while the app runs; after that it is the desktop's clipboard manager that keeps it,
//! which X11 asks to be told ([`closing`]).

use wl_clipboard_rs::copy::{MimeSource, MimeType, Options, Source};

use super::offer::{Offer, PNG};

mod x11;

/// Offer `text` (our own format) and `picture`, a PNG.
pub fn set(text: String, picture: Option<Vec<u8>>) -> Result<(), String> {
    let offer = Offer { text, picture };
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        match set_wayland(&offer) {
            Ok(()) => return Ok(()),
            Err(e) => eprintln!("warn: no copy through Wayland, trying X11: {e}"),
        }
    }
    x11::set(offer).map_err(|e| e.to_string())
}

fn set_wayland(offer: &Offer) -> Result<(), wl_clipboard_rs::copy::Error> {
    let source = |bytes: &[u8], mime_type| MimeSource {
        source: Source::Bytes(bytes.into()),
        mime_type,
    };
    let picture = offer.picture.as_deref();
    let mut sources: Vec<MimeSource> = picture
        .map(|png| source(png, MimeType::Specific(PNG.to_owned())))
        .into_iter()
        .collect();
    // Under every name of a text.
    sources.push(source(offer.text.as_bytes(), MimeType::Text));
    Options::new().copy_multi(sources)
}

/// The text on the clipboard, if there is any: what Edit > Paste reads here. Ctrl+V does not
/// need it, as egui hands over the text of that key itself. Never in the tests.
#[cfg(not(test))]
pub fn text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

/// The app is closing: what it copied is handed to the clipboard manager, if there is one.
pub fn closing() {
    x11::hand_over();
}
