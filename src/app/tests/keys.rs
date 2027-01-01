//! The keys, the clipboard and the window's focus.

use super::*;
use crate::app::OpenDrawApp;
use crate::app::frame::editor_canvas;
use crate::app::zoom::ui_zoom_keys;

/// Ctrl+C (Cmd+C) on the canvas copies as Edit > Copy does, so it reports to the status bar
/// too.
#[test]
fn the_copy_shortcut_on_the_canvas_is_the_copy_command() {
    let mut app = app_with_one_untitled();
    let mut h = ui::appearance::tests::Harness::new();
    let mut appearance = ui::appearance::Appearance::default();
    let mut context_atom = None;
    let mut out = Vec::new();
    let doc = &mut app.docs[0];
    let mut show =
        |ui: &mut egui::Ui| editor_canvas(ui, doc, &mut context_atom, &mut appearance, &mut out);
    h.frame(vec![egui::Event::Copy], &mut show);
    assert_eq!(out, [Command::Copy]);
}

/// The drawing's shortcuts and commands do not reach the hidden drawing from the 3D or
/// assembly view: Ctrl+K (cleanup) is the editor's, read on its canvas, which only the
/// drawing shows, and a cleanup command from there is ignored; Ctrl+0 frames the model
/// there instead of fitting the drawing.
#[test]
fn drawing_shortcuts_do_not_act_outside_the_drawing() {
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    for view in ViewMode::ALL {
        let mut out = Vec::new();
        let input = egui::RawInput {
            events: vec![key(egui::Key::K), key(egui::Key::Num0)],
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |_| ui::app_keys::take_app_keys(&ctx, view, &mut out));
        output.textures_delta.clear();
        let expected = if view.is_drawing() {
            // The editor's own, on its canvas.
            vec![]
        } else {
            vec![Command::FitView]
        };
        assert_eq!(out, expected, "{view:?}");
    }

    let before = app.docs[0].editor.molecule.clone();
    for view in [ViewMode::ThreeD, ViewMode::Assembly] {
        app.view = view;
        app.run(&ctx, Command::ToggleCleanup);
        app.run(&ctx, Command::FitView);
        assert!(!app.docs[0].editor.is_cleaning(), "{view:?}");
        assert!(!app.menu_state().can_fit, "nothing shown in {view:?}");
    }
    assert_eq!(app.docs[0].editor.molecule, before);
    app.view = ViewMode::TwoD;
    app.run(&ctx, Command::ToggleCleanup);
    assert!(app.docs[0].editor.is_cleaning());
    app.run(&ctx, Command::ToggleCleanup);
}

/// Escape clears the drawing's selection, as it does in the 3D and assembly views, however
/// it was selected and wherever the pointer is; the Escape that closes the canvas's menu
/// only closes the menu.
#[test]
fn escape_clears_the_drawing_s_selection() {
    let mut app = app_with_one_untitled();
    let [c1, c2, ..] = draw_two_molecules(&mut app);
    let mut w = Window::new(app);
    w.app.docs[0].editor.selected_atoms = [c1, c2].into();
    w.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(w.app.docs[0].editor.selected_atoms.is_empty());

    // Selected on the canvas by a Ctrl+drag over everything, the pointer still on it.
    for tool in [chembuider_rs::Tool::Select, chembuider_rs::Tool::Bond] {
        w.app.docs[0].editor.set_tool(tool.clone());
        let ctrl = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
        w.drag(egui::pos2(150.0, 150.0), egui::pos2(1000.0, 850.0), ctrl);
        assert!(!w.app.docs[0].editor.selected_atoms.is_empty(), "{tool:?}");
        w.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(w.app.docs[0].editor.selected_atoms.is_empty(), "{tool:?}");
    }

    // With the canvas's menu open, Escape closes the menu and leaves the selection; the next
    // one clears it.
    w.app.docs[0].editor.selected_atoms = [c1, c2].into();
    w.right_click(egui::pos2(900.0, 700.0));
    assert!(
        egui::Popup::is_any_open(&w.h.ctx),
        "the canvas menu is open"
    );
    assert_eq!(
        w.app.docs[0].editor.selected_atoms.len(),
        2,
        "kept by the right click"
    );
    w.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!egui::Popup::is_any_open(&w.h.ctx), "the menu closed");
    assert_eq!(w.app.docs[0].editor.selected_atoms.len(), 2);
    w.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(w.app.docs[0].editor.selected_atoms.is_empty());
}

