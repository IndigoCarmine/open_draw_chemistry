//! Copy for Office: on Windows a copy is published as an OLE data object, so a plain paste in
//! Word or PowerPoint embeds the structure as a ChemDraw object (double-click edits it), while
//! ChemDraw and this app still read the CDX / our own JSON from the same clipboard.
//!
//! The editor widget (chembuider-rs) has its own copy, which writes the formats straight to the
//! Win32 clipboard. Word pastes that as a picture (it prefers the "PNG" among them to the
//! object), so the app routes Edit > Copy, the toolbar and Ctrl+C on the canvas through [`copy`],
//! which publishes the formats the way ChemDraw does (see `clipboard`). On macOS the widget's
//! copy is text only, which Word pastes as JSON, so [`copy`] adds a picture there (see `mac`).
//! Other platforms keep the widget's copy.

//!
//! Paste goes the other way through [`paste`]: besides what the widget reads (our own JSON, the
//! CDX), it takes an embedded ChemDraw object copied in Word or PowerPoint, which reaches the
//! clipboard only as "Embed Source" (see `paste`), and keeps a CDX's arrows and text.

#[cfg(windows)]
pub(crate) mod clipboard;
#[cfg(any(windows, test))]
mod insert;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
pub mod paste;

use chembuider_rs::ChemStructEditor;

/// The status line after a successful [`copy`].
pub fn copied_message() -> &'static str {
    if cfg!(windows) {
        t!("ole.clipboard.copied_for_office")
    } else {
        t!("ole.clipboard.copied")
    }
}
/// Copy the selection (or the whole drawing when nothing is selected) to the system clipboard:
/// every format holds that and no more. `original` is the ChemDraw document the drawing was read
/// from; it goes along with the whole drawing ([`document_to_copy`]). Returns false when there is nothing to copy.
pub fn copy(editor: &ChemStructEditor, original: Option<&[u8]>, ctx: &egui::Context) -> bool {
    #[cfg(windows)]
    {
        let (Some(part), Some(text)) = (editor.copied_part(), editor.copy_to_string()) else {
            return false;
        };
        let original = document_to_copy(editor, original);
        if clipboard::set(&part, original, &editor.config.style, &text).is_ok() {
            return true;
        }
        // OLE unavailable (e.g. the thread is not an OLE apartment): the widget's own copy still
        // gives ChemDraw, pictures and paste-back.
    }
    #[cfg(not(windows))]
    let _ = original;
    #[cfg(target_os = "macos")]
    {
        let (Some(part), Some(text)) = (editor.copied_part(), editor.copy_to_string()) else {
            return false;
        };
        match mac::set(&part, &editor.config.style, &text) {
            Ok(()) => return true,
            Err(e) => eprintln!("warn: the copy has no picture: {e}"),
        }
    }
    editor.copy(ctx)
}

/// The document a copy takes along of `original`, the one the drawing was read from: all of it when
/// the whole drawing is copied, and none when a part is (a selected layout frame is one).
#[cfg_attr(not(windows), allow(dead_code))]
fn document_to_copy<'a>(editor: &ChemStructEditor, original: Option<&'a [u8]>) -> Option<&'a [u8]> {
    original.filter(|_| crate::ui::appearance::nothing_selected(editor))
}

/// The ChemDraw document on the clipboard, read as an opened file is; `None` when there is none
/// that can be read, or it draws nothing.
pub fn clipboard_document() -> Option<crate::io::Loaded> {
    #[cfg(windows)]
    {
        let clipboard = paste::Clipboard::open().ok()?;
        let cdx = clipboard.cdx().or_else(|| clipboard.embedded_cdx()?.ok())?;
        let loaded = crate::io::guarded(|| crate::io::decode(crate::io::Format::Cdx, &cdx)).ok()?;
        (!loaded.molecule.draws_nothing()).then_some(loaded)
    }
    #[cfg(not(windows))]
    None
}

