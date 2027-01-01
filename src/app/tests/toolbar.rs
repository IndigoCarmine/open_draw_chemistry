//! The toolbar, and the formats it gives.

use super::*;
use crate::app::OpenDrawApp;
use crate::ui::viewport3d::{LookKind, Outlines, ViewLook};

/// From the toolbar: bold, a size from the list and one typed in, a font and a text colour
/// for the selected text, and a line colour for the selected bonds; each one undo step.
#[test]
fn the_toolbar_formats_the_selection_and_undoes() {
    use chembuider_rs::widget::fonts::FontName;
    use ui::format_bar::Value;

    let mut app = app_with_one_untitled();
    let (ring, _, text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    let before = app.docs[0].editor.molecule.clone();
    app.docs[0].editor.selected_objects = [text].into();
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    bars.text.remember("Georgia");

    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        h.click(t!("text_format.bold"), show)
    });
    assert_eq!(text_summary(&app).bold, Value::Same(true));

    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        let size = h.value_pos(t!("text_format.size_default"));
        h.click_at(size, egui::PointerButton::Primary, &mut *show);
        h.click("14 pt", show);
    });
    assert_eq!(text_summary(&app).size, Value::Same(Some(14.0)));

    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        let size = h.value_pos("14 pt");
        h.click_at(size, egui::PointerButton::Primary, &mut *show);
        let input = h.hint_pos(t!("format_bar.size_input"));
        h.click_at(input, egui::PointerButton::Primary, &mut *show);
        h.type_text("13.5", show);
    });
    assert_eq!(text_summary(&app).size, Value::Same(Some(13.5)));

    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        let font = h.value_pos(t!("text_format.font.default"));
        h.click_at(font, egui::PointerButton::Primary, &mut *show);
        // The one among the recent fonts, laid out before the installed fonts' list,
        // where another Georgia may be, scrolled out of sight.
        h.click("Georgia", show);
    });
    let georgia = Value::Same(Some(FontName::new("Georgia")));
    assert_eq!(text_summary(&app).font, georgia);

    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        h.click(t!("format.text_color"), &mut *show);
        h.click("#16A34A", show);
    });
    let mol = &app.docs[0].editor.molecule;
    let color = mol.objects.iter().find_map(|o| o.as_text()).unwrap().color;
    assert_eq!(color, Some([22, 163, 74, 255]));

    app.docs[0].editor.selected_objects.clear();
    app.docs[0].editor.selected_atoms = ring.iter().copied().collect();
    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        h.click(t!("format.line_color"), &mut *show);
        h.click("#DC2626", show);
    });
    let red = Some(ui::appearance::Appearance::default().line.rgba);
    let mol = &app.docs[0].editor.molecule;
    let mut ring_bonds = mol
        .bonds
        .iter()
        .filter(|b| ring.contains(&b.begin) && ring.contains(&b.end));
    assert!(ring_bonds.all(|b| b.color == red));

    let ctx = egui::Context::default();
    assert_eq!(app.docs[0].editor.undo_stack.len(), 6);
    for _ in 0..6 {
        app.run(&ctx, Command::Undo);
    }
    assert_eq!(app.docs[0].editor.molecule, before);
}

/// The toolbar shows the selection's format: a toggle pressed when all of it is bold, mixed
/// when some is; a size, or 混在; the colour buttons greyed out with nothing to colour.
#[test]
fn the_toolbar_shows_the_selection_s_format() {
    use egui::accesskit::Toggled;

    let mut app = app_with_one_untitled();
    let (ring, _, plain) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    let bold = app.docs[0]
        .editor
        .molecule
        .add_text([0.0, 6.0], "{@,14:**Et**}");
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();

    app.docs[0].editor.selected_objects = [plain, bold].into();
    on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
    assert_eq!(h.toggled(t!("text_format.bold")), Some(Toggled::Mixed));
    assert_eq!(h.toggled(t!("text_format.italic")), Some(Toggled::False));
    h.value_pos(t!("format_bar.mixed"));

    app.docs[0].editor.selected_objects = [bold].into();
    on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
    assert_eq!(h.toggled(t!("text_format.bold")), Some(Toggled::True));
    h.value_pos("14 pt");
    assert!(h.enabled(t!("format.text_color")));
    assert!(!h.enabled(t!("format.line_color")));
    assert!(!h.enabled(t!("format.fill_ring")));

    app.docs[0].editor.selected_objects.clear();
    app.docs[0].editor.selected_atoms = ring.iter().copied().collect();
    on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
    assert!(h.enabled(t!("format.line_color")));
    assert!(h.enabled(t!("format.fill_ring")));
    // No text selected: the style of new texts, here the default.
    assert_eq!(h.toggled(t!("text_format.bold")), Some(Toggled::False));
}