/// The app's own keys with every modifier: the commands they give in each view, and what
/// they do to the UI scale.
#[test]
fn the_app_s_keys_do_as_recorded() {
    use crate::ui::tests::{chords, key_script};
    use chembuider_rs::feel::check;
    let mut traces = Vec::new();
    for view in [ViewMode::TwoD, ViewMode::ThreeD, ViewMode::Assembly] {
        for (name, modifiers, key) in chords() {
            let states = key_script(modifiers, key, |ui| {
                let mut out = Vec::new();
                ui::app_keys::take_app_keys(ui.ctx(), view, &mut out);
                ui_zoom_keys(ui.ctx());
                format!("{out:?} scale {:.4}", ui.ctx().zoom_factor())
            });
            traces.push((format!("{name} in {view:?}"), states));
        }
    }
    let file = "tests/data/feel/app_keys.txt";
    check(env!("CARGO_MANIFEST_DIR"), file, &traces);
}

/// Ctrl+0 fits the view, in every view, and no longer puts the UI scale back to 100%;
/// Ctrl++ (Ctrl+=) and Ctrl+- still scale the UI, and View ▸ UI at 100% resets it. The
/// scale is remembered.
#[test]
fn ctrl_0_fits_the_view_and_keeps_the_ui_scale() {
    use egui::{Key, Modifiers};
    let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    let mut w = Window::new(app);
    w.h.ctx.set_zoom_factor(1.5);
    w.frame(Vec::new());
    w.frame(Vec::new());
    assert_eq!(w.app.ui_zoom, 1.5);

    // The drawing, zoomed far in, is fitted again.
    w.app.docs[0].editor.zoom = 40.0;
    w.key(Key::Num0, ctrl);
    for _ in 0..3 {
        w.frame(Vec::new());
    }
    assert!(w.app.docs[0].editor.zoom < 40.0, "on its way to the fit");
    assert_eq!((w.h.ctx.zoom_factor(), w.app.ui_zoom), (1.5, 1.5));
    for view in [ViewMode::ThreeD, ViewMode::Assembly] {
        w.app.view = view;
        w.key(Key::Num0, ctrl);
        assert_eq!(
            (w.h.ctx.zoom_factor(), w.app.ui_zoom),
            (1.5, 1.5),
            "{view:?}"
        );
    }

    w.app.view = ViewMode::TwoD;
    for (key, zoom) in [
        (Key::Equals, 1.6),
        (Key::Plus, 1.7),
        (Key::Minus, 1.6),
        (Key::Minus, 1.5),
    ] {
        w.key(key, ctrl);
        assert_eq!(
            (w.h.ctx.zoom_factor(), w.app.ui_zoom),
            (zoom, zoom),
            "{key:?}"
        );
    }

    // A menu item's label ends with its shortcut (here none).
    let reset = format!("{} ", t!("menu.view.ui_reset"));
    w.click(t!("menu.view.title"));
    assert!(w.h.enabled(&reset));
    w.click(&reset);
    w.frame(Vec::new());
    assert_eq!((w.h.ctx.zoom_factor(), w.app.ui_zoom), (1.0, 1.0));
    w.click(t!("menu.view.title"));
    assert!(!w.h.enabled(&reset), "already at 100%");
}

/// macOS's Cmd as egui reports it there.
pub(super) const CMD: egui::Modifiers = egui::Modifiers {
    mac_cmd: true,
    command: true,
    ..egui::Modifiers::NONE
};

/// All that the window names with a shortcut: the menus' items, the toolbar's buttons, and
/// the tips of those that show theirs only when hovered.
pub(super) fn names_with_shortcuts(os: egui::os::OperatingSystem) -> Vec<String> {
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    // Something to undo and something to redo.
    let editor = &mut app.docs[0].editor;
    for x in [20.0, 30.0] {
        editor.push_undo();
        editor.molecule.add_atom("C".to_owned(), [x, 0.0], 0);
    }
    assert!(editor.undo());
    let mut w = Window::on(os, app);
    let mut seen = w.h.labels();
    for menu in [
        t!("menu.file.title"),
        t!("menu.edit.title"),
        t!("menu.view.title"),
        t!("menu.structure.title"),
        t!("menu.reaction.title"),
    ] {
        w.click(menu);
        seen.extend(w.h.labels());
        w.click(menu);
    }
    for button in [
        t!("text_format.bold"),
        t!("text_format.italic"),
        t!("toolbar.fit"),
    ] {
        let at = w.h.pos(button);
        w.frame(vec![egui::Event::PointerMoved(at)]);
        for _ in 0..60 {
            w.frame(Vec::new());
        }
        seen.extend(w.h.labels());
    }
    seen.retain(|n| n.contains("Ctrl") || n.contains('⌘'));
    seen.sort();
    seen.dedup();
    seen
}