/// Copy the 3D view, drawn into `object` (the model as MOL2, its look and picture): on Windows
/// an OLE object Office embeds and edits again here (see `clipboard::set_3d`), elsewhere, or
/// when OLE is unavailable, the picture. The status line, or why nothing was copied.
pub fn copy_3d(
    object: &crate::ole_server::model3d::Object3d,
    ctx: &egui::Context,
) -> Result<&'static str, String> {
    #[cfg(windows)]
    match clipboard::set_3d(object) {
        Ok(()) => return Ok(t!("ole.clipboard.copied_3d_for_office")),
        // The picture is copied instead; say why the object was not.
        Err(e) => eprintln!("warn: the 3D view was copied as a picture only: {e}"),
    }
    let pixels = object
        .pixels()
        .ok_or_else(|| t!("three_d.error.not_shown").to_owned())?;
    ctx.copy_image(egui::ColorImage::from_rgba_unmultiplied(
        [pixels.width as usize, pixels.height as usize],
        &pixels.rgba,
    ));
    Ok(t!("ole.clipboard.copied_3d_image"))
}

/// Take this frame's copy shortcut (Ctrl+C, or egui's Copy/Cut event) in a view without a text
/// field focused, on every platform: the 3D view copies itself with it. Returns whether a copy
/// was asked for.
pub fn take_view_copy_shortcut(ctx: &egui::Context) -> bool {
    if ctx.text_edit_focused() {
        return false;
    }
    ctx.input_mut(|input| {
        let before = input.events.len();
        input
            .events
            .retain(|e| !matches!(e, egui::Event::Copy | egui::Event::Cut));
        let had_event = input.events.len() != before;
        had_event | input.consume_key(egui::Modifiers::COMMAND, egui::Key::C)
    })
}

/// What the drawing's clipboard shortcut asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clip {
    /// Ctrl+C, or egui's Copy event.
    Copy,
    /// Ctrl+X, or egui's Cut event.
    Cut,
}

/// Take this frame's clipboard shortcut (Ctrl+C and Ctrl+X, and egui's Copy and Cut events)
/// away from the editor widget, which would otherwise copy on its own, without a word and
/// without cutting. Call it before the editor is shown; the app then runs Copy or Cut, as Edit >
/// Copy and Edit > Cut do. Text fields keep their shortcuts.
pub fn take_clipboard_shortcut(ctx: &egui::Context) -> Option<Clip> {
    if ctx.text_edit_focused() {
        return None;
    }
    ctx.input_mut(|input| {
        let mut asked = None;
        input.events.retain(|e| match e {
            egui::Event::Copy => {
                asked = asked.or(Some(Clip::Copy));
                false
            }
            egui::Event::Cut => {
                asked = Some(Clip::Cut);
                false
            }
            _ => true,
        });
        // The key presses are consumed even when the events were there too.
        if input.consume_key(egui::Modifiers::COMMAND, egui::Key::X) {
            asked = Some(Clip::Cut);
        }
        if input.consume_key(egui::Modifiers::COMMAND, egui::Key::C) {
            asked = asked.or(Some(Clip::Copy));
        }
        asked
    })
}