/// A greyed-out button of the format section tells why when pointed at, toggle or menu.
#[test]
fn the_toolbar_says_why_a_format_button_is_greyed_out() {
    let mut app = app_with_one_untitled();
    let (_, o, _) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    app.docs[0].editor.selected_atoms = [o].into();
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    let subscript = t!("text_format.subscript");
    let not_for_labels = format!("{subscript}\n{}", t!("text_format.not_for_labels"));
    for (button, reason) in [
        (
            t!("format.line_color"),
            t!("format_bar.line_color_needs").to_owned(),
        ),
        (subscript, not_for_labels),
    ] {
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            let pos = h.pos(button);
            h.frame(vec![egui::Event::PointerMoved(pos)], &mut *show);
            // The tooltip waits for the pointer to rest.
            for _ in 0..90 {
                h.frame(Vec::new(), &mut *show);
            }
            h.text_pos(&reason);
        });
    }
}

/// Bold and italic from the toolbar go to the selected atoms' labels whole (phenol's OH) and
/// to the selected texts, each press one undo step, toggling off once all of it has the
/// style; the labels mean what they meant. Sub- and superscript and Symbol, which never
/// change a label, are greyed out with only labels selected.
#[test]
fn bold_and_italic_style_the_selected_labels_and_texts() {
    use chembuider_rs::molecule::smiles::to_smiles;
    use egui::accesskit::Toggled;

    let mut app = app_with_one_untitled();
    let (ring, o, text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    let before = app.docs[0].editor.molecule.clone();
    let smiles = to_smiles(&before);
    app.docs[0].editor.selected_atoms = ring.iter().copied().chain([o]).collect();
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    let bold = t!("text_format.bold");
    let style_of_o = |app: &OpenDrawApp| {
        app.docs[0]
            .editor
            .molecule
            .atom_by_id(o)
            .unwrap()
            .label_style
    };

    on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
    assert_eq!(h.toggled(bold), Some(Toggled::False));
    assert!(h.enabled(bold) && h.enabled(t!("text_format.italic")));
    assert!(!h.enabled(t!("text_format.subscript")));
    assert!(!h.enabled(t!("text_format.superscript")));
    assert!(!h.enabled(t!("text_format.symbol_tip")));

    on_toolbar(&mut h, &mut app, &mut bars, |h, show| h.click(bold, show));
    assert_eq!(
        (style_of_o(&app).bold, style_of_o(&app).italic),
        (true, false)
    );
    assert_eq!(app.docs[0].editor.undo_stack.len(), 1);
    on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
    assert_eq!(h.toggled(bold), Some(Toggled::True));

    // With the caption too: some of it is bold, so bold goes on for all of it.
    app.docs[0].editor.selected_objects = [text].into();
    on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
    assert_eq!(h.toggled(bold), Some(Toggled::Mixed));
    assert!(
        h.enabled(t!("text_format.subscript")),
        "the caption can take it"
    );
    on_toolbar(&mut h, &mut app, &mut bars, |h, show| h.click(bold, show));
    assert_eq!(page_text(&app, text), "**phenol**");
    on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
    assert_eq!(h.toggled(bold), Some(Toggled::True));
    // All of it bold: off for all of it.
    on_toolbar(&mut h, &mut app, &mut bars, |h, show| h.click(bold, show));
    assert_eq!(page_text(&app, text), "phenol");
    assert!(style_of_o(&app).is_plain());
    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        h.click(t!("text_format.italic"), show)
    });
    assert_eq!(page_text(&app, text), "//phenol//");
    assert_eq!(
        (style_of_o(&app).bold, style_of_o(&app).italic),
        (false, true)
    );
    assert_eq!(to_smiles(&app.docs[0].editor.molecule), smiles);

    let ctx = egui::Context::default();
    assert_eq!(app.docs[0].editor.undo_stack.len(), 4, "one step a press");
    for _ in 0..4 {
        app.run(&ctx, Command::Undo);
    }
    assert_eq!(app.docs[0].editor.molecule, before);
}