/// On macOS every shortcut in the menus and tips is written as it writes them; elsewhere
/// as it always was.
#[test]
fn shortcuts_are_named_as_the_system_does() {
    use egui::os::OperatingSystem::{Mac, Nix, Windows};
    // What it names, the shortcut, and that on macOS.
    let item = |label: &str, keys: &str| format!("{label} {keys}");
    let tip = |label: &str, keys: &str| format!("{label} ({keys})");
    let expected = |mac: bool| {
        let of = |keys, on_mac| if mac { on_mac } else { keys };
        let (undo, redo) = (of("Ctrl+Z", "⌘Z"), of("Ctrl+Y", "⇧⌘Z"));
        let mut names = vec![
            item(t!("menu.file.new"), of("Ctrl+N", "⌘N")),
            item(t!("menu.file.open"), of("Ctrl+O", "⌘O")),
            item(t!("menu.file.save"), of("Ctrl+S", "⌘S")),
            item(t!("menu.file.save_as"), of("Ctrl+Shift+S", "⇧⌘S")),
            item(t!("menu.file.close"), of("Ctrl+W", "⌘W")),
            item(t!("menu.edit.undo"), undo),
            item(t!("menu.edit.redo"), redo),
            item(t!("menu.edit.cut"), of("Ctrl+X", "⌘X")),
            item(t!("menu.edit.copy"), of("Ctrl+C", "⌘C")),
            item(t!("menu.edit.paste"), of("Ctrl+V", "⌘V")),
            item(t!("menu.view.fit"), of("Ctrl+0", "⌘0")),
            item(t!("menu.view.ui_larger"), of("Ctrl++", "⌘+")),
            item(t!("menu.view.ui_smaller"), of("Ctrl+-", "⌘-")),
            item(t!("menu.structure.rotate"), of("Ctrl+R", "⌘R")),
            item(t!("menu.structure.flip"), of("Ctrl+Shift+F", "⇧⌘F")),
            item(t!("menu.structure.rotate_3d"), of("Ctrl+4", "⌘4")),
            item(
                t!("menu.reaction.apply_mechanism"),
                of("Ctrl+Enter", "⌘Enter"),
            ),
            tip(t!("toolbar.new"), of("Ctrl+N", "⌘N")),
            tip(t!("toolbar.open"), of("Ctrl+O", "⌘O")),
            tip(t!("toolbar.save"), of("Ctrl+S", "⌘S")),
            tip(t!("toolbar.undo"), undo),
            tip(t!("toolbar.redo"), redo),
            tip(t!("toolbar.fit_drawing_tip"), of("Ctrl+0", "⌘0")),
            tip(t!("text_format.bold"), of("Ctrl+B", "⌘B")),
            tip(t!("text_format.italic"), of("Ctrl+I", "⌘I")),
            t!("text_format.symbol_tip").to_owned(),
        ];
        names.sort();
        names
    };
    for (os, mac) in [(Nix, false), (Windows, false), (Mac, true)] {
        let names = names_with_shortcuts(os);
        assert_eq!(names, expected(mac), "{os:?}");
        assert_eq!(names.iter().any(|n| n.contains("Ctrl")), !mac);
    }
}

