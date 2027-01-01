//! The open text box, and what the toolbar and the keys do to it.

use super::*;

/// The toolbar's format section is part of typing a text: bold applies to the open box,
/// which stays open.
#[test]
fn the_format_section_formats_the_open_text_box() {
    use ui::format_bar::Value;

    let (mut app, _) = typing("THF");
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    on_window(&mut h, &mut app, &mut bars, |h, show| {
        h.click(t!("text_format.bold"), show)
    });
    assert!(open_box(&app).is_some(), "the text box stays open");
    assert!(open_box(&app).unwrap().contains("THF"));
    assert_eq!(text_summary(&app).bold, Value::Same(true));
}

/// The rest of the toolbar ends the text box, keeping what was typed: Save writes it.
#[test]
fn saving_from_the_toolbar_keeps_the_text_being_typed() {
    let (mut app, text) = typing("Typed THF");
    let dir = std::env::temp_dir().join(format!("odc-typed-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("typed.cdxml");
    app.docs[0].path = Some(path.clone());
    app.docs[0].format = Format::Cdxml;
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    let save = format!("{} (Ctrl+S)", t!("toolbar.save"));
    on_window(&mut h, &mut app, &mut bars, |h, show| h.click(&save, show));
    assert_eq!(open_box(&app), None);
    assert_eq!(page_text(&app, text), "Typed THF");
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("Typed THF"), "{saved}");
    assert!(!app.docs[0].is_dirty());
    std::fs::remove_dir_all(&dir).ok();
}

/// A command that does not format, such as Ctrl+S's, ends the text box first too.
#[test]
fn saving_while_typing_keeps_the_text() {
    let (mut app, text) = typing("Typed THF");
    let dir = std::env::temp_dir().join(format!("odc-typed-ctrl-s-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("typed.cdxml");
    app.docs[0].path = Some(path.clone());
    app.docs[0].format = Format::Cdxml;
    app.run(&egui::Context::default(), Command::Save);
    assert_eq!(open_box(&app), None);
    assert_eq!(page_text(&app, text), "Typed THF");
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("Typed THF")
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// Undo from the toolbar while typing takes back exactly the typing, which redo brings
/// back; the step before it stays.
#[test]
fn undoing_from_the_toolbar_takes_back_only_the_typing() {
    let mut app = app_with_one_untitled();
    let (.., text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    // The step before the typing: the caption made bold.
    app.docs[0].editor.selected_objects = [text].into();
    let ctx = egui::Context::default();
    app.run(
        &ctx,
        Command::TextFormat(chembuider_rs::widget::text_format::FormatChange::Bold(true)),
    );
    let bold = page_text(&app, text);
    assert_eq!(app.docs[0].editor.undo_stack.len(), 1);
    type_into(&mut app, text, "Typed THF");

    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    let undo = format!("{} (Ctrl+Z)", t!("toolbar.undo"));
    on_window(&mut h, &mut app, &mut bars, |h, show| h.click(&undo, show));
    assert_eq!(open_box(&app), None);
    assert_eq!(page_text(&app, text), bold, "the step before stays");
    assert_eq!(app.docs[0].editor.undo_stack.len(), 1);
    app.run(&ctx, Command::Redo);
    assert_eq!(page_text(&app, text), "Typed THF");
}

/// Escape in the size list closes the list, not the text box.
#[test]
fn escape_in_the_size_list_keeps_the_text_box() {
    let (mut app, _) = typing("Typed THF");
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    on_window(&mut h, &mut app, &mut bars, |h, show| {
        let size = h.value_pos(t!("text_format.size_default"));
        h.click_at(size, egui::PointerButton::Primary, &mut *show);
        h.hint_pos(t!("format_bar.size_input"));
        press(h, egui::Key::Escape, show);
    });
    assert_eq!(open_box(&app), Some("Typed THF"));
    assert!(!egui::Popup::is_any_open(&h.ctx));
}

/// A size typed into the size list with Enter applies to the open text box, which stays
/// open.
#[test]
fn a_size_typed_while_typing_applies_to_the_text_box() {
    use ui::format_bar::Value;

    let (mut app, _) = typing("Typed THF");
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    on_window(&mut h, &mut app, &mut bars, |h, show| {
        let size = h.value_pos(t!("text_format.size_default"));
        h.click_at(size, egui::PointerButton::Primary, &mut *show);
        let input = h.hint_pos(t!("format_bar.size_input"));
        h.click_at(input, egui::PointerButton::Primary, &mut *show);
        h.type_text("13.5", show);
    });
    assert!(open_box(&app).is_some(), "the text box stays open");
    assert!(open_box(&app).unwrap().contains("Typed THF"));
    assert_eq!(text_summary(&app).size, Value::Same(Some(13.5)));
}

/// The eyedropper in the line colour list: the next click on the canvas takes the colour of
/// the label under it for the selected bonds, as one undo step, and neither draws nor
/// selects anything; the list stays open and the eyedropper is done.
#[test]
fn the_eyedropper_picks_a_colour_from_the_canvas() {
    let mut app = app_with_one_untitled();
    let (ring, o, _) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    let purple = [147, 51, 234, 255];
    app.docs[0].editor.molecule.atom_by_id_mut(o).unwrap().color = Some(purple);
    app.docs[0].editor.selected_atoms = ring.iter().copied().collect();
    let atoms = app.docs[0].editor.molecule.atoms.len();
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    on_window(&mut h, &mut app, &mut bars, |_, _| {});
    let label = app.docs[0].editor.label_rects()[&o].center();
    on_window(&mut h, &mut app, &mut bars, |h, show| {
        h.click(t!("format.line_color"), &mut *show);
        h.click(t!("format.eyedropper"), &mut *show);
        h.click_at(label, egui::PointerButton::Primary, &mut *show);
        // Still open.
        h.pos(t!("format.eyedropper"));
    });
    let editor = &app.docs[0].editor;
    let ring_bonds: Vec<_> = editor
        .molecule
        .bonds
        .iter()
        .filter(|b| ring.contains(&b.begin) && ring.contains(&b.end))
        .map(|b| b.color)
        .collect();
    assert!(
        ring_bonds.iter().all(|c| *c == Some(purple)),
        "{ring_bonds:?}"
    );
    assert_eq!(editor.undo_stack.len(), 1);
    assert_eq!(editor.molecule.atoms.len(), atoms, "nothing drawn");
    assert_eq!(editor.selected_atoms.len(), ring.len(), "nothing selected");
    assert_eq!(bars.appearance.line.rgba, purple);
    assert!(!bars.appearance.picking());
}

/// The toolbar's colour list opens on the selected bonds' colour.
#[test]
fn the_toolbar_s_colour_list_opens_on_the_selection_s_colour() {
    let mut app = app_with_one_untitled();
    let (ring, ..) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    let green = [22, 163, 74, 255];
    for bond in app.docs[0].editor.molecule.bonds.iter_mut() {
        bond.color = Some(green);
    }
    app.docs[0].editor.selected_atoms = ring.iter().copied().collect();
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    on_window(&mut h, &mut app, &mut bars, |h, show| {
        h.click(t!("format.line_color"), &mut *show);
        h.frame(Vec::new(), &mut *show);
    });
    assert_eq!(bars.appearance.line.rgba, green);
    assert!(
        app.docs[0].editor.undo_stack.is_empty(),
        "opening changes nothing"
    );
}

/// A drag on the shadow's opacity changes the shadow of the selected structure as it goes,
/// as one undo step.
#[test]
fn a_drag_in_the_shadow_list_is_one_undo_step() {
    let mut app = app_with_one_untitled();
    let (ring, ..) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    app.docs[0].editor.selected_atoms = ring.iter().copied().collect();
    let before = app.docs[0].editor.molecule.clone();
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    on_window(&mut h, &mut app, &mut bars, |h, show| {
        h.click(t!("format.shadow"), &mut *show);
        let at = h.pos(t!("format.shadow_opacity"));
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        h.frame(vec![egui::Event::PointerMoved(at)], &mut *show);
        h.frame(vec![button(at, true)], &mut *show);
        for dx in [-20.0, -30.0, -40.0, -45.0] {
            let to = at + egui::vec2(dx, 0.0);
            h.frame(vec![egui::Event::PointerMoved(to)], &mut *show);
        }
        h.frame(vec![button(at + egui::vec2(-45.0, 0.0), false)], &mut *show);
        h.frame(Vec::new(), &mut *show);
    });
    let editor = &mut app.docs[0].editor;
    let shadow = editor.molecule.shadow_of(ring[0]).expect("a shadow");
    assert!(
        shadow.color[3] < chembuider_rs::molecule::Shadow::default().color[3],
        "{shadow:?}"
    );
    assert_eq!(editor.undo_stack.len(), 1, "one drag, one undo step");
    assert!(editor.undo());
    assert_eq!(editor.molecule, before);
}

/// Escape in a colour list, the shadow list and the "…" menu closes it, not the text box.
#[test]
fn escape_in_the_toolbar_s_menus_keeps_the_text_box() {
    let (mut app, text) = typing("Typed THF");
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    // The caption selected too, so that it has a colour to change.
    app.docs[0].editor.selected_objects = [text].into();
    for (button, inside) in [
        (t!("format.text_color"), t!("format.default_color")),
        (t!("format.shadow"), t!("format.shadow_on")),
    ] {
        on_window(&mut h, &mut app, &mut bars, |h, show| {
            h.click(button, &mut *show);
            h.pos(inside);
            press(h, egui::Key::Escape, show);
        });
        assert_eq!(open_box(&app), Some("Typed THF"), "{button}");
        assert!(!egui::Popup::is_any_open(&h.ctx));
    }

    let mut narrow = ui::appearance::tests::Harness::new();
    narrow.size = egui::vec2(720.0, 900.0);
    on_window(&mut narrow, &mut app, &mut bars, |h, show| {
        h.click(t!("format_bar.more"), &mut *show);
        h.pos(t!("text_format.bold"));
        press(h, egui::Key::Escape, show);
    });
    assert_eq!(open_box(&app), Some("Typed THF"));
    assert!(!egui::Popup::is_any_open(&narrow.ctx));
}