/// Bold and italic on atoms' labels alone leave the style of new texts. Italic off on a
/// tBu keeps its italic t (the abbreviation's own markup): it shows mixed again, and the
/// next press is italic on, never stuck.
#[test]
fn labels_alone_keep_new_texts_style_and_tbu_keeps_its_italic_t() {
    use egui::{Key, Modifiers};
    use ui::format_bar::Value;

    let mut app = app_with_one_untitled();
    let (_, o, _) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    let editor = &mut app.docs[0].editor;
    let tbu = editor.molecule.add_atom("//t//Bu".into(), [6.0, 0.0], 0);
    editor.selected_atoms = [o, tbu].into();
    let italic_of_tbu = |app: &OpenDrawApp| {
        app.docs[0]
            .editor
            .molecule
            .atom_by_id(tbu)
            .unwrap()
            .label_style
    };

    assert_eq!(text_summary(&app).italic, Value::Mixed);
    format_key(&mut app, Key::I, Modifiers::COMMAND);
    assert!(italic_of_tbu(&app).italic);
    assert_eq!(text_summary(&app).italic, Value::Same(true));
    format_key(&mut app, Key::I, Modifiers::COMMAND);
    assert!(italic_of_tbu(&app).is_plain());
    let element = &app.docs[0].editor.molecule.atom_by_id(tbu).unwrap().element;
    assert_eq!(element, "//t//Bu", "the italic t stays");
    assert_eq!(text_summary(&app).italic, Value::Mixed);
    format_key(&mut app, Key::I, Modifiers::COMMAND);
    assert!(italic_of_tbu(&app).italic, "the next press is on again");
    format_key(&mut app, Key::B, Modifiers::COMMAND);
    assert!(italic_of_tbu(&app).bold);
    assert_eq!(app.docs[0].editor.undo_stack.len(), 4);
    assert_eq!(
        app.docs[0].editor.new_text_style,
        chembuider_rs::SpanStyle::default(),
        "new texts keep their style"
    );
}

/// This frame's `modifiers`+`key` through the app's format shortcuts, and the commands
/// they give run.
pub(super) fn format_key(app: &mut OpenDrawApp, key: egui::Key, modifiers: egui::Modifiers) {
    let ctx = egui::Context::default();
    let event = egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let input = egui::RawInput {
        events: vec![event],
        ..Default::default()
    };
    let mut out = Vec::new();
    let mut output = ctx.run_ui(input, |ui| app.format_shortcuts(ui.ctx(), &mut out));
    output.textures_delta.clear();
    for command in out {
        app.run(&ctx, command);
    }
}