/// The shortcuts named on macOS work with its Cmd key.
#[test]
fn cmd_gives_the_shortcuts_named_on_macos() {
    use egui::{Key, Modifiers};
    let shift_cmd = CMD | Modifiers::SHIFT;
    let mut app = app_with_one_untitled();
    let atoms = draw_two_molecules(&mut app);
    let dir = std::env::temp_dir().join(format!("odc-cmd-s-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cmd.cdxml");
    app.docs[0].path = Some(path.clone());
    app.docs[0].format = Format::Cdxml;
    let mut w = Window::on(egui::os::OperatingSystem::Mac, app);
    let count = |w: &Window| w.app.docs[0].editor.molecule.atoms.len();

    w.key(Key::S, CMD);
    assert!(path.exists(), "⌘S");
    std::fs::remove_dir_all(&dir).ok();

    let editor = &mut w.app.docs[0].editor;
    editor.push_undo();
    editor.molecule.add_atom("C".to_owned(), [20.0, 0.0], 0);
    w.key(Key::Z, CMD);
    assert_eq!(count(&w), 5, "⌘Z");
    w.key(Key::Z, shift_cmd);
    assert_eq!(count(&w), 6, "⇧⌘Z");

    w.key(Key::Num4, CMD);
    assert_eq!(
        w.app.docs[0].editor.tool,
        chembuider_rs::Tool::Rotate3D,
        "⌘4"
    );
    w.key(Key::Num1, CMD);

    // The first molecule less its oxygen: one bond leaves it.
    w.app.docs[0].editor.selected_atoms = atoms[..2].iter().copied().collect();
    let at = |w: &Window| {
        let mol = &w.app.docs[0].editor.molecule;
        atoms.map(|id| mol.atom_by_id(id).unwrap().pos)
    };
    let before = at(&w);
    w.key(Key::F, shift_cmd);
    assert_ne!(at(&w), before, "⇧⌘F");

    let scale = w.h.ctx.zoom_factor();
    w.key(Key::Plus, CMD);
    assert!(w.h.ctx.zoom_factor() > scale, "⌘+");
    w.key(Key::Minus, CMD);
    assert_eq!(w.h.ctx.zoom_factor(), scale, "⌘-");

    w.app.docs[0].editor.zoom = 40.0;
    w.key(Key::Num0, CMD);
    for _ in 0..3 {
        w.frame(Vec::new());
    }
    assert!(w.app.docs[0].editor.zoom < 40.0, "⌘0");

    w.key(Key::N, CMD);
    assert_eq!(w.app.docs.len(), 2, "⌘N");
    w.key(Key::W, CMD);
    assert_eq!(w.app.docs.len(), 1, "⌘W");
}

/// In the 3D view, ⌘Z and ⇧⌘Z take back and redo the model's hand edits.
#[test]
fn cmd_undoes_and_redoes_in_the_viewers() {
    let ctx = egui::Context::default();
    let pressed = |modifiers| {
        let mut keys = crate::input::ViewerKeys::default();
        let events = vec![egui::Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }];
        let raw = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| keys = crate::input::ViewerKeys::take(ui.ctx()));
        output.textures_delta.clear();
        (keys.undo, keys.redo)
    };
    assert_eq!(pressed(CMD), (true, false));
    assert_eq!(pressed(CMD | egui::Modifiers::SHIFT), (false, true));
}

/// Ctrl+V (Cmd+V) with `text` on the clipboard, as egui tells of it. On Windows the paste
/// reads the clipboard itself, and the key's release, with Ctrl still held, ends the press.
pub(super) fn press_paste(w: &mut Window, text: &str) {
    crate::ole::injected::set(text);
    w.app.status.clear();
    w.frame(vec![egui::Event::Paste(text.to_owned())]);
    w.frame(vec![egui::Event::Key {
        key: egui::Key::V,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    }]);
    w.frame(Vec::new());
}

/// Edit > Paste with `text` on the clipboard.
pub(super) fn choose_paste(w: &mut Window, text: &str) {
    crate::ole::injected::set(text);
    w.app.status.clear();
    w.click(t!("menu.edit.title"));
    w.click(&format!("{} Ctrl+V", t!("menu.edit.paste")));
    w.frame(Vec::new());
}

/// A SMILES pasted by the key or from the menu is drawn, in view, as one undo step, and the
/// status bar says so, and what of it is not drawn.
#[test]
fn a_pasted_smiles_is_drawn() {
    for paste in [press_paste, choose_paste] {
        let mut w = Window::new(app_with_one_untitled());
        paste(&mut w, "O=C1NC(=O)c2ccccc2N1\n");
        let editor = &w.app.docs[0].editor;
        assert_eq!(editor.molecule.atoms.len(), 12);
        assert_eq!(editor.selected_atoms.len(), 12);
        assert_eq!(w.app.status, t!("app.status.pasted_smiles"));

        paste(&mut w, "C[C@H](N)C(=O)O");
        assert_eq!(w.app.docs[0].editor.molecule.atoms.len(), 18);
        let stereo = t!("app.status.not_drawn_stereo");
        assert!(w.app.status.contains(stereo), "{}", w.app.status);

        // What is no SMILES changes nothing, and is said as it always was.
        for text in ["hello", "CCO ethanol", "CCO\nCCC", "CC>>CO"] {
            paste(&mut w, text);
            assert_eq!(w.app.docs[0].editor.molecule.atoms.len(), 18, "{text:?}");
            assert_eq!(w.app.status, t!("app.status.no_structure_on_clipboard"));
        }

        let editor = &mut w.app.docs[0].editor;
        assert!(editor.undo());
        assert_eq!(editor.molecule.atoms.len(), 12, "one step each");
        assert!(editor.undo());
        assert!(editor.molecule.atoms.is_empty());
        assert!(!editor.undo());
    }
}