/// Paste from the system clipboard into `editor` (Edit > Paste, the toolbar and Ctrl+V on the
/// canvas). Returns whether anything was pasted, or the status line when the clipboard holds
/// an embedded object that cannot be pasted.
///
/// On Windows, in order: our own "ChemBuilder Molecule" (through the widget), the "ChemDraw
/// Interchange Format" CDX, an embedded object's `CONTENTS` ("Embed Source", which is all a
/// copy of a ChemDraw object in Word or PowerPoint carries), and last whatever else the
/// widget's paste reads (text in our format). A CDX keeps its arrows, text and tables. On
/// macOS, the pasteboard's text in our format.
///
/// What is on the clipboard comes from any program, so every reading of it is
/// [`crate::io::guarded`]: a parser's panic is a paste that failed, not the app ending.
pub fn paste(editor: &mut ChemStructEditor) -> Result<bool, String> {
    // The widget's own pastes read and insert in one call; a panic there may leave part of
    // the paste in the drawing (undoable), which is still far better than losing every tab.
    let guarded = |paste: &mut dyn FnMut() -> bool| {
        crate::io::guarded(|| Ok(paste())).map_err(|e| e.to_string())
    };
    #[cfg(windows)]
    if let Ok(clipboard) = paste::Clipboard::open() {
        if let Some(text) = clipboard.app_text()
            && guarded(&mut || editor.paste_from_string(&text))?
        {
            return Ok(true);
        }
        let mut error = None;
        // Paste a CDX, or say why it cannot be read.
        let mut paste_cdx = |cdx: Result<Vec<u8>, String>| -> Result<bool, String> {
            let bytes = cdx?;
            let loaded = crate::io::guarded(|| crate::io::decode(crate::io::Format::Cdx, &bytes))
                .map_err(|_| t!("ole.paste.cdx_unreadable").to_owned())?;
            Ok(insert::paste_drawing(editor, &loaded.molecule))
        };
        // The embedded object is read only when the CDX did not paste.
        match clipboard.cdx().map(|cdx| paste_cdx(Ok(cdx))) {
            Some(Ok(true)) => return Ok(true),
            Some(Err(message)) => error = Some(message),
            _ => {}
        }
        match clipboard
            .embedded_cdx()
            .map(|cdx| paste_cdx(cdx.map_err(|e| e.to_string())))
        {
            Some(Ok(true)) => return Ok(true),
            Some(Err(message)) => error = error.or(Some(message)),
            _ => {}
        }
        return match (guarded(&mut || editor.paste_clipboard())?, error) {
            (true, _) => Ok(true),
            (false, Some(message)) => Err(message),
            (false, None) => Ok(false),
        };
    }
    // The widget reads the clipboard itself on Windows only; on macOS its text (our format) is
    // read here, as egui gives it only to Cmd+V.
    #[cfg(target_os = "macos")]
    if let Some(text) = mac::text() {
        return guarded(&mut || editor.paste_from_string(&text));
    }
    guarded(&mut || editor.paste_clipboard())
}

/// Ctrl+V on the canvas, taken from the editor widget so that [`paste`] handles it.
///
/// On Windows the widget reads Ctrl+V straight from the keyboard (`GetAsyncKeyState`, because
/// egui turns the shortcut into a text-only event), so consuming egui's input would not stop
/// it. Instead [`take`](Self::take) sees the same key press first and, for that one frame,
/// tells the widget the window is not focused — the one condition under which it ignores the
/// key — and [`release`](Self::release) restores it after the widget has been shown.
///
/// The keyboard is only read when a frame is drawn, and egui may draw none while V is down: it
/// reads the clipboard when Ctrl+V goes down and, finding no text (what this app copies has
/// none), sends nothing. So frames keep coming while Ctrl is held, and a press is also taken
/// from egui's Paste or PasteImage event and, failing both, from the key's release (with Ctrl
/// held then or the frame before: Ctrl is often let go first). One paste per press.
#[derive(Debug, Default)]
pub struct PasteShortcut {
    /// The V key was down last frame (the press is taken once, on its way down).
    #[cfg(windows)]
    v_down: bool,
    /// Ctrl was down last frame.
    #[cfg(windows)]
    ctrl_down: bool,
    /// This press of Ctrl+V has been taken: its later signs (egui's events, its release) are not
    /// taken again. Cleared by the release.
    #[cfg(windows)]
    taken: bool,
    /// The focus was hidden this frame and must be restored.
    hidden: bool,
}

impl PasteShortcut {
    /// Call before the editor is shown; returns whether Ctrl+V was pressed on the canvas this
    /// frame. Text fields keep their own paste. On platforms other than Windows nothing is
    /// taken (the widget pastes egui's text event itself).
    pub fn take(&mut self, ctx: &egui::Context) -> bool {
        #[cfg(windows)]
        {
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
            let down = |key: i32| (unsafe { GetAsyncKeyState(key) } as u16) & 0x8000 != 0;
            let v = down(i32::from(b'V'));
            let ctrl = down(i32::from(VK_CONTROL.0));
            if ctrl {
                ctx.request_repaint_after(std::time::Duration::from_millis(15));
            }
            let os_press = v && !self.v_down && ctrl;
            self.v_down = v;
            let pressed = self.take_signs(ctx, os_press, ctrl || self.ctrl_down);
            self.ctrl_down = ctrl;
            self.take_press(ctx, pressed)
        }
        #[cfg(not(windows))]
        {
            self.take_press(ctx, false)
        }
    }