/// Ctrl+B and Ctrl+I do what the bold and italic buttons do: on the selection's labels and
/// texts, toggling, one undo step each; in the open text box, on its text. Not outside the
/// drawing.
#[test]
fn ctrl_b_and_ctrl_i_toggle_as_the_buttons_do() {
    use egui::{Key, Modifiers};

    let mut app = app_with_one_untitled();
    let (_, o, text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    app.docs[0].editor.selected_atoms = [o].into();
    app.docs[0].editor.selected_objects = [text].into();
    let style_of_o = |app: &OpenDrawApp| {
        app.docs[0]
            .editor
            .molecule
            .atom_by_id(o)
            .unwrap()
            .label_style
    };

    format_key(&mut app, Key::B, Modifiers::COMMAND);
    assert_eq!(
        (style_of_o(&app).bold, style_of_o(&app).italic),
        (true, false)
    );
    assert_eq!(page_text(&app, text), "**phenol**");
    format_key(&mut app, Key::I, Modifiers::COMMAND);
    assert_eq!(
        (style_of_o(&app).bold, style_of_o(&app).italic),
        (true, true)
    );
    format_key(&mut app, Key::B, Modifiers::COMMAND);
    assert_eq!(
        (style_of_o(&app).bold, style_of_o(&app).italic),
        (false, true)
    );
    assert_eq!(page_text(&app, text), "//phenol//");
    assert_eq!(app.docs[0].editor.undo_stack.len(), 3);
    // A plain b is the editor's (a Br on the atom under the pointer), not bold.
    format_key(&mut app, Key::B, Modifiers::NONE);
    assert_eq!(app.docs[0].editor.undo_stack.len(), 3);

    app.view = ViewMode::ThreeD;
    format_key(&mut app, Key::I, Modifiers::COMMAND);
    assert_eq!(
        (style_of_o(&app).bold, style_of_o(&app).italic),
        (false, true)
    );
    app.view = ViewMode::TwoD;

    type_into(&mut app, text, "Typed");
    format_key(&mut app, Key::B, Modifiers::COMMAND);
    assert_eq!(open_box(&app), Some("**Typed**"), "the box stays open");
}

pub(super) fn drawn_label(mol: &chembuider_rs::Molecule, id: u32) -> Vec<DrawnChar> {
    let scene = canvas(mol, true);
    let label = &scene.labels[&id];
    let char_of = |part: &chembuider_rs::widget::rich_text::RichGalleyPart| {
        let name = part.font.map_or("", |f| f.as_str());
        let (rest, italic) = name
            .strip_suffix(" Italic")
            .map_or((name, false), |r| (r, true));
        let (font, bold) = rest
            .strip_suffix(" Bold")
            .map_or((rest, false), |r| (r, true));
        let at = label.rect.min + part.offset + egui::vec2(0.0, part.baseline());
        DrawnChar {
            text: part.galley.text().to_owned(),
            bold: bold || part.bold_offset.is_some(),
            italic: italic || part.italic,
            font: font.to_owned(),
            size: part.size,
            at: [at.x, at.y].map(|v| (v * 100.0).round() as i32),
        }
    };
    label.galley.parts.iter().map(char_of).collect()
}

/// The app with a ChemDraw document open whose labels all have the style `style`, all
/// selected, and one of them of several characters.
pub(super) fn chemdraw_labels(name: &str, style: chembuider_rs::LabelStyle) -> (OpenDrawApp, u32) {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/chemdraw26_charge_stereo.cdx");
    let mut loaded = crate::io::load(&file).unwrap();
    for atom in &mut loaded.molecule.atoms {
        atom.label_style = style;
    }
    let path = std::env::temp_dir().join(format!("odc-look-{}-{name}.cdx", std::process::id()));
    crate::io::save(&path, Format::Cdx, &loaded.molecule, Some(&loaded.original)).unwrap();
    let mut app = app_with_one_untitled();
    app.open_path(&path);
    std::fs::remove_file(&path).unwrap();
    let editor = &mut app.docs[app.active].editor;
    editor.selected_atoms = editor.molecule.atoms.iter().map(|a| a.id).collect();
    let labels = canvas(&editor.molecule, true).labels;
    let long = labels.iter().filter(|(_, l)| l.galley.parts.len() > 1);
    let id = *long
        .map(|(id, _)| id)
        .min()
        .expect("a label of two letters");
    (app, id)
}

/// The label of the atom that stands where atom `id` does, saved and opened again.
pub(super) fn drawn_after_saving(app: &OpenDrawApp, id: u32, format: Format) -> Vec<DrawnChar> {
    let doc = &app.docs[app.active];
    let mol = &doc.editor.molecule;
    let bytes = crate::io::encode(format, mol, doc.original.as_deref()).unwrap();
    let again = crate::io::decode(format, &bytes).unwrap().molecule;
    let p = mol.atom_by_id(id).unwrap().pos;
    let away = |a: &&chembuider_rs::molecule::Atom| (a.pos[0] - p[0]).hypot(a.pos[1] - p[1]);
    let near = again
        .atoms
        .iter()
        .min_by(|a, b| away(a).total_cmp(&away(b)));
    drawn_label(&again, near.unwrap().id)
}

/// The labels of a ChemDraw document follow the format section: bold from its button and
/// from Ctrl+B, italic, the size and the font, back again and undone, and saved. ChemDraw
/// names a bold label's font "Arial Bold" as often as it sets the bold bit.
#[test]
fn a_chemdraw_files_labels_are_drawn_as_they_are_formatted() {
    use chembuider_rs::LabelStyle;
    use chembuider_rs::widget::fonts::{FontName, is_installed};
    use chembuider_rs::widget::text_format::FormatChange;
    use egui::{Key, Modifiers};

    // A label is drawn in a font the system has: Linux has Liberation Serif for Times.
    let serif = ["Times New Roman", "Liberation Serif"]
        .into_iter()
        .find(|f| is_installed(f))
        .expect("a serif font to change to");
    let named = |name| LabelStyle {
        bold: true,
        font: Some(FontName::new(name)),
        size: Some(12.0),
        ..Default::default()
    };
    let cases = [
        ("plain", LabelStyle::default()),
        ("arial", named("Arial Bold")),
        ("helvetica", named("Helvetica Bold")),
    ];
    for (name, style) in cases {
        let (mut app, id) = chemdraw_labels(name, style);
        let now = |app: &OpenDrawApp| drawn_label(&app.docs[app.active].editor.molecule, id);
        let first = now(&app);
        let was = first[0].bold;
        assert_eq!(was, style.bold, "{name}");
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars {
            text: Default::default(),
            appearance: Default::default(),
        };

        let press_b = |h: &mut _, app: &mut _, bars: &mut _| {
            on_toolbar(h, app, bars, |h, show| {
                h.click(t!("text_format.bold"), show);
            });
        };
        press_b(&mut h, &mut app, &mut bars);
        let toggled = now(&app);
        assert!(toggled.iter().all(|c| c.bold != was), "{name}: {toggled:?}");
        // The label is where it was: the same letters on the same lines.
        for (a, b) in toggled.iter().zip(&first) {
            assert_eq!((&a.text, a.at[1], a.size), (&b.text, b.at[1], b.size));
        }
        for format in [Format::Cdx, Format::Cdxml] {
            let saved = drawn_after_saving(&app, id, format);
            assert!(saved.iter().all(|c| c.bold != was), "{name}: {saved:?}");
        }
        press_b(&mut h, &mut app, &mut bars);
        assert_eq!(now(&app), first, "{name}: back");
        format_key(&mut app, Key::B, Modifiers::COMMAND);
        assert_eq!(now(&app), toggled, "{name}: Ctrl+B");
        format_key(&mut app, Key::I, Modifiers::COMMAND);
        assert!(now(&app).iter().all(|c| c.italic), "{name}: Ctrl+I");

        let ctx = egui::Context::default();
        let mut apply = |change| app.run(&ctx, ui::Command::TextFormat(change));
        apply(FormatChange::Size(Some(24.0)));
        apply(FormatChange::Font(Some(FontName::new(serif))));
        let last = now(&app);
        let ratio = 24.0 / style.size.unwrap_or(10.0);
        for (a, b) in last.iter().zip(&first) {
            assert_eq!(a.font, serif, "{name}");
            assert!((a.size - b.size * ratio).abs() < 0.01, "{name}: {a:?}");
        }
        let mut undone = 0;
        while !app.docs[app.active].editor.undo_stack.is_empty() {
            app.run(&ctx, ui::Command::Undo);
            undone += 1;
        }
        assert_eq!(undone, 6, "{name}: a step each");
        assert_eq!(now(&app), first, "{name}: undone");
    }
}

/// クリーンアップ on part of a page as large as ChemDraw pages get: the selected structure is
/// tidied and drawn so within a moment, nothing else moves, and one undo takes it back.
#[test]
fn the_toolbar_cleans_up_a_molecule_of_a_large_chemdraw_page() {
    let (mut app, _) = chemdraw_labels("cleanup", Default::default());
    let ctx = egui::Context::default();
    let editor = &mut app.docs[app.active].editor;
    let own: Vec<_> = (editor.molecule.atoms.iter().map(|a| a.id)).collect();
    // The rest of the page: thousands of atoms in rows beside it.
    let mut last = 0;
    for k in 0..4000 {
        let at = [40.0 + 1.5 * (k % 80) as f32, 40.0 + 3.0 * (k / 80) as f32];
        let atom = editor.molecule.add_atom("C".into(), at, 0);
        if k % 80 > 0 {
            let single = chembuider_rs::BondOrder::Single;
            editor.molecule.add_bond(last, atom, single);
        }
        last = atom;
    }
    for (k, id) in own.iter().enumerate() {
        let atom = editor.molecule.atom_by_id_mut(*id).unwrap();
        atom.pos[0] += 0.5 * (k as f32).sin();
        atom.pos[1] += 0.5 * (2.0 * k as f32).cos();
    }
    editor.selected_atoms = own.iter().copied().collect();
    editor.undo_stack.clear();
    let before = editor.molecule.clone();
    let drawn = |mol: &chembuider_rs::Molecule| {
        let scene = canvas(mol, true);
        let fills: Vec<_> = scene
            .bonds
            .iter()
            .map(|b| (b.bond_id, b.fills.clone()))
            .collect();
        let mut labels: Vec<_> = (scene.labels.iter().map(|(id, l)| (*id, l.rect))).collect();
        labels.sort_by_key(|(id, _)| *id);
        (fills, labels)
    };
    let was = drawn(&before);

    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars {
        text: Default::default(),
        appearance: Default::default(),
    };
    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        h.click(t!("toolbar.cleanup"), show);
    });
    let editor = &mut app.docs[app.active].editor;
    assert!(editor.is_cleaning(), "the button starts it");
    let start = std::time::Instant::now();
    while editor.poll_cleanup() {
        assert!(start.elapsed().as_secs() < 20, "still at it");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    let after = &editor.molecule;
    for (a, b) in after.atoms.iter().zip(&before.atoms) {
        assert!(own.contains(&a.id) || a.pos == b.pos, "atom {} moved", a.id);
    }
    let length = |b: &chembuider_rs::molecule::Bond| {
        let [p, q] = [b.begin, b.end].map(|id| after.atom_by_id(id).unwrap().pos);
        (p[0] - q[0]).hypot(p[1] - q[1])
    };
    let target = after.bond_length();
    for bond in after.bonds.iter().filter(|b| own.contains(&b.begin)) {
        let off = length(bond) / target;
        assert!((0.8..1.2).contains(&off), "bond {}: {off}", bond.id);
    }
    let now = drawn(after);
    let mut followed = 0;
    for (a, b) in now.0.iter().zip(&was.0) {
        let ours = own.contains(&after.bond_by_id(a.0).unwrap().begin);
        followed += usize::from(ours && a != b);
        assert!(ours || a == b, "bond {} is drawn elsewhere", a.0);
    }
    assert!(followed > 0, "the bonds drawn are the tidied ones");
    assert_ne!(now.1, was.1, "and so are the labels");

    app.run(&ctx, ui::Command::Undo);
    assert_eq!(app.docs[app.active].editor.molecule, before);
    assert!(app.docs[app.active].editor.undo_stack.is_empty());
}