/// What was copied here is pasted as it was drawn, by the key and from the menu.
#[test]
fn a_pasted_drawing_is_as_it_was_copied() {
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    let copied = app.docs[0].editor.copy_to_string().unwrap();
    for paste in [press_paste, choose_paste] {
        let mut w = Window::new(app_with_one_untitled());
        paste(&mut w, &copied);
        let drawn = &app.docs[0].editor.molecule;
        let pasted = &w.app.docs[0].editor.molecule;
        assert!(chembuider_rs::molecule::canonical::is_isomorphic(
            drawn, pasted
        ));
        let from =
            |mol: &chembuider_rs::Molecule, k: usize| mol.atoms[k].pos[0] - mol.atoms[0].pos[0];
        for k in 0..5 {
            assert!((from(drawn, k) - from(pasted, k)).abs() < 1e-4);
        }
        assert_eq!(w.app.status, t!("app.status.pasted"));
    }
}

/// Text pasted while something is typed goes there: a text, an atom's label, the angle, a
/// table's cell, or a field of the window's own.
#[test]
fn a_smiles_pasted_into_a_field_stays_text() {
    use chembuider_rs::molecule::ArrowKind;
    use chembuider_rs::reaction::edit::CellRef;
    use chembuider_rs::reaction::table::BlockKind;
    use chembuider_rs::widget::TableCellEdit;

    /// Paste into what is open in `w`, which draws nothing.
    fn paste(w: &mut Window) {
        w.frame(Vec::new());
        w.frame(Vec::new());
        let atoms = w.app.docs[0].editor.molecule.atoms.len();
        press_paste(w, "CCO");
        assert_eq!(w.app.docs[0].editor.molecule.atoms.len(), atoms);
        assert_eq!(w.app.status, "");
    }

    let (app, text) = typing("Typed ");
    let mut w = Window::new(app);
    paste(&mut w);
    assert!(open_box(&w.app).unwrap().contains("CCO"));
    w.app.docs[0].editor.commit_text_edit();
    assert!(page_text(&w.app, text).contains("CCO"));

    // The window's own: the size of the text's letters.
    w.app.docs[0].editor.selected_objects = [text].into();
    w.frame(Vec::new());
    w.frame(Vec::new());
    let size = w.h.value_pos(t!("text_format.size_default"));
    let click = |w: &mut Window, pos| {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        w.frame(vec![egui::Event::PointerMoved(pos)]);
        w.frame(vec![button(true)]);
        w.frame(vec![button(false)]);
        w.frame(Vec::new());
    };
    click(&mut w, size);
    let input = w.h.hint_pos(t!("format_bar.size_input"));
    click(&mut w, input);
    assert!(w.h.ctx.text_edit_focused());
    paste(&mut w);

    let mut app = app_with_one_untitled();
    let [c, ..] = draw_two_molecules(&mut app);
    app.docs[0].editor.label_edit = Some((c, "N".to_owned()));
    let mut w = Window::new(app);
    paste(&mut w);
    let label = w.app.docs[0].editor.label_edit.clone();
    assert!(label.unwrap().1.contains("CCO"));

    let mut app = app_with_one_untitled();
    let atoms = draw_two_molecules(&mut app);
    app.docs[0].editor.selected_atoms = atoms[..3].iter().copied().collect();
    assert!(app.docs[0].editor.open_rotate_input());
    let mut w = Window::new(app);
    paste(&mut w);
    assert!(w.app.docs[0].editor.is_rotate_input_open());

    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    let mol = &mut app.docs[0].editor.molecule;
    mol.add_arrow([4.0, 0.0], [8.0, 0.0], ArrowKind::Reaction);
    let mut w = Window::new(app);
    w.app
        .run(&egui::Context::default(), Command::InsertReactionTable);
    w.frame(Vec::new());
    w.frame(Vec::new());
    let editor = &mut w.app.docs[0].editor;
    let mut tables = editor.molecule.objects.iter().filter_map(|o| o.as_table());
    let id = tables.next().expect("a table").id;
    let cells = (0..20).map(|row| CellRef::new(BlockKind::Reactants, 0, row));
    let cell = cells.into_iter().find(|c| c.field().is_some()).unwrap();
    editor.table_edit = Some(TableCellEdit {
        id,
        cell,
        text: String::new(),
        error: None,
    });
    paste(&mut w);
    let typed = w.app.docs[0].editor.table_edit.as_ref().unwrap();
    assert!(typed.text.contains("CCO"));
}

