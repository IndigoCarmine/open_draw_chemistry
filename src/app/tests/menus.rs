//! The menus, and what they do to the drawing.

use super::*;
use crate::app::OpenDrawApp;
use crate::app::frame::editor_canvas;

/// A step through the menu bar: open a menu or press an item, or hover a submenu open.
pub(super) enum Step<'a> {
    Click(&'a str),
    Hover(&'a str),
}

/// The commands a walk through the menu bar gives, from a frame showing it as `app` is.
pub(super) fn through_menu(
    h: &mut ui::appearance::tests::Harness,
    app: &OpenDrawApp,
    appearance: &mut ui::appearance::Appearance,
    steps: &[Step],
) -> Vec<Command> {
    let state = app.menu_state();
    let mut out = Vec::new();
    let mut show = |ui: &mut egui::Ui| ui::menu::menu_bar(ui, &state, appearance, &mut out);
    h.frame(Vec::new(), &mut show);
    for step in steps {
        match step {
            Step::Click(label) => h.click(label, &mut show),
            Step::Hover(label) => h.hover(label, &mut show),
        }
    }
    // Whatever stayed open closes, so the next walk starts from the bar.
    let escape = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    h.frame(vec![escape], &mut show);
    h.frame(Vec::new(), &mut show);
    out
}

/// Format ▸ Design stays open after a design, a line style or a colour style is picked, so
/// another can be picked next to compare them on the drawing.
#[test]
fn the_design_menu_stays_open_to_compare_designs() {
    use Step::{Click, Hover};
    use chembuider_rs::molecule::design::{COLOR_STYLES, PRESETS};

    let mut app = app_with_one_untitled();
    let mol = &mut app.docs[0].editor.molecule;
    let a = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
    let b = mol.add_atom("O".to_owned(), [1.5, 0.0], 0);
    mol.add_bond(a, b, chembuider_rs::BondOrder::Single);
    let mut h = ui::appearance::tests::Harness::new();
    let mut appearance = ui::appearance::Appearance::default();
    let caption = |n: usize| format!("{:02} {}", PRESETS[n].number, PRESETS[n].name);
    let (first, second, third) = (caption(0), caption(1), caption(2));
    let format = t!("menu.format.title");
    let design = t!("format.design");
    let steps = [
        Click(format),
        Hover(design),
        Click(&first),
        Click(&second),
        Click(&third),
    ];
    let out = through_menu(&mut h, &app, &mut appearance, &steps);
    assert_eq!(
        out,
        [0, 1, 2].map(|n| Command::ApplyDesign(PRESETS[n].id)),
        "each click picks its design, the menu still open"
    );

    let colours = [COLOR_STYLES[0].name, COLOR_STYLES[1].name];
    let steps = [
        Click(format),
        Hover(design),
        Hover(t!("format.color_style")),
        Click(colours[0]),
        Click(colours[1]),
    ];
    let out = through_menu(&mut h, &app, &mut appearance, &steps);
    assert_eq!(
        out,
        [0, 1].map(|n| Command::ApplyColorStyle(COLOR_STYLES[n].id))
    );
}

/// Tools ▸ Periodic table opens the palette's own periodic table, and an element picked
/// there is what the bond tool places next, as when the table is opened from the palette.
#[test]
fn the_tools_menu_opens_the_palettes_periodic_table() {
    use Step::Click;

    let mut app = app_with_one_untitled();
    app.docs[0].editor.set_tool(chembuider_rs::Tool::Select);
    let mut h = ui::appearance::tests::Harness::new();
    let mut appearance = ui::appearance::Appearance::default();
    // An item is named with its shortcut, here none.
    let item = format!("{} ", t!("menu.tools.periodic_table"));
    let steps = [Click(t!("menu.tools.title")), Click(&item)];
    let out = through_menu(&mut h, &app, &mut appearance, &steps);
    assert_eq!(out, [Command::PeriodicTable]);
    let ctx = h.ctx.clone();
    for command in out {
        app.run(&ctx, command);
    }

    let mut custom = String::new();
    let mut commands = Vec::new();
    let doc = &mut app.docs[0];
    let mut show = |ui: &mut egui::Ui| {
        egui::Panel::left("palette")
            .exact_size(ui::palette::PALETTE_WIDTH)
            .show(ui, |ui| {
                ui::palette::palette(
                    ui,
                    &mut doc.editor,
                    &mut doc.canvas_tools,
                    &mut custom,
                    &mut commands,
                )
            });
    };
    h.frame(Vec::new(), &mut show);
    h.frame(Vec::new(), &mut show);
    assert!(
        h.labels()
            .iter()
            .any(|l| l == t!("palette.periodic_table.enter_symbol")),
        "the table is not open: {:?}",
        h.labels()
    );
    h.click("Xe", &mut show);
    assert_eq!(doc.editor.current_element, "Xe");
    assert_eq!(doc.editor.tool, chembuider_rs::Tool::Bond);
    assert!(commands.is_empty());

    // Outside the drawing there is no palette to show it: the item is greyed out.
    app.view = ViewMode::ThreeD;
    let state = app.menu_state();
    let mut out = Vec::new();
    let mut menu = |ui: &mut egui::Ui| ui::menu::menu_bar(ui, &state, &mut appearance, &mut out);
    h.frame(Vec::new(), &mut menu);
    h.click(t!("menu.tools.title"), &mut menu);
    assert!(!h.enabled(&item));
}

/// A right-click on the canvas offers the 書式 items too.
#[test]
fn the_canvas_menu_fills_rings() {
    let mut app = app_with_one_untitled();
    let (ring, ..) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    app.docs[0]
        .editor
        .selected_atoms
        .extend(ring.iter().copied());
    let mut h = ui::appearance::tests::Harness::new();
    let mut appearance = ui::appearance::Appearance::default();
    let mut context_atom = None;
    let mut out = Vec::new();
    let doc = &mut app.docs[0];
    let mut show =
        |ui: &mut egui::Ui| editor_canvas(ui, doc, &mut context_atom, &mut appearance, &mut out);
    h.frame(Vec::new(), &mut show);
    // An empty corner of the canvas, away from the drawing in its middle.
    let corner = egui::pos2(30.0, 30.0);
    h.click_at(corner, egui::PointerButton::Secondary, &mut show);
    h.hover(t!("format.fill_ring"), &mut show);
    h.click(t!("format.fill"), &mut show);
    let fill = ui::appearance::Appearance::default().ring_fill.rgba;
    assert_eq!(out, [Command::FillRing(fill)]);
}

/// A right-click with nothing selected fills or clears no ring: the items are greyed out,
/// whatever atom the editor last drew or hovered.
#[test]
fn the_canvas_menu_needs_a_selected_ring() {
    let mut app = app_with_one_untitled();
    let (ring, ..) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    app.docs[0].editor.hotspot_atom = Some(ring[0]);
    let mut h = ui::appearance::tests::Harness::new();
    let mut appearance = ui::appearance::Appearance::default();
    let mut context_atom = None;
    let mut out = Vec::new();
    let doc = &mut app.docs[0];
    let mut show =
        |ui: &mut egui::Ui| editor_canvas(ui, doc, &mut context_atom, &mut appearance, &mut out);
    h.frame(Vec::new(), &mut show);
    let corner = egui::pos2(30.0, 30.0);
    h.click_at(corner, egui::PointerButton::Secondary, &mut show);
    assert!(
        h.labels()
            .iter()
            .any(|l| l == t!("format.ring_needs_selection"))
    );
    // The fill submenu does not open, so there is no Fill button to press.
    h.hover(t!("format.fill_ring"), &mut show);
    assert!(!h.labels().iter().any(|l| l == t!("format.fill")));
    h.click(t!("format.clear_fill"), &mut show);
    assert!(out.is_empty(), "{out:?}");
    assert!(app.docs[0].editor.molecule.ring_fills.is_empty());
}

/// Line and text colours remembered with an opacity are applied opaque (a common colour
/// keeps the opacity chosen elsewhere), and so come back unchanged from CDX and CDXML (which
/// keep no opacity for them).
#[test]
fn translucent_line_and_text_colours_are_saved_opaque() {
    use Step::{Click, Hover};

    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let (ring, o, text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    let dir = std::env::temp_dir().join(format!("odc-opaque-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = ui::appearance::tests::Harness::new();
    let mut appearance = ui::appearance::Appearance::default();
    appearance.line = [200, 10, 10, 60].into();
    appearance.text = [10, 10, 200, 128].into();
    let format = t!("menu.format.title");
    app.docs[0].editor.selected_atoms = ring.iter().copied().chain([o]).collect();
    app.docs[0].editor.selected_objects = [text].into();
    for (submenu, swatch) in [
        (t!("format.line_color"), "#DC2626"),
        (t!("format.text_color"), "#2563EB"),
    ] {
        let steps = [Click(format), Hover(submenu), Click(swatch)];
        for command in through_menu(&mut h, &app, &mut appearance, &steps) {
            app.run(&ctx, command);
        }
    }
    let (line, label) = ([220, 38, 38, 255], [37, 99, 235, 255]);
    let check = |mol: &chembuider_rs::Molecule, what: &str| {
        let bonds: Vec<_> = mol.bonds.iter().map(|b| b.color).collect();
        assert!(bonds.iter().all(|c| *c == Some(line)), "{what}: {bonds:?}");
        let atom = mol.atoms.iter().find(|a| a.element == "O").unwrap();
        assert_eq!(atom.color, Some(label), "{what}");
        let texts: Vec<_> = mol.objects.iter().filter_map(|o| o.as_text()).collect();
        assert_eq!(texts[0].color, Some(label), "{what}");
    };
    check(&app.docs[0].editor.molecule, "drawn");
    for name in ["opaque.cdx", "opaque.cdxml"] {
        let path = dir.join(name);
        let format = Format::from_path(&path).unwrap();
        app.docs[0].save_as(&path, format).unwrap();
        let mut reopened = OpenDrawApp::default();
        reopened.open_path(&path);
        assert_eq!(reopened.docs.len(), 1, "{name}");
        check(&reopened.docs[0].editor.molecule, name);
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// The 書式 menu end to end: a ring fill, line and text colours (each its own) and a
/// shadow set from the menu bar survive saving as CDX and CDXML and opening again, each is
/// one undo step of Edit > Undo / Redo, and once reset the drawing saves as it did before
/// any of them.
#[test]
fn the_format_menu_survives_saving_and_undoes() {
    use Step::{Click, Hover};
    use chembuider_rs::molecule::Shadow;

    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let (ring, o, text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    let dir = std::env::temp_dir().join(format!("odc-format-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bytes =
        |app: &OpenDrawApp, format| io::encode(format, &app.docs[0].editor.molecule, None).unwrap();
    let before = [bytes(&app, Format::Cdx), bytes(&app, Format::Cdxml)];
    let saves_as_before = |app: &OpenDrawApp, what: &str| {
        let cdxml = bytes(app, Format::Cdxml);
        assert!(
            before[1] == cdxml,
            "{what}: CDXML differs:
{}",
            String::from_utf8_lossy(&cdxml)
        );
        assert!(before[0] == bytes(app, Format::Cdx), "{what}: CDX differs");
    };

    let mut h = ui::appearance::tests::Harness::new();
    let mut appearance = ui::appearance::Appearance::default();
    let format = t!("menu.format.title");
    let mut walk = |app: &mut OpenDrawApp, steps: &[Step]| {
        let commands = through_menu(&mut h, app, &mut appearance, steps);
        assert_eq!(commands.len(), 1, "one command from the menu");
        for command in commands.clone() {
            app.run(&ctx, command);
        }
        commands
    };

    // The ring's atoms selected: fill it green, and its bonds red.
    app.docs[0]
        .editor
        .selected_atoms
        .extend(ring.iter().copied());
    let green = [22, 163, 74, 90];
    let fill = walk(
        &mut app,
        &[
            Click(format),
            Hover(t!("format.fill_ring")),
            Click("#16A34A"),
        ],
    );
    assert_eq!(fill, [Command::FillRing(green)]);
    assert_eq!(app.status, t!("format.status.ring_filled"));
    let red = [220, 38, 38, 255];
    walk(
        &mut app,
        &[
            Click(format),
            Hover(t!("format.line_color")),
            Click("#DC2626"),
        ],
    );
    // Nothing selected: the shadow goes to every structure.
    app.docs[0].editor.selected_atoms.clear();
    let shadow = walk(
        &mut app,
        &[
            Click(format),
            Hover(t!("format.shadow")),
            Click(t!("format.shadow_on")),
        ],
    );
    assert_eq!(shadow, [Command::Shadow(Some(Shadow::default()))]);
    // The O's label and the text blue; the O's bond keeps the style's colour.
    let blue = [37, 99, 235, 255];
    app.docs[0].editor.selected_atoms = [o].into();
    app.docs[0].editor.selected_objects = [text].into();
    walk(
        &mut app,
        &[
            Click(format),
            Hover(t!("format.text_color")),
            Click("#2563EB"),
        ],
    );
    assert_eq!(app.docs[0].editor.undo_stack.len(), 4);

    let check = |mol: &chembuider_rs::Molecule, what: &str| {
        assert_eq!(mol.ring_fills.len(), 1, "{what}");
        assert_eq!(mol.ring_fills[0].color, green, "{what}");
        assert_eq!(mol.ring_fills[0].atoms.len(), 6, "{what}");
        let bond_colors: Vec<_> = mol.bonds.iter().map(|b| b.color).collect();
        let red_bonds = bond_colors.iter().filter(|c| **c == Some(red)).count();
        assert_eq!(red_bonds, 6, "{what}: {bond_colors:?}");
        let plain_bonds = bond_colors.iter().filter(|c| c.is_none()).count();
        assert_eq!(plain_bonds, 1, "{what}: {bond_colors:?}");
        let labels: Vec<_> = mol
            .atoms
            .iter()
            .map(|a| (a.element.as_str(), a.color))
            .collect();
        assert!(labels.contains(&("O", Some(blue))), "{what}: {labels:?}");
        let carbons_plain = labels
            .iter()
            .filter(|(e, _)| *e == "C")
            .all(|(_, c)| c.is_none());
        assert!(carbons_plain, "{what}: {labels:?}");
        let texts: Vec<_> = mol.objects.iter().filter_map(|o| o.as_text()).collect();
        assert_eq!(texts.len(), 1, "{what}");
        assert_eq!(texts[0].color, Some(blue), "{what}");
        let shadows = mol.structure_shadows();
        assert_eq!(shadows.len(), 1, "{what}");
        assert_eq!(shadows[0].0.len(), 7, "{what}");
        let (s, d) = (shadows[0].1, Shadow::default());
        assert_eq!(s.color, d.color, "{what}");
        let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let same = close(s.offset[0], d.offset[0])
            && close(s.offset[1], d.offset[1])
            && close(s.blur, d.blur);
        assert!(same, "{what}: {s:?}");
    };
    check(&app.docs[0].editor.molecule, "drawn");
    for name in ["format.cdx", "format.cdxml"] {
        let path = dir.join(name);
        let format = Format::from_path(&path).unwrap();
        app.docs[0].save_as(&path, format).unwrap();
        let mut reopened = OpenDrawApp::default();
        reopened.open_path(&path);
        assert_eq!(reopened.docs.len(), 1, "{name}");
        check(&reopened.docs[0].editor.molecule, name);
    }

    // Edit > Undo four times takes all of it back, Redo puts it back. (An item is named
    // with its shortcut.)
    let edit = t!("menu.edit.title");
    let undo = format!("{} Ctrl+Z", t!("menu.edit.undo"));
    let redo = format!("{} Ctrl+Y", t!("menu.edit.redo"));
    for _ in 0..4 {
        walk(&mut app, &[Click(edit), Click(&undo)]);
    }
    let mol = &app.docs[0].editor.molecule;
    assert!(mol.ring_fills.is_empty());
    assert!(mol.bonds.iter().all(|b| b.color.is_none()));
    assert!(
        mol.atoms
            .iter()
            .all(|a| a.color.is_none() && a.shadow.is_none())
    );
    saves_as_before(&app, "undone");
    for _ in 0..4 {
        walk(&mut app, &[Click(edit), Click(&redo)]);
    }
    check(&app.docs[0].editor.molecule, "redone");

    // Reset from the menu: no fill, the default colours, no shadow — saved as before.
    app.docs[0].editor.selected_atoms = ring.iter().copied().chain([o]).collect();
    app.docs[0].editor.selected_objects = [text].into();
    walk(&mut app, &[Click(format), Click(t!("format.clear_fill"))]);
    for submenu in [t!("format.line_color"), t!("format.text_color")] {
        walk(
            &mut app,
            &[
                Click(format),
                Hover(submenu),
                Click(t!("format.default_color")),
            ],
        );
    }
    walk(
        &mut app,
        &[
            Click(format),
            Hover(t!("format.shadow")),
            Click(t!("format.shadow_on")),
        ],
    );
    saves_as_before(&app, "reset");
    std::fs::remove_dir_all(&dir).ok();
}

/// The menu items that act on the drawing (Paste, the 構造, 書式 and 反応 menus' items and
/// the tools they pick) are greyed out in the 3D and assembly views, where each one is a
/// no-op: the hidden drawing, its selection, history and tool stay as they were. Copy
/// copies the 3D view in the 3D view, and is greyed out in the assembly view; the 3D menu,
/// files and export stay.
#[test]
fn the_drawing_s_menu_items_are_greyed_out_and_ignored_outside_it() {
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let [c1, c2, ..] = draw_two_molecules(&mut app);
    // Two atoms with one bond leaving them: something to turn and to flip.
    app.docs[0].editor.selected_atoms.extend([c1, c2]);
    let drawing_items = [
        (t!("menu.edit.title"), vec![t!("menu.edit.paste")]),
        (
            t!("menu.structure.title"),
            vec![
                t!("menu.structure.cleanup"),
                t!("menu.structure.copy_iupac"),
                t!("menu.structure.insert_iupac"),
                t!("menu.structure.rotate"),
                t!("menu.structure.flip"),
                t!("menu.structure.rotate_3d"),
                t!("menu.structure.bracket_sru"),
                t!("menu.structure.bracket_kind"),
                t!("menu.structure.layout"),
            ],
        ),
        (
            t!("menu.format.title"),
            vec![
                t!("format.line_color"),
                t!("format.line_width"),
                t!("format.text_color"),
                t!("format.shadow"),
            ],
        ),
        (
            t!("menu.reaction.title"),
            vec![
                t!("menu.reaction.add_arrow"),
                t!("menu.reaction.add_equilibrium_arrow"),
                t!("menu.reaction.conditions_text"),
                t!("menu.reaction.add_curly_arrow"),
                t!("menu.reaction.add_fishhook_arrow"),
                t!("menu.reaction.flip_curly_arrow"),
                t!("menu.reaction.reset_curly_arrow"),
                t!("menu.reaction.apply_mechanism"),
                t!("menu.reaction.suggest_mechanism"),
                t!("menu.reaction.arrange_scheme"),
                t!("menu.reaction.insert_table"),
            ],
        ),
    ];
    let kept = [
        (
            t!("menu.file.title"),
            vec![
                t!("menu.file.new"),
                t!("menu.file.save_as"),
                t!("menu.file.export"),
            ],
        ),
        (
            "3D",
            vec![
                t!("menu.three_d.generate"),
                t!("menu.three_d.parameter_scan"),
                t!("menu.three_d.conformer_search"),
                t!("menu.three_d.create_assembly"),
            ],
        ),
    ];
    for view in ViewMode::ALL {
        app.view = view;
        for (menu, items) in &drawing_items {
            with_menu_open(&app, menu, |h| {
                for item in items {
                    assert_eq!(
                        item_enabled(h, item),
                        view.is_drawing(),
                        "{item} in {view:?}"
                    );
                }
            });
        }
        for (menu, items) in &kept {
            with_menu_open(&app, menu, |h| {
                for item in items {
                    assert!(item_enabled(h, item), "{item} in {view:?}");
                }
            });
        }
        // Copy copies the view shown, never the hidden drawing: the 3D and assembly views
        // show nothing here.
        with_menu_open(&app, t!("menu.edit.title"), |h| {
            let copy = t!("menu.edit.copy");
            assert_eq!(item_enabled(h, copy), view.is_drawing(), "{view:?}");
        });
    }

    let snapshot = |app: &OpenDrawApp| {
        let editor = &app.docs[0].editor;
        (
            editor.molecule.clone(),
            editor.selected_atoms.clone(),
            editor.undo_stack.len(),
            editor.tool.clone(),
            editor.is_cleaning(),
            app.status.clone(),
        )
    };
    let before = snapshot(&app);
    for view in [ViewMode::ThreeD, ViewMode::Assembly] {
        app.view = view;
        for command in ui::menu::tests::drawing_commands() {
            app.run(&ctx, command.clone());
            assert!(snapshot(&app) == before, "{command:?} in {view:?}");
            assert_eq!(app.view, view);
        }
    }
}

/// 反応式に組み立てる from the menu: the whole scheme in sight, its table selected with the
/// Select tool, one step to undo; and a second time it says why not.
#[test]
fn a_scheme_is_arranged_from_the_menu() {
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    let before = app.docs[0].editor.molecule.clone();
    app.docs[0].editor.tool = chembuider_rs::Tool::Bond;
    let mut w = Window::new(app);
    let choose = |w: &mut Window| {
        w.click(t!("menu.reaction.title"));
        w.click(t!("menu.reaction.arrange_scheme"));
        w.frame(Vec::new());
        w.frame(Vec::new());
    };
    choose(&mut w);
    assert_eq!(w.app.status, t!("scheme.arranged", n = 1usize));
    let editor = &w.app.docs[0].editor;
    assert_eq!(editor.tool, chembuider_rs::Tool::Select);
    assert_eq!(editor.molecule.objects.len(), 2, "the arrow and the table");
    assert_eq!(editor.selected_objects.len(), 1);
    choose(&mut w);
    assert_eq!(w.app.status, t!("scheme.has_arrow"));
    let editor = &mut w.app.docs[0].editor;
    assert_eq!(editor.molecule.objects.len(), 2);
    assert!(editor.undo());
    assert_eq!(editor.molecule, before);
}