/// The format section is part of the drawing: the 3D and assembly views have none.
#[test]
fn the_format_section_is_only_in_the_drawing() {
    let mut app = app_with_one_untitled();
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    for view in ViewMode::ALL {
        app.view = view;
        on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
        let labels = h.labels();
        for item in [t!("text_format.bold"), t!("format.line_color")] {
            assert_eq!(
                labels.iter().any(|l| l == item),
                view.is_drawing(),
                "{item} in {view:?}"
            );
        }
    }
}

/// Each view's toolbar: the drawing's cleanup only in the drawing; in the 3D and assembly
/// views 全体表示, the style list and the picture button for what they show (greyed out
/// with nothing to show), and 構造最適化 in the 3D view.
#[test]
fn each_view_has_its_own_toolbar() {
    use crate::ui::viewport3d::Style3d;

    let mut app = app_with_one_untitled();
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    let has =
        |h: &ui::appearance::tests::Harness, label: &str| h.labels().iter().any(|l| l == label);
    let (fit, cleanup, optimize, image) = (
        t!("toolbar.fit"),
        t!("toolbar.cleanup"),
        t!("three_d.view.optimize"),
        t!("toolbar.save_image"),
    );

    app.view = ViewMode::TwoD;
    on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
    assert!(has(&h, fit) && has(&h, cleanup));
    assert!(!has(&h, optimize) && !has(&h, image));

    for view in [ViewMode::ThreeD, ViewMode::Assembly] {
        app.view = view;
        on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
        assert!(!has(&h, cleanup), "{view:?}");
        assert_eq!(has(&h, optimize), view.is_3d(), "{view:?}");
        // Nothing to frame or save yet.
        assert!(!h.enabled(fit) && !h.enabled(image), "{view:?}");
    }

    // With a model, the 3D view's controls are on, and its style list sets the style the
    // 3D and the assembly views share.
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    app.view = ViewMode::ThreeD;
    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        assert!(h.enabled(fit) && h.enabled(image) && h.enabled(optimize));
        let style = h.value_pos(Style3d::BallAndStick.label());
        h.click_at(style, egui::PointerButton::Primary, &mut *show);
        h.click(Style3d::Wireframe.label(), show);
    });
    assert_eq!(app.view3d.style, Style3d::Wireframe);

    // The assembly view's list shows and sets the same.
    app.run(&egui::Context::default(), Command::CreateAssembly);
    assert_eq!(app.view, ViewMode::Assembly);
    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        assert!(h.enabled(fit) && h.enabled(image));
        let style = h.value_pos(Style3d::Wireframe.label());
        h.click_at(style, egui::PointerButton::Primary, &mut *show);
        h.click(Style3d::Spheres.label(), show);
    });
    assert_eq!(app.view3d.style, Style3d::Spheres);
}