/// In the assembly view, Escape clears the selection and Delete (or Backspace) removes the
/// selected molecules, from the keyboard as the window gets it.
#[test]
fn escape_and_delete_act_on_the_assembly_s_selection() {
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    app.run(&ctx, Command::CreateAssembly);
    app.docs[0]
        .assembly
        .edit(|d| d.steps.push(crate::assembly::Step::new_ring()));
    let mut w = Window::new(app);
    let assembly = |w: &mut Window| w.app.docs[0].assembly.built().unwrap().molecule_count();
    let count = assembly(&mut w);
    assert!(count > 2);

    w.app.docs[0].assembly.select(Some(0));
    w.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(w.app.docs[0].assembly.selection().is_empty());

    for (key, left) in [
        (egui::Key::Delete, count - 1),
        (egui::Key::Backspace, count - 3),
    ] {
        w.app.docs[0].assembly.select(Some(0));
        if key == egui::Key::Backspace {
            w.app.docs[0].assembly.add_to_selection([1]);
        }
        w.key(key, egui::Modifiers::NONE);
        assert_eq!(assembly(&mut w), left, "{key:?}");
    }
}

/// Copy acts on the view shown: in the 3D and assembly views Edit ▸ Copy, Ctrl+C and
/// Ctrl+X copy that view (here, without a GPU, they say so), never the hidden drawing, and
/// Copy is greyed out with nothing shown; Paste, which would change the hidden drawing, is
/// greyed out there.
/// The focus egui missed as the window opened is the window's own.
#[test]
fn the_window_has_the_focus_it_opened_with() {
    let mut app = OpenDrawApp::default();
    let mut focused_with = |window: Option<bool>, egui_says: bool| {
        let mut raw = egui::RawInput {
            focused: egui_says,
            ..Default::default()
        };
        raw.viewports.entry(raw.viewport_id).or_default().focused = window;
        eframe::App::raw_input_hook(&mut app, &egui::Context::default(), &mut raw);
        raw.focused
    };
    assert!(focused_with(Some(true), false));
    assert!(!focused_with(Some(false), false));
    assert!(!focused_with(None, false));
    assert!(focused_with(None, true));
}

#[test]
fn copy_acts_on_the_view_shown_and_paste_only_in_the_drawing() {
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    let mut w = Window::new(app);
    let (copy, paste) = (t!("menu.edit.copy"), t!("menu.edit.paste"));
    // Whether Copy and Paste are enabled in the Edit menu (their labels end with the key).
    let edit_menu = |w: &mut Window| {
        w.click(t!("menu.edit.title"));
        let found = (
            w.h.enabled(&format!("{copy} Ctrl+C")),
            w.h.enabled(&format!("{paste} Ctrl+V")),
        );
        w.key(egui::Key::Escape, egui::Modifiers::NONE);
        found
    };
    assert_eq!(edit_menu(&mut w), (true, true), "the drawing");
    for view in [ViewMode::ThreeD, ViewMode::Assembly] {
        w.app.view = view;
        w.frame(Vec::new());
        assert_eq!(
            edit_menu(&mut w),
            (false, false),
            "{view:?} without anything shown"
        );
    }

    let drawing = w.app.docs[0].editor.molecule.clone();
    w.app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    w.app.run(&ctx, Command::CreateAssembly);
    let no_gpu = t!("three_d.error.no_gpu");
    for view in [ViewMode::ThreeD, ViewMode::Assembly] {
        w.app.view = view;
        w.frame(Vec::new());
        assert_eq!(edit_menu(&mut w), (true, false), "{view:?}");
        w.click(t!("menu.edit.title"));
        w.click(&format!("{copy} Ctrl+C"));
        assert_eq!(w.app.status, no_gpu, "{view:?}: Edit > Copy");
        w.app.status.clear();
        w.key(
            egui::Key::C,
            egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
        );
        assert_eq!(w.app.status, no_gpu, "{view:?}: Ctrl+C");
        // Ctrl+X reaches the app as the platform's cut.
        w.app.status.clear();
        w.frame(vec![egui::Event::Cut]);
        assert_eq!(w.app.status, no_gpu, "{view:?}: Ctrl+X");
    }
}