    /// Whether this frame shows a new press of Ctrl+V: `os_press`, the keyboard's own, or egui's
    /// Paste / PasteImage event, or V's release with Ctrl held then or `ctrl_recent` (held this
    /// frame or the last) when neither was seen for the press (see the type's documentation).
    /// The events are taken, so nothing else pastes them. Not while a text field has the
    /// keyboard: its paste is its own.
    #[cfg(windows)]
    fn take_signs(&mut self, ctx: &egui::Context, os_press: bool, ctrl_recent: bool) -> bool {
        if ctx.text_edit_focused() || !ctx.input(|i| i.focused) {
            return false;
        }
        let (event, release) = ctx.input_mut(|i| {
            let before = i.events.len();
            i.events
                .retain(|e| !matches!(e, egui::Event::Paste(_) | egui::Event::PasteImage(_)));
            let release = i.events.iter().any(|e| {
                matches!(e, egui::Event::Key { key: egui::Key::V, pressed: false, modifiers, .. }
                    if modifiers.command || ctrl_recent)
            });
            (i.events.len() != before, release)
        });
        let pressed = os_press || ((event || release) && !self.taken);
        if os_press || event {
            self.taken = true;
        }
        if release {
            self.taken = false;
        }
        pressed
    }

    /// The part of [`take`](Self::take) after the keyboard is read (testable without one).
    fn take_press(&mut self, ctx: &egui::Context, pressed: bool) -> bool {
        if !pressed || ctx.text_edit_focused() || !ctx.input(|i| i.focused) {
            return false;
        }
        ctx.input_mut(|i| i.focused = false);
        self.hidden = true;
        true
    }

    /// Call after the editor is shown: gives the window its focus back.
    pub fn release(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.hidden) {
            ctx.input_mut(|i| i.focused = true);
        }
    }
}

#[cfg(test)]
mod shortcut_tests {
    use super::*;

    /// The document goes along with a copy of the whole drawing only.
    #[test]
    fn a_selected_frame_is_copied_without_the_whole_document() {
        use chembuider_rs::molecule::LayoutKind;
        let (mut editor, id) = crate::ui::layout_panel::tests::framed(3, LayoutKind::Row);
        let document = Some(&b"the document"[..]);
        assert_eq!(editor.selected_layout().map(|f| f.id), Some(id));
        assert_eq!(document_to_copy(&editor, document), None, "a frame");
        editor.select_layout(id);
        editor.selected_atoms.insert(editor.molecule.atoms[0].id);
        assert_eq!(document_to_copy(&editor, document), None, "an atom");
        editor.selected_atoms.clear();
        assert!(editor.remove_layout(id));
        assert_eq!(document_to_copy(&editor, document), document, "nothing");
    }