/// The 3D and assembly toolbars' 輪郭線 checkbox sets the lines of the look shown (the other
/// looks' stay as they were) for both views, as the assembly panel's does, in every look;
/// each look comes back with its own, at first as designed. It is greyed out only in the
/// standard look's wireframe, which draws no atoms to outline.
#[test]
fn the_toolbar_s_outline_follows_the_view_the_look_and_the_style() {
    use crate::ui::viewport3d::Style3d;
    use egui::accesskit::Toggled;

    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    let outline = t!("three_d.view.outline");
    let toggled = |on: bool| Some(if on { Toggled::True } else { Toggled::False });
    let with = |kind| ViewLook {
        kind,
        ..ViewLook::STANDARD
    };

    app.view = ViewMode::TwoD;
    on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
    assert!(!h.labels().iter().any(|l| l == outline), "not in 2D");

    app.view = ViewMode::ThreeD;
    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        assert_eq!(h.toggled(outline), toggled(false), "the standard look's");
        h.click(outline, show);
    });
    assert!(app.view3d.outlines.get(LookKind::Standard));

    app.view = ViewMode::Assembly;
    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        assert_eq!(h.toggled(outline), toggled(true), "the 3D view's");
        h.click(outline, show);
    });
    assert!(!app.view3d.outlines.get(LookKind::Standard), "for both");
    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        assert_eq!(h.toggled(outline), toggled(false));
        h.click(outline, show);
    });
    assert!(app.view3d.outlines.get(LookKind::Standard));

    // Each look shows its own checkbox, as designed until changed, and keeps it.
    app.view = ViewMode::ThreeD;
    for kind in LookKind::ALL {
        app.run(&ctx, Command::SetLook3d(with(kind)));
        let before = app.view3d.outlines.get(kind);
        assert_eq!(
            before,
            kind == LookKind::Standard || kind.designed_outline(),
            "{kind:?}"
        );
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            assert_eq!(h.toggled(outline), toggled(before), "{kind:?}");
            h.click(outline, show);
        });
        assert_eq!(app.view3d.outlines.get(kind), !before, "{kind:?}");
    }
    assert_eq!(
        app.view3d.outlines,
        Outlines::from_fn(|kind| kind != LookKind::Standard && !kind.designed_outline())
    );
    for kind in LookKind::ALL {
        app.run(&ctx, Command::SetLook3d(with(kind)));
        let kept = app.view3d.outlines.get(kind);
        on_toolbar(&mut h, &mut app, &mut bars, |h, _| {
            assert_eq!(h.toggled(outline), toggled(kept), "{kind:?} kept");
        });
    }

    // Offered in every look and style but the standard look's wireframe.
    for view in [ViewMode::ThreeD, ViewMode::Assembly] {
        app.view = view;
        for kind in LookKind::ALL {
            for style in Style3d::ALL {
                app.run(&ctx, Command::SetLook3d(with(kind)));
                app.run(&ctx, Command::SetStyle3d(style));
                let before = app.view3d.outlines;
                let offered = !(kind == LookKind::Standard && style == Style3d::Wireframe);
                on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
                    assert_eq!(h.enabled(outline), offered, "{view:?} {kind:?} {style:?}");
                    if !offered {
                        h.click(outline, show);
                    }
                });
                assert_eq!(app.view3d.outlines, before);
            }
        }
    }
    // The command does nothing to the drawing's view.
    app.view = ViewMode::TwoD;
    let before = app.view3d.outlines;
    app.run(&ctx, Command::SetOutline(true));
    app.run(&ctx, Command::SetOutline(false));
    assert_eq!(app.view3d.outlines, before);
}