/// In the drawing, Ctrl+C copies as Edit > Copy does and says so; Ctrl+X cuts: it copies the
/// selection and deletes it, one undo step, and without a selection says there is nothing
/// to cut and changes nothing.
#[test]
fn ctrl_c_copies_and_ctrl_x_cuts_in_the_drawing() {
    let mut app = app_with_one_untitled();
    let mol = &mut app.docs[0].editor.molecule;
    let a = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
    let b = mol.add_atom("O".to_owned(), [1.5, 0.0], 0);
    let c = mol.add_atom("N".to_owned(), [3.0, 0.0], 0);
    mol.add_bond(a, b, chembuider_rs::BondOrder::Single);
    mol.add_bond(b, c, chembuider_rs::BondOrder::Single);
    let mut w = Window::new(app);
    assert!(w.app.view.is_drawing());

    // Nothing selected: Ctrl+X cuts nothing, Ctrl+C copies the whole drawing.
    w.frame(vec![egui::Event::Cut]);
    assert_eq!(w.app.status, t!("app.status.nothing_to_cut"));
    assert_eq!(w.app.docs[0].editor.molecule.atoms.len(), 3);
    w.frame(vec![egui::Event::Copy]);
    assert_eq!(w.app.status, crate::ole::copied_message());

    // The nitrogen selected: Ctrl+X takes it away, and undo brings it back.
    w.app.docs[0].editor.selected_atoms.insert(c);
    w.app.status.clear();
    w.frame(vec![egui::Event::Cut]);
    assert_eq!(w.app.status, t!("app.status.cut"));
    let editor = &w.app.docs[0].editor;
    assert_eq!(editor.molecule.atoms.len(), 2);
    assert!(editor.molecule.atom_by_id(c).is_none());
    assert!(w.app.docs[0].editor.undo());
    assert_eq!(w.app.docs[0].editor.molecule.atoms.len(), 3);

    // Edit > Cut is offered only with a selection, in the drawing.
    w.app.docs[0].editor.selected_atoms.clear();
    assert!(!w.app.menu_state().can_cut);
    w.app.docs[0].editor.selected_atoms.insert(a);
    assert!(w.app.menu_state().can_cut);
    w.app.view = ViewMode::ThreeD;
    assert!(!w.app.menu_state().can_cut);
}

/// The assembly view's copy puts its picture on the clipboard.
#[test]
#[ignore = "draws on a GPU: run with --ignored"]
fn the_assembly_view_is_copied_as_a_picture() {
    use crate::ui::viewport3d::tests::headless_render_state;
    let Some(render_state) = headless_render_state() else {
        eprintln!("no GPU: skipped");
        return;
    };
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    app.run(&ctx, Command::CreateAssembly);
    app.render_state = Some(render_state.clone());
    let raw = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(400.0, 300.0),
        )),
        ..Default::default()
    };
    let look = app.view3d.display().look;
    while !(app.assembly_view).compile_shaders(look, &render_state, &ctx) {
        std::thread::yield_now();
    }
    let mut copy = false;
    for _ in 0..2 {
        let mut output = ctx.run_ui(raw(), |ui| {
            let doc = app.docs.get_mut(0);
            ui::assembly::viewer_area(
                ui,
                "test",
                doc,
                &mut app.assembly_view,
                &app.view3d.display(),
                Some(&render_state),
            );
            if copy {
                app.run(ui.ctx(), Command::Copy);
            }
        });
        output.textures_delta.clear();
        if copy {
            let image = output
                .platform_output
                .commands
                .iter()
                .find_map(|c| match c {
                    egui::OutputCommand::CopyImage(image) => Some(image.size),
                    _ => None,
                });
            assert!(image.is_some_and(|[w, h]| w > 0 && h > 0), "{}", app.status);
            assert_eq!(app.status, t!("ole.clipboard.copied_assembly_image"));
        }
        copy = true;
    }
}