    #[test]
    fn the_views_copy_shortcut_is_taken_on_every_platform() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            events: vec![egui::Event::Copy],
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            assert!(take_view_copy_shortcut(ui.ctx()));
            assert!(!take_view_copy_shortcut(ui.ctx()), "taken once");
        });
        output.textures_delta.clear();
    }

    #[test]
    fn a_press_hides_the_focus_from_the_widget_for_one_frame() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            focused: true,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx();
            let mut shortcut = PasteShortcut::default();
            assert!(!shortcut.take_press(ctx, false));
            assert!(ctx.input(|i| i.focused));
            assert!(shortcut.take_press(ctx, true));
            assert!(!ctx.input(|i| i.focused), "the widget must not paste too");
            shortcut.release(ctx);
            assert!(ctx.input(|i| i.focused));
            // Without the focus (another window has it) nothing is pasted.
            ctx.input_mut(|i| i.focused = false);
            assert!(!shortcut.take_press(ctx, true));
            shortcut.release(ctx);
            assert!(!ctx.input(|i| i.focused));
        });
        output.textures_delta.clear();
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn frame_with(events: Vec<egui::Event>, mut run: impl FnMut(&egui::Context)) {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| run(ui.ctx()));
        output.textures_delta.clear();
    }

    /// Ctrl+V is taken once per press from whichever sign of it the frame shows: the keyboard,
    /// egui's paste events (taken away from the widget), or the release alone when the press
    /// went unseen; not while a text field has the keyboard.
    #[test]
    fn a_paste_is_taken_once_per_press_from_any_sign_of_it() {
        let ctrl = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
        let release = egui::Event::Key {
            key: egui::Key::V,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: ctrl,
        };
        let image = egui::Event::PasteImage(std::sync::Arc::new(egui::ColorImage::filled(
            [1, 1],
            egui::Color32::WHITE,
        )));
        let mut shortcut = PasteShortcut::default();
        let mut frame = |events: Vec<egui::Event>, os_press: bool, ctrl_recent: bool| {
            let ctx = egui::Context::default();
            let input = egui::RawInput {
                events,
                focused: true,
                ..Default::default()
            };
            let mut taken = None;
            let mut output = ctx.run_ui(input, |ui| {
                let pressed = shortcut.take_signs(ui.ctx(), os_press, ctrl_recent);
                let left = ui.ctx().input(|i| {
                    i.events
                        .iter()
                        .any(|e| matches!(e, egui::Event::Paste(_) | egui::Event::PasteImage(_)))
                });
                taken = Some((pressed, left));
            });
            output.textures_delta.clear();
            taken.unwrap()
        };
        // The picture egui read on the press: taken, and its release adds nothing.
        assert_eq!(frame(vec![image.clone()], false, false), (true, false));
        assert_eq!(frame(vec![release.clone()], false, false), (false, false));
        // Only the release seen: that is the press.
        assert_eq!(frame(vec![release.clone()], false, false), (true, false));
        // The keyboard's press, with egui's text event in the same frame: one paste.
        let text = egui::Event::Paste("CCO".into());
        assert_eq!(frame(vec![text], true, false), (true, false));
        assert_eq!(frame(Vec::new(), false, false), (false, false));
        assert_eq!(frame(vec![release.clone()], false, false), (false, false));
        // A held key repeats egui's events: still the one paste.
        assert_eq!(frame(vec![image.clone()], false, false), (true, false));
        assert_eq!(frame(vec![image], false, false), (false, false));
        assert_eq!(frame(vec![release], false, false), (false, false));
        // Ctrl let go before V: V's release comes without Ctrl, but Ctrl was held the frame
        // before, so that is the press; without Ctrl anywhere near, a V alone pastes nothing.
        let plain_release = egui::Event::Key {
            key: egui::Key::V,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(
            frame(vec![plain_release.clone()], false, true),
            (true, false)
        );
        assert_eq!(frame(vec![plain_release], false, false), (false, false));
    }

    #[test]
    fn copy_and_cut_events_are_taken_from_the_editor() {
        for (event, clip) in [
            (egui::Event::Copy, Clip::Copy),
            (egui::Event::Cut, Clip::Cut),
        ] {
            frame_with(vec![event], |ctx| {
                assert_eq!(take_clipboard_shortcut(ctx), Some(clip));
                // Nothing left for the widget to copy over ours.
                assert!(!ctx.input(|i| {
                    i.events
                        .iter()
                        .any(|e| matches!(e, egui::Event::Copy | egui::Event::Cut))
                }));
                assert_eq!(take_clipboard_shortcut(ctx), None);
            });
        }
    }

    /// Pastes the clipboard into an empty editor with [`paste`], as Edit > Paste does (e.g.
    /// after copying an object in Word), and prints what arrived.
    ///   cargo test --lib ole::tests::paste_live_clipboard_into_editor -- --ignored --nocapture
    #[test]
    #[ignore = "reads the system clipboard"]
    fn paste_live_clipboard_into_editor() {
        let mut editor = ChemStructEditor::default();
        match paste(&mut editor) {
            Ok(pasted) => println!(
                "pasted={pasted} atoms={} bonds={} objects={} undo={}",
                editor.molecule.atoms.len(),
                editor.molecule.bonds.len(),
                editor.molecule.objects.len(),
                editor.undo_stack.len()
            ),
            Err(message) => println!("error={message}"),
        }
    }

    #[test]
    fn other_input_is_left_alone() {
        frame_with(vec![egui::Event::Text("c".into())], |ctx| {
            assert_eq!(take_clipboard_shortcut(ctx), None);
            assert_eq!(ctx.input(|i| i.events.len()), 1);
        });
    }
}