/// The 3D toolbar's 配座を保ったまま2Dへ: greyed out with the reason as its tip, as the right
/// panel's is (no model, a model not generated from the drawing); offered with what it does
/// once the model was generated from the drawing, and it then writes the drawing.
#[test]
fn the_3d_toolbar_s_to_2d_says_why_it_is_greyed_out() {
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let mut h = ui::appearance::tests::Harness::new();
    h.ctx
        .all_styles_mut(|style| style.interaction.tooltip_delay = 0.0);
    let mut bars = Bars::default();
    let to_2d = t!("three_d.to_2d.menu");
    let has =
        |h: &ui::appearance::tests::Harness, label: &str| h.labels().iter().any(|l| l == label);
    app.view = ViewMode::ThreeD;

    // No model; then a model not drawn here.
    let mol = &mut app.docs[0].editor.molecule;
    let ids: Vec<u32> = (0..4)
        .map(|k| mol.add_atom("C".to_owned(), [k as f32 * 1.3, (k % 2) as f32 * 0.75], 0))
        .collect();
    for w in ids.windows(2) {
        mol.add_bond(w[0], w[1], chembuider_rs::BondOrder::Single);
    }
    for model in [None, Some(water_model())] {
        if let Some(model) = model {
            let drawing = app.docs[0].editor.molecule.clone();
            app.docs[0].three_d = three_d::Job::with_model(model, &drawing);
        }
        let doc = &app.docs[0];
        let why = three_d::to_2d::availability(&doc.three_d, &doc.editor.molecule)
            .expect_err("not available")
            .to_string();
        assert_eq!(
            app.menu_state().to_2d_refusal.map(|r| r.to_string()),
            Some(why.clone())
        );
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            assert!(!h.enabled(to_2d));
            h.hover(to_2d, &mut *show);
            h.frame(Vec::new(), show);
            assert!(has(h, &why), "{why} in {:?}", h.labels());
            assert!(!has(h, t!("three_d.to_2d.tip")));
        });
    }

    app.run(&ctx, Command::Generate3d);
    while app.docs[0].three_d.is_running() {
        std::thread::sleep(std::time::Duration::from_millis(20));
        app.poll_3d(&ctx);
    }
    assert_eq!(app.view, ViewMode::ThreeD);
    assert_eq!(app.menu_state().to_2d_refusal, None, "{}", app.status);
    let undo = app.docs[0].editor.undo_stack.len();
    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        assert!(h.enabled(to_2d));
        h.hover(to_2d, &mut *show);
        h.frame(Vec::new(), &mut *show);
        assert!(has(h, t!("three_d.to_2d.tip")), "{:?}", h.labels());
        h.click(to_2d, show);
    });
    assert_eq!(app.view, ViewMode::TwoD);
    assert_eq!(app.docs[0].editor.undo_stack.len(), undo + 1);
}

/// In a narrow window the groups that do not fit go into "…", and work from there.
#[test]
fn a_narrow_toolbar_folds_the_format_items_into_more() {
    use ui::format_bar::Value;

    let mut app = app_with_one_untitled();
    let (.., text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    app.docs[0].editor.selected_objects = [text].into();
    let mut bars = Bars::default();

    let mut wide = ui::appearance::tests::Harness::new();
    wide.size = egui::vec2(2400.0, 900.0);
    on_toolbar(&mut wide, &mut app, &mut bars, |_, _| {});
    let labels = wide.labels();
    assert!(!labels.iter().any(|l| l == t!("format_bar.more")));
    for item in [t!("text_format.bold"), t!("format.shadow")] {
        assert!(labels.iter().any(|l| l == item), "{item}: {labels:?}");
    }

    let mut h = ui::appearance::tests::Harness::new();
    h.size = egui::vec2(720.0, 900.0);
    on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
    let labels = h.labels();
    assert!(labels.iter().any(|l| l == t!("format_bar.more")));
    assert!(!labels.iter().any(|l| l == t!("text_format.bold")));

    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        h.click(t!("format_bar.more"), &mut *show);
        h.click(t!("text_format.bold"), show);
    });
    assert_eq!(text_summary(&app).bold, Value::Same(true));

    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        h.click(t!("format_bar.more"), &mut *show);
        let size = t!("format_bar.size", size = t!("text_format.size_default"));
        h.hover(&size, &mut *show);
        h.click("12 pt", show);
    });
    assert_eq!(text_summary(&app).size, Value::Same(Some(12.0)));

    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
        h.click(t!("format_bar.more"), &mut *show);
        h.hover(t!("format.text_color"), &mut *show);
        h.click("#2563EB", show);
    });
    let mol = &app.docs[0].editor.molecule;
    let color = mol.objects.iter().find_map(|o| o.as_text()).unwrap().color;
    assert_eq!(color, Some(ui::appearance::Appearance::default().text.rgba));
}

/// In a narrow window the buttons with a label show the icon alone, from the last on, so
/// that the toolbar ends before the language button; they keep their names and work.
#[test]
fn a_narrow_toolbar_takes_labels_off_its_buttons() {
    let mut app = app_with_one_untitled();
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    let language = |h: &ui::appearance::tests::Harness| {
        let start = t!("language.tooltip");
        let labels = h.labels();
        let globe = labels.iter().find(|l| l.starts_with(start)).unwrap();
        h.pos(globe).x
    };
    let half = 16.0;

    // The smallest window (see main.rs) for the drawing, the default one for the 3D view.
    for (view, width, last) in [
        (ViewMode::TwoD, 640.0, t!("format_bar.more")),
        (ViewMode::ThreeD, 1280.0, t!("toolbar.save_image")),
    ] {
        app.view = view;
        let mut h = ui::appearance::tests::Harness::new();
        h.size = egui::vec2(width, 900.0);
        on_toolbar(&mut h, &mut app, &mut Bars::default(), |_, _| {});
        assert!(h.pos(last).x + half <= language(&h) - half, "{view:?}");
        // The first keeps its label.
        assert!(h.labels().iter().any(|l| l == t!("toolbar.fit")));
    }

    app.view = ViewMode::TwoD;
    app.docs[0].editor.molecule = Default::default();
    ui::appearance::tests::phenol(&mut app.docs[0].editor);
    let mut h = ui::appearance::tests::Harness::new();
    h.size = egui::vec2(640.0, 900.0);
    on_toolbar(&mut h, &mut app, &mut Bars::default(), |h, show| {
        h.click(t!("toolbar.cleanup"), show)
    });
    assert!(app.menu_state().cleaning);
}

/// Clean up and what follows it on the toolbar stay put while it runs, though it says more.
#[test]
fn the_toolbar_does_not_move_while_cleaning_up() {
    use chembuider_rs::molecule::cleanup::{CleanupEngine, CleanupJob, CleanupRun};
    /// A cleanup that runs until it is stopped, however fast the machine.
    #[derive(Default)]
    struct Endless(std::sync::atomic::AtomicBool);
    impl CleanupEngine for Endless {
        fn start(&self, _: &chembuider_rs::Molecule) -> CleanupJob {
            CleanupJob::from_run(Endless::default())
        }
    }
    impl CleanupRun for Endless {
        fn cancel(&self) {
            self.0.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        fn is_done(&self) -> bool {
            self.0.load(std::sync::atomic::Ordering::Relaxed)
        }
        fn latest(&self) -> Vec<(u32, [f32; 2])> {
            Vec::new()
        }
        fn join(self: Box<Self>) {}
    }
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    app.docs[0].editor.set_cleanup_engine(Endless::default());
    let mut w = Window::new(app);
    w.frame(Vec::new());
    w.frame(Vec::new());
    let after = |w: &Window| w.h.pos(t!("text_format.bold"));
    let was = (w.h.pos(t!("toolbar.cleanup")), after(&w));
    w.click(t!("toolbar.cleanup"));
    assert!(w.app.docs[0].editor.is_cleaning());
    w.frame(Vec::new());
    assert_eq!((w.h.pos(t!("toolbar.stop_cleanup")), after(&w)), was);
}
