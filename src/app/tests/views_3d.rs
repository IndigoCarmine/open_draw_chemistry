//! The 3D and the assembly view, and the calculations run from them.

use super::*;
use crate::app::OpenDrawApp;
use crate::app::frame::editor_canvas;
use crate::assembly;
use crate::ui::viewport3d::{LookKind, Outlines};

/// The right panel reads alike in every view: its title, then the tabs, drawn by the same
/// strip, then the contents. The title is the collapsed strip's too.
#[test]
fn every_views_panel_has_its_title_over_the_shared_tabs() {
    let mut app = app_with_one_untitled();
    let mut h = ui::appearance::tests::Harness::new();
    let tab = |label: &str, current: bool, enabled: bool| (label.to_owned(), current, enabled);
    let expected = [
        (
            ViewMode::TwoD,
            vec![
                tab(t!("properties.title.analysis"), true, true),
                tab(t!("design_panel.title"), false, true),
                tab(t!("layout_panel.title"), false, true),
            ],
        ),
        (
            ViewMode::ThreeD,
            vec![
                tab(t!("three_d.view.section_display"), false, true),
                // No model yet: its tab, and those that need one greyed out.
                tab(t!("three_d.view.section_model"), true, true),
                tab(t!("three_d.view.section_edit"), false, false),
                tab(t!("three_d.push.tab"), false, false),
                tab(t!("three_d.view.tab_scan"), false, false),
                tab(t!("three_d.view.tab_conformers"), false, false),
            ],
        ),
        (
            ViewMode::Assembly,
            vec![
                tab(t!("assembly.view.tab_build"), true, true),
                tab(t!("assembly.view.tab_display"), false, true),
                tab(t!("assembly.view.tab_scan"), false, true),
            ],
        ),
    ];
    for (view, tabs) in expected {
        app.view = view;
        let mut commands = Vec::new();
        h.frame(Vec::new(), |ui| {
            assert!(!app.right_panel(ui, &mut commands));
        });
        assert_eq!(h.tabs(), tabs, "{view:?}");
        let title = ui::panel::title(view);
        assert!(
            h.text_pos(title).y < h.pos(&tabs[0].0).y,
            "{view:?}: the title is not above the tabs"
        );
        assert!(commands.is_empty(), "{view:?}");
    }
}

/// The 3D panel's tabs: 編集, 外力 and the searches act on the model, so without one they are greyed out
/// (the strip keeps its tabs) and モデル is shown instead of the tab chosen, which comes back
/// once there is a model. With one the default is 編集. What the picked atoms measure stays
/// in sight above the tabs, whichever is open.
#[test]
fn the_3d_panels_tabs_need_a_model_to_edit_or_push_it() {
    use ui::view3d::Tab3d;
    let mut app = app_with_one_untitled();
    app.view = ViewMode::ThreeD;
    let mut h = ui::appearance::tests::Harness::new();
    let mut commands = Vec::new();
    let (display, model, edit, push) = (
        t!("three_d.view.section_display"),
        t!("three_d.view.section_model"),
        t!("three_d.view.section_edit"),
        t!("three_d.push.tab"),
    );
    let searches = [
        t!("three_d.view.tab_scan"),
        t!("three_d.view.tab_conformers"),
    ];
    let current = |h: &ui::appearance::tests::Harness| {
        h.tabs()
            .into_iter()
            .find(|(_, current, _)| *current)
            .map(|(label, _, _)| label)
    };
    let enabled = |h: &ui::appearance::tests::Harness| {
        h.tabs()
            .into_iter()
            .filter(|(_, _, enabled)| *enabled)
            .map(|(label, _, _)| label)
            .collect::<Vec<_>>()
    };

    // No model: a click on 編集 does nothing. (In a block: `show` borrows `app`.)
    {
        let mut show = |ui: &mut egui::Ui| {
            app.right_panel(ui, &mut commands);
        };
        h.frame(Vec::new(), &mut show);
        assert_eq!(current(&h).as_deref(), Some(model));
        assert_eq!(enabled(&h), [display, model]);
        h.click(edit, &mut show);
        h.click(display, &mut show);
        assert_eq!(current(&h).as_deref(), Some(display));
    }
    assert_eq!(app.view3d.tab, Tab3d::Display);

    // A model: every tab can be opened, and the default is 編集.
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    app.view3d.tab = Tab3d::default();
    {
        let mut show = |ui: &mut egui::Ui| {
            app.right_panel(ui, &mut commands);
        };
        h.frame(Vec::new(), &mut show);
        assert_eq!(
            enabled(&h),
            [[display, model, edit, push].as_slice(), &searches].concat()
        );
        assert_eq!(current(&h).as_deref(), Some(edit));
        h.click(push, &mut show);
        assert_eq!(current(&h).as_deref(), Some(push));
    }
    assert_eq!(app.view3d.tab, Tab3d::Push);

    // The O–H bond picked: its length shows above the tabs on any tab.
    app.docs[0].three_d.edit.picked = vec![0, 1];
    for tab in Tab3d::ALL {
        app.view3d.tab = tab;
        h.frame(Vec::new(), |ui| {
            app.right_panel(ui, &mut commands);
        });
        let bond = t!("three_d.view.bond_length");
        assert!(h.labels().iter().any(|l| l == bond), "{tab:?}");
        assert!(
            h.text_pos(bond).y < h.pos(display).y,
            "{tab:?}: the measurement is not above the tabs"
        );
    }

    // The model gone: モデル is shown, and the tab chosen kept for the next one.
    app.view3d.tab = Tab3d::Push;
    app.docs[0].three_d = three_d::Job::default();
    h.frame(Vec::new(), |ui| {
        app.right_panel(ui, &mut commands);
    });
    assert_eq!(current(&h).as_deref(), Some(model));
    assert_eq!(app.view3d.tab, Tab3d::Push);
    assert_eq!(Tab3d::Push.shown(false), Tab3d::Model);
    assert_eq!(Tab3d::Display.shown(false), Tab3d::Display);
    assert_eq!(Tab3d::Push.shown(true), Tab3d::Push);
    assert!(commands.is_empty());
}

/// Putting structures in a frame and clicking a frame's border show the 配置 tab, without
/// opening a collapsed panel. A frame is cut whole, and released by itself.
#[test]
fn layout_frames_show_their_tab() {
    use chembuider_rs::molecule::LayoutKind;
    use ui::properties::Tab;
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    app.show_properties = false;
    app.run(&ctx, Command::AddLayout(LayoutKind::Row));
    assert_eq!(app.status, t!("layout_panel.status.nothing"));
    assert_eq!(app.properties_tab, Tab::Analysis);

    ui::layout_panel::tests::chains(&mut app.docs[0].editor, 3);
    let ids: Vec<u32> = app.docs[0]
        .editor
        .molecule
        .atoms
        .iter()
        .map(|a| a.id)
        .collect();
    app.docs[0].editor.selected_atoms.extend(ids);
    app.run(&ctx, Command::AddLayout(LayoutKind::Row));
    assert_eq!(app.properties_tab, Tab::Layout);
    assert!(!app.show_properties);
    let id = app.docs[0].editor.selected_layout().unwrap().id;
    assert!(app.menu_state().can_cut, "a frame is cut whole");

    // A setting tried and undone: the frame stays selected, and its tab has its settings.
    let gap = ui::layout_panel::LayoutChange::Gap(5.0);
    app.run(&ctx, Command::Layout(id, gap));
    for back in [Command::Undo, Command::Redo, Command::Undo] {
        app.run(&ctx, back);
        let selected = app.docs[0].editor.selected_layout();
        assert_eq!(selected.map(|f| f.id), Some(id));
        assert_eq!(app.properties_tab, Tab::Layout);
    }

    // Another tab, then a click on the border.
    app.properties_tab = Tab::Design;
    let mut h = crate::ui::appearance::tests::Harness::new();
    let mut appearance = ui::appearance::Appearance::default();
    let mut commands = Vec::new();
    let mut center = egui::Pos2::ZERO;
    let mut canvas = |ui: &mut egui::Ui| {
        center = ui.max_rect().center();
        editor_canvas(
            ui,
            &mut app.docs[0],
            &mut None,
            &mut appearance,
            &mut commands,
        );
    };
    h.frame(Vec::new(), &mut canvas);
    h.frame(Vec::new(), &mut canvas);
    let edge = app.docs[0]
        .editor
        .layout_rect(id, center)
        .unwrap()
        .left_center();
    h.click_at(edge, egui::PointerButton::Primary, |ui| {
        editor_canvas(
            ui,
            &mut app.docs[0],
            &mut None,
            &mut appearance,
            &mut commands,
        );
    });
    assert_eq!(commands, [Command::LayoutTab]);
    app.run(&ctx, commands.remove(0));
    assert_eq!(app.properties_tab, Tab::Layout);
    assert!(!app.show_properties);

    let before = app.docs[0].editor.molecule.clone();
    app.run(&ctx, Command::ReleaseLayout(id));
    assert_eq!(app.status, t!("layout_panel.status.released"));
    let editor = &mut app.docs[0].editor;
    assert_eq!(editor.molecule.atoms, before.atoms);
    assert!(editor.molecule.layouts.is_empty());
    assert!(editor.undo());
    assert_eq!(editor.molecule, before);
    assert!(editor.select_layout(id));
    assert!(editor.delete_copied(), "what a cut takes away");
    assert!(editor.molecule.is_blank());
}

/// The searches are tabs of the right panel: asking for one (from the menu, the toolbar or
/// a button) shows its tab in the 3D view, expanding the panel, and the scan asked for in
/// the assembly view is the assembly panel's. The panel is wider while a search is shown
/// (with a model: without one モデル is shown instead).
#[test]
fn the_searches_open_as_tabs_of_a_wider_right_panel() {
    use ui::view3d::Tab3d;
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    app.show_properties = false;
    app.run(&ctx, Command::OpenConformers);
    assert_eq!(
        (app.view, app.view3d.tab),
        (ViewMode::ThreeD, Tab3d::Conformers)
    );
    assert!(app.show_properties);
    assert!(!app.wide_panel(), "no model: モデル is shown");
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    assert!(app.wide_panel());
    app.view3d.tab = Tab3d::Edit;
    assert!(!app.wide_panel());

    app.view = ViewMode::Assembly;
    app.run(&ctx, Command::OpenScan);
    assert_eq!(app.view, ViewMode::Assembly);
    assert_eq!(app.assembly_view.tab, ui::assembly::PanelTab::Scan);
    assert_eq!(app.view3d.tab, Tab3d::Edit);
    assert!(app.wide_panel());
}

/// What a force field leaves out or is not made for is said beside the model's energy and
/// where a search or a scan under that force field is set up, the assembly's scan included.
#[test]
fn the_panels_say_what_to_know_about_a_force_field() {
    use ui::view3d::Tab3d;
    let gaff = three_d::ForceField::Gaff;
    let said = t!("three_d.caveat.gaff_water", force_field = gaff);
    // The search of two molecules is the dimer search.
    for (force_field, two) in [
        (gaff, false),
        (gaff, true),
        (three_d::ForceField::Mmff94, false),
    ] {
        let mut app = app_with_one_untitled();
        let drawing = app.docs[0].editor.molecule.clone();
        let mut model = water_model();
        if two {
            for i in 0..3 {
                let mut atom = model.atoms[i].clone();
                atom.pos[2] += 3.0;
                model.atoms.push(atom);
            }
            for mut bond in model.bonds.clone() {
                bond.begin += 3;
                bond.end += 3;
                model.bonds.push(bond);
            }
        }
        model.force_field = force_field;
        app.docs[0].assembly.design.components =
            vec![crate::assembly::Component::from_model("water", &model); 2];
        app.docs[0].three_d = three_d::Job::with_model(model, &drawing);
        app.docs[0].three_d.force_field = force_field;
        app.assembly_view.tab = ui::assembly::PanelTab::Scan;
        for (view, tab) in [
            (ViewMode::ThreeD, Tab3d::Model),
            (ViewMode::ThreeD, Tab3d::Conformers),
            (ViewMode::ThreeD, Tab3d::Scan),
            (ViewMode::Assembly, Tab3d::Model),
        ] {
            app.view = view;
            app.view3d.tab = tab;
            let mut h = ui::appearance::tests::Harness::new();
            let mut commands = Vec::new();
            h.frame(Vec::new(), &mut |ui: &mut egui::Ui| {
                app.right_panel(ui, &mut commands);
            });
            let shown = h.labels().contains(&said);
            assert_eq!(
                shown,
                force_field == gaff,
                "{force_field}: {view:?} {tab:?}"
            );
        }
    }
}

/// The 表示 tab's Segments section stays out of the way: collapsed at the end of the tab,
/// and opened without segments only a line and the buttons that make them. A button makes
/// segments in one undoable step with a message in the status bar; a segment's row shows it
/// and selects its atoms when clicked, opens to its settings, and its eye hides it.
#[test]
fn the_display_tabs_segments_stay_out_of_the_way_until_used() {
    use crate::three_d::segments::Action;
    use ui::view3d::Tab3d;
    let mut app = app_with_one_untitled();
    app.view = ViewMode::ThreeD;
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    app.view3d.tab = Tab3d::Display;
    let mut h = ui::appearance::tests::Harness::new();
    let mut commands = Vec::new();
    let header = t!("three_d.segments.header");
    let hint = t!("three_d.segments.hint");
    let by_molecule = t!("three_d.segments.by_molecule");
    let from_selection = t!("three_d.segments.from_selection");

    // In blocks: `show` borrows `app` and `commands`.
    {
        let mut show = |ui: &mut egui::Ui| {
            app.right_panel(ui, &mut commands);
        };
        h.frame(Vec::new(), &mut show);
        let labels = h.labels();
        assert!(labels.iter().any(|l| l == header), "{labels:?}");
        assert!(!labels.iter().any(|l| l == hint), "collapsed");
        h.click(header, &mut show);
        // Past the section's opening animation.
        for _ in 0..30 {
            h.frame(Vec::new(), &mut show);
        }
        assert!(h.labels().iter().any(|l| l == hint));
        assert!(!h.enabled(from_selection), "nothing selected");
        assert!(
            h.labels()
                .iter()
                .all(|l| l != t!("three_d.segments.release_all"))
        );
        h.click(by_molecule, &mut show);
    }
    assert_eq!(commands, [Command::Segments(Action::ByMolecule)]);
    let ctx = egui::Context::default();
    for command in std::mem::take(&mut commands) {
        app.run(&ctx, command);
    }
    assert_eq!(app.status, tn!("three_d.segments.by_molecule_done", 1));
    assert_eq!(app.docs[0].three_d.edit.segments.list.len(), 1);

    // Its row: clicking it selects its atoms; the eye hides it (an undoable step).
    let row = format!("1 UNL A · {}", tn!("three_d.segments.atoms", 3));
    {
        let mut show = |ui: &mut egui::Ui| {
            app.right_panel(ui, &mut commands);
        };
        h.frame(Vec::new(), &mut show);
        assert!(
            h.labels()
                .iter()
                .any(|l| l == &t!("three_d.segments.header_count", count = 1))
        );
        h.click(&row, &mut show);
        h.click(t!("three_d.segments.hide"), &mut show);
        h.click(t!("three_d.segments.open_row"), &mut show);
        assert!(h.labels().iter().any(|l| l == t!("three_d.segments.chain")));
    }
    let edit = &app.docs[0].three_d.edit;
    assert_eq!(edit.selected, [0, 1, 2].into());
    assert!(!edit.segments.list[0].visible);
    assert_eq!(
        edit.undo_label(),
        Some(t!("three_d.segments.undo_settings"))
    );
    assert!(commands.is_empty());

    app.run(&ctx, Command::Segments(Action::ReleaseAll));
    assert!(app.docs[0].three_d.edit.segments.is_empty());
    app.run(&ctx, Command::Undo);
    assert_eq!(app.docs[0].three_d.edit.segments.list.len(), 1);
}

#[test]
fn scans_and_3d_jobs_count_as_running_work_whatever_the_document_says() {
    let mut app = app_with_one_clean_document();
    assert!(!app.work_is_running());

    app.docs[0].scan = Some(crate::scan::Run::running_for_test());
    assert!(!app.docs[0].is_dirty());
    assert!(app.work_is_running());
    app.docs[0].scan.as_mut().unwrap().cancel();
    app.docs[0].scan.as_mut().unwrap().wait();
    assert!(!app.work_is_running());

    app.docs[0].three_d.state = three_d::JobState::Running(three_d::Task::Optimize);
    assert!(app.work_is_running());
}

#[test]
fn a_soft_core_build_counts_as_running_work_and_its_model_is_undoable() {
    let mut app = app_with_one_clean_document();
    let start = crate::softcore::tests::overlapping_butanes();
    app.docs[0].three_d = three_d::Job::with_model(start.clone(), &Default::default());
    app.docs[0].three_d.force_field = three_d::ForceField::Uff;
    app.start_softcore(softcore::Target::Model);
    assert!(app.work_is_running());
    let ctx = egui::Context::default();
    while app.work_is_running() {
        app.poll_softcore(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let model = app.docs[0].three_d.model().unwrap();
    assert_ne!(model.atoms, start.atoms);
    assert!(model.energy.is_finite());
    assert!(app.docs[0].three_d.edit.can_undo());
    assert_eq!(app.docs.len(), 1);
}

/// A push moves the model as it goes, greys out the work that would replace the model,
/// and stops on Stop with the shape it reached as one undoable step, which undo takes
/// back. The start needs the viewer's camera: without one it is refused.
#[test]
fn a_push_moves_the_model_live_and_is_one_undoable_step() {
    let mut app = app_with_one_clean_document();
    let start = three_d::generate_from_molfile(
        include_str!("../../../tests/data/drawn/pentane.mol"),
        three_d::ForceField::Uff,
        three_d::Solvation::default(),
    )
    .unwrap();
    app.docs[0].three_d = three_d::Job::with_model(start.clone(), &Default::default());
    app.docs[0].three_d.force_field = three_d::ForceField::Uff;
    app.view = ViewMode::ThreeD;
    app.view3d.push.kind = three_d::push::PushKind::Spin;
    app.run(&egui::Context::default(), Command::StartPush);
    assert!(app.docs[0].push.is_none(), "no camera yet");
    assert_eq!(app.status, t!("three_d.push.no_view"));

    let front = crate::geometry::ScreenBasis {
        right: [1.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        toward_viewer: [0.0, 0.0, 1.0],
        angstrom_per_point: 0.05,
    };
    let run = crate::push::Run::start(
        &start,
        three_d::ForceField::Uff,
        three_d::Solvation::default(),
        Vec::new(),
        Vec::new(),
        &[],
        &[],
        &app.view3d.push,
        &front,
        None,
    )
    .unwrap();
    app.docs[0].push = Some(run);
    assert!(!app.menu_state().can_optimize_3d && !app.menu_state().can_generate_3d);
    let ctx = egui::Context::default();
    let began = std::time::Instant::now();
    while app.docs[0].three_d.model().unwrap().atoms == start.atoms
        && began.elapsed() < std::time::Duration::from_secs(10)
    {
        app.poll_push(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_ne!(app.docs[0].three_d.model().unwrap().atoms, start.atoms);
    // A few frames more, still one step.
    for _ in 0..5 {
        std::thread::sleep(std::time::Duration::from_millis(40));
        app.poll_push(&ctx);
    }
    app.run(&ctx, Command::StopPush);
    assert!(app.docs[0].push.is_none());
    assert!(app.menu_state().can_optimize_3d);
    let pushed = app.docs[0].three_d.model().unwrap().clone();
    assert_ne!(pushed.atoms, start.atoms);
    assert_eq!(
        app.docs[0].three_d.edit.undo_label(),
        Some(three_d::push::PushKind::Spin.undo_label())
    );
    app.run(&ctx, Command::Undo);
    assert_eq!(app.docs[0].three_d.model().unwrap().atoms, start.atoms);
    assert!(!app.docs[0].three_d.edit.can_undo());
}

#[test]
fn a_built_assembly_opens_as_a_new_document() {
    let mut app = app_with_one_clean_document();
    let start = crate::softcore::tests::overlapping_butanes();
    let built = crate::assembly::build::Built {
        atoms: start.atoms.clone(),
        bonds: start.bonds.clone(),
        molecule_of_atom: (0..start.atoms.len())
            .map(|i| i / (start.atoms.len() / 2))
            .collect(),
        molecule_start: vec![0, start.atoms.len() / 2, start.atoms.len()],
        component_of_molecule: vec![0, 0],
        ..Default::default()
    };
    let run = softcore::Run::start_assembly(
        &built,
        three_d::ForceField::Uff,
        three_d::Solvation::default(),
    )
    .unwrap();
    app.docs[0].softcore = Some(run);
    let ctx = egui::Context::default();
    while app.work_is_running() {
        app.poll_softcore(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(app.docs.len(), 2);
    assert_eq!(app.active, 1);
    let model = app.docs[1].three_d.model().expect("a model");
    assert_eq!(model.atoms.len(), start.atoms.len());
    assert!(!app.docs[1].is_dirty());
    assert!(!app.docs[1].editor.molecule.is_blank());
    assert_eq!(app.view, ViewMode::ThreeD);
}

#[test]
fn a_conformer_search_counts_as_running_work() {
    let mut app = app_with_one_clean_document();
    app.docs[0].conformers = Some(crate::conformer::Run::running_for_test());
    assert!(!app.docs[0].is_dirty());
    assert!(app.work_is_running());
    app.docs[0].conformers.as_mut().unwrap().cancel();
    app.docs[0].conformers.as_mut().unwrap().wait();
    assert!(!app.work_is_running());
}

#[test]
fn a_dimer_search_counts_as_running_work() {
    let mut app = app_with_one_clean_document();
    app.docs[0].dimers = Some(crate::dimer::Run::running_for_test());
    assert!(!app.docs[0].is_dirty());
    assert!(app.work_is_running());
    app.docs[0].dimers.as_mut().unwrap().cancel();
    app.docs[0].dimers.as_mut().unwrap().wait();
    assert!(!app.work_is_running());
}

/// The solvent chosen in the 3D panel is the one the next generation runs in, and the
/// model says so.
#[test]
fn the_solvent_chosen_is_the_one_generated_in() {
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let mol = &mut app.docs[0].editor.molecule;
    let c = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
    let o = mol.add_atom("O".to_owned(), [1.5, 0.0], 0);
    mol.add_bond(c, o, chembuider_rs::BondOrder::Single);
    let water = three_d::Solvation {
        solvent: three_d::Solvent::Water,
        distance_dependent: true,
    };
    app.run(&ctx, Command::SetSolvation(water));
    assert_eq!(app.docs[0].three_d.solvation, water);
    app.run(&ctx, Command::Generate3d);
    while app.docs[0].three_d.is_running() {
        std::thread::sleep(std::time::Duration::from_millis(20));
        app.poll_3d(&ctx);
    }
    let model = app.docs[0].three_d.model().expect(&app.status);
    assert_eq!(model.force_field, three_d::ForceField::Mmff94);
    assert_eq!(model.solvation, water);
}

/// 配座を保ったまま2Dへ from the 3D menu: offered once the model is generated (and after an
/// optimisation), it adds the conformation to the drawing as a new structure beside the
/// original (one undo step), shows the drawing with the new structure selected, and says
/// so; the original is untouched and the model stays current. Not offered once the
/// original changes.
#[test]
fn the_conformation_goes_back_into_the_drawing() {
    let _lang = crate::i18n::ScopedLanguage::new(Lang::En);
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let mol = &mut app.docs[0].editor.molecule;
    let ids: Vec<u32> = (0..4)
        .map(|k| mol.add_atom("C".to_owned(), [k as f32 * 1.3, (k % 2) as f32 * 0.75], 0))
        .collect();
    for w in ids.windows(2) {
        mol.add_bond(w[0], w[1], chembuider_rs::BondOrder::Single);
    }
    let drawn = app.docs[0].editor.molecule.clone();
    assert!(!app.menu_state().can_conformation_to_2d(), "no model yet");
    app.run(&ctx, Command::Generate3d);
    while app.docs[0].three_d.is_running() {
        std::thread::sleep(std::time::Duration::from_millis(20));
        app.poll_3d(&ctx);
    }
    assert!(app.menu_state().can_conformation_to_2d(), "{}", app.status);
    let undo = app.docs[0].editor.undo_stack.len();
    app.run(&ctx, Command::ConformationTo2d);
    assert_eq!(app.view, ViewMode::TwoD);
    assert!(
        app.status.starts_with("The 3D conformation (4 atoms)"),
        "{}",
        app.status
    );
    let doc = &app.docs[0];
    assert_eq!(doc.editor.undo_stack.len(), undo + 1);
    for atom in &drawn.atoms {
        assert_eq!(doc.editor.molecule.atom_by_id(atom.id), Some(atom));
    }
    let new: Vec<u32> = doc
        .editor
        .molecule
        .atoms
        .iter()
        .filter(|a| drawn.atom_by_id(a.id).is_none())
        .inspect(|a| assert!(a.z.is_some() && a.element == "C"))
        .map(|a| a.id)
        .collect();
    assert_eq!(new.len(), 4);
    assert_eq!(doc.editor.molecule.bonds.len(), 2 * drawn.bonds.len());
    assert_eq!(doc.editor.selected_atoms, new.iter().copied().collect());
    assert!(!doc.three_d.is_stale(&doc.editor.molecule));
    assert!(app.menu_state().can_conformation_to_2d());

    let n = app.docs[0]
        .editor
        .molecule
        .add_atom("N".to_owned(), [9.0, 9.0], 0);
    app.docs[0]
        .editor
        .molecule
        .add_bond(ids[3], n, chembuider_rs::BondOrder::Single);
    assert!(
        !app.menu_state().can_conformation_to_2d(),
        "the drawing changed"
    );
    app.run(&ctx, Command::ConformationTo2d);
    assert!(app.status.contains("has changed"), "{}", app.status);
}

/// The 3D menu's generate → (poll) → optimise path, and the panel drawing the result.
#[test]
fn the_3d_menu_generates_and_optimises_in_the_background() {
    // The 3D job's messages, checked in Japanese.
    let _lang = crate::i18n::ScopedLanguage::new(Lang::Ja);
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let mol = &mut app.docs[0].editor.molecule;
    let c = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
    let o = mol.add_atom("O".to_owned(), [1.5, 0.0], 0);
    mol.add_bond(c, o, chembuider_rs::BondOrder::Single);
    assert!(app.menu_state().can_generate_3d);
    assert!(!app.menu_state().has_model_3d);

    let finish = |app: &mut OpenDrawApp| {
        while app.docs[0].three_d.is_running() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.poll_3d(&ctx);
        }
    };
    app.run(&ctx, Command::SetForceField(three_d::ForceField::Uff));
    app.run(&ctx, Command::Generate3d);
    finish(&mut app);
    let model = app.docs[0].three_d.model().expect(&app.status);
    assert_eq!(model.force_field, three_d::ForceField::Uff);
    assert!(app.status.contains("生成しました"), "{}", app.status);
    assert!(app.menu_state().can_optimize_3d && app.menu_state().has_model_3d);

    app.run(&ctx, Command::Optimize3d);
    finish(&mut app);
    assert!(app.docs[0].three_d.model().is_some(), "{}", app.status);
    assert!(app.status.contains("最適化しました"), "{}", app.status);

    // One headless frame of the viewer and the panel with the model in it.
    let mut commands = Vec::new();
    let mut view = ui::view3d::View3d::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let searches = &mut ui::Searches::default();
        ui::view3d::edit_panel(ui, app.docs.first_mut(), &mut view, searches, &mut commands);
        ui::view3d::viewer_area(
            ui,
            "test",
            app.docs.first_mut(),
            &mut view,
            None,
            &mut commands,
        );
    });
    output.textures_delta.clear();
    assert!(commands.is_empty());
}

/// Phenol and a text beside it, with methylamine apart from them when `apart`, and its model
/// generated: of the phenol only (3D化 on it) when `part`, else of the whole drawing.
/// Returns the phenol's ring, its oxygen and the text.
pub(super) fn phenol_in_3d(ctx: &egui::Context, part: bool) -> (OpenDrawApp, Vec<u32>, u32, u32) {
    let mut app = app_with_one_untitled();
    let (ring, o, text) = crate::ui::appearance::tests::phenol(&mut app.docs[0].editor);
    if part {
        let mol = &mut app.docs[0].editor.molecule;
        let c = mol.add_atom("C".to_owned(), [10.0, 0.0], 0);
        let n = mol.add_atom("N".to_owned(), [11.3, 0.0], 0);
        mol.add_bond(c, n, chembuider_rs::BondOrder::Single);
        let scope = three_d::part::target(&app.docs[0].editor.molecule, [], Some(ring[0]))
            .expect("something is drawn");
        assert!(scope.is_some(), "a part of the drawing");
        app.run(ctx, Command::Make3d(scope));
    } else {
        app.run(ctx, Command::Generate3d);
    }
    while app.docs[0].three_d.is_running() {
        std::thread::sleep(std::time::Duration::from_millis(20));
        app.poll_3d(ctx);
    }
    assert!(app.menu_state().can_conformation_to_2d(), "{}", app.status);
    (app, ring, o, text)
}

/// Restyling the drawing — line colour and width (also live, from a 書式 popover), text
/// colour, a shadow, ring shading, bold and italic on a text — changes how it looks, not what its model is of: the model stays
/// current, 配座を保ったまま2Dへ stays offered, and the structure it adds keeps every
/// style. For a model of the whole drawing and of one molecule of it alike.
#[test]
fn restyling_the_drawing_keeps_its_3d_model_current() {
    use chembuider_rs::widget::text_format::FormatChange;
    let ctx = egui::Context::default();
    for part in [false, true] {
        let (mut app, ring, o, text) = phenol_in_3d(&ctx, part);
        // A drag in the 書式 popovers: its changes reach the drawing as they are made.
        let drag = ui::live::Gesture::of_field(egui::Id::unique("restyle"), 0.0);
        let live = |command| Command::Live(drag, Box::new(command));
        let restyles = [
            live(Command::LineWidth(Some(1.2))),
            live(Command::LineWidth(Some(1.6))),
            Command::LineColor(Some([200, 0, 0, 255])),
            Command::LineWidth(Some(2.0)),
            Command::TextColor(Some([0, 0, 200, 255])),
            Command::Shadow(Some(chembuider_rs::Shadow::default())),
            Command::FillRing([255, 230, 0, 255]),
            Command::ClearRingFill,
            Command::FillRing([0, 200, 255, 255]),
            Command::TextFormat(FormatChange::Bold(true)),
            Command::TextFormat(FormatChange::Italic(true)),
        ];
        for command in restyles {
            app.view = ViewMode::TwoD;
            let editor = &mut app.docs[0].editor;
            editor.selected_atoms = ring.iter().copied().chain([o]).collect();
            editor.selected_objects = [text].into();
            let before = editor.molecule.clone();
            let name = format!("{command:?} (part: {part})");
            app.run(&ctx, command);
            let doc = &app.docs[0];
            assert_ne!(doc.editor.molecule, before, "{name} changed nothing");
            assert!(!doc.three_d.is_stale(&doc.editor.molecule), "{name}");
            app.view = ViewMode::ThreeD;
            assert!(app.menu_state().can_conformation_to_2d(), "{name}");
        }

        let styled = app.docs[0].editor.molecule.clone();
        app.run(&ctx, Command::ConformationTo2d);
        assert_eq!(app.view, ViewMode::TwoD, "{}", app.status);
        let mol = &app.docs[0].editor.molecule;
        // The drawing as styled is left as it was, and the conformation is added beside it.
        for atom in &styled.atoms {
            assert_eq!(mol.atom_by_id(atom.id), Some(atom), "part: {part}");
        }
        for bond in &styled.bonds {
            assert!(mol.bonds.contains(bond), "part: {part}");
        }
        let added: Vec<_> = (mol.atoms.iter())
            .filter(|a| styled.atom_by_id(a.id).is_none())
            .collect();
        assert!(!added.is_empty(), "part: {part}");
        assert!(added.iter().all(|a| a.z.is_some()), "part: {part}");
        // The added structure keeps every style.
        assert!(
            (mol.bonds.iter())
                .filter(|b| !styled.bonds.iter().any(|s| s.id == b.id))
                .any(|b| b.color == Some([200, 0, 0, 255]) && b.width == Some(2.0)),
            "part: {part}"
        );
        let oxygen = added.iter().find(|a| a.element == "O").unwrap();
        assert_eq!(oxygen.color, Some([0, 0, 200, 255]));
        assert!(oxygen.shadow.is_some());
        assert_eq!(mol.ring_fills.len(), 2);
        assert!(!app.docs[0].three_d.is_stale(mol));
    }
}

/// Any change to what the model is built from makes it stale: an atom moved, an element,
/// a charge, a bond's order or stereo changed, a bond added, an atom deleted. Undoing the
/// change makes it current again.
#[test]
fn editing_the_structure_makes_its_3d_model_stale() {
    use chembuider_rs::{BondOrder, BondStereo};
    type Edit = fn(&mut chembuider_rs::Molecule, &[u32], u32);
    let edits: [(&str, Edit); 8] = [
        ("move an atom", |m, ring, _| {
            m.atom_by_id_mut(ring[2]).unwrap().pos[0] += 0.3
        }),
        ("change an element", |m, ring, _| {
            m.atom_by_id_mut(ring[3]).unwrap().element = "N".to_owned()
        }),
        ("charge an atom", |m, _, o| {
            m.atom_by_id_mut(o).unwrap().charge = -1
        }),
        ("change a bond's order", |m, ring, _| {
            let b = m.bonds.iter_mut().find(|b| b.begin == ring[0]).unwrap();
            b.order = BondOrder::Single;
        }),
        ("wedge a bond", |m, _, o| {
            let b = m.bonds.iter_mut().find(|b| b.end == o).unwrap();
            b.stereo = BondStereo::WedgeUp;
        }),
        ("add a bond", |m, ring, _| {
            m.add_bond(ring[1], ring[4], BondOrder::Single);
        }),
        ("add an atom", |m, _, o| {
            let n = m.add_atom("N".to_owned(), [4.5, 0.0], 0);
            m.add_bond(o, n, BondOrder::Single);
        }),
        ("delete an atom", |m, _, o| {
            m.remove_atom(o);
        }),
    ];
    let ctx = egui::Context::default();
    for part in [false, true] {
        let (mut app, ring, o, _) = phenol_in_3d(&ctx, part);
        let drawn = app.docs[0].editor.molecule.clone();
        for (name, edit) in edits {
            let mut edited = drawn.clone();
            edit(&mut edited, &ring, o);
            app.docs[0].editor.molecule = edited;
            let doc = &app.docs[0];
            assert!(
                doc.three_d.is_stale(&doc.editor.molecule),
                "{name} (part: {part})"
            );
            assert!(!app.menu_state().can_conformation_to_2d(), "{name}");
            app.docs[0].editor.molecule = drawn.clone();
            assert!(app.menu_state().can_conformation_to_2d(), "{name} undone");
        }
    }
}

/// 3D化 on one molecule of the drawing: the view switches to 3D, and the model is of that
/// molecule only. Editing the other molecule leaves the model current; editing its own makes
/// it stale.
#[test]
fn make_3d_shows_the_molecule_clicked_on_in_the_3d_view() {
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let [_, _, o, c3, n] = draw_two_molecules(&mut app);
    assert_eq!(app.view, ViewMode::TwoD);
    let editor = &app.docs[0].editor;
    let scope = three_d::part::target(&editor.molecule, [], Some(c3)).expect("something is drawn");
    app.run(&ctx, Command::Make3d(scope));
    assert_eq!(app.view, ViewMode::ThreeD);

    assert!(app.docs[0].three_d.is_running());
    while app.docs[0].three_d.is_running() {
        std::thread::sleep(std::time::Duration::from_millis(20));
        app.poll_3d(&ctx);
    }
    let model = app.docs[0].three_d.model().expect(&app.status);
    // Methylamine, CH3NH2: the ethanol is not part of it.
    assert_eq!(model.atoms.len(), 7, "{}", model.formula);
    assert!(!app.docs[0].three_d.is_stale(&app.docs[0].editor.molecule));
    let mol = &mut app.docs[0].editor.molecule;
    let cl = mol.add_atom("Cl".to_owned(), [3.0, 1.0], 0);
    mol.add_bond(o, cl, chembuider_rs::BondOrder::Single);
    assert!(
        !app.docs[0].three_d.is_stale(&app.docs[0].editor.molecule),
        "the other molecule was edited"
    );
    let mol = &mut app.docs[0].editor.molecule;
    mol.atom_by_id_mut(n).unwrap().element = "O".to_owned();
    assert!(app.docs[0].three_d.is_stale(&app.docs[0].editor.molecule));

    // A headless frame of the 3D view's two parts: 3D 編集 for the right panel and the
    // viewer (no renderer here, so it shows the summary).
    let mut commands = Vec::new();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let (docs, view, searches) = (&mut app.docs, &mut app.view3d, &mut app.searches);
        ui::view3d::edit_panel(ui, docs.first_mut(), view, searches, &mut commands);
        ui::view3d::viewer_area(
            ui,
            "test",
            app.docs.first_mut(),
            &mut app.view3d,
            None,
            &mut commands,
        );
    });
    output.textures_delta.clear();
    assert!(commands.is_empty());
}

/// 分子集合体を作成: without a 3D model it says how to make one; with one it becomes the
/// first monomer (once), the assembly view is shown, and the edit menu's undo acts on the
/// assembly there. The panel and viewer draw headless.
#[test]
fn create_assembly_starts_from_the_3d_model_in_the_assembly_view() {
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    app.run(&ctx, Command::SetView(ViewMode::Assembly));
    assert_eq!(app.view, ViewMode::Assembly);
    app.run(&ctx, Command::SetView(ViewMode::TwoD));

    app.run(&ctx, Command::CreateAssembly);
    assert_eq!(app.view, ViewMode::Assembly);
    assert!(app.status.contains("Generate 3D from 2D"), "{}", app.status);
    assert!(app.docs[0].assembly.is_empty());

    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    app.view = ViewMode::ThreeD;
    assert!(app.menu_state().can_create_assembly);
    app.run(&ctx, Command::CreateAssembly);
    assert_eq!(app.view, ViewMode::Assembly);
    let design = &app.docs[0].assembly.design;
    assert_eq!(design.components.len(), 1);
    assert_eq!(design.components[0].name, "H2O");
    assert_eq!(design.components[0].atoms.len(), 3);
    app.run(&ctx, Command::CreateAssembly);
    assert_eq!(
        app.docs[0].assembly.design.components.len(),
        1,
        "added once"
    );

    // Undo from the menu undoes the assembly, not the drawing.
    assert!(app.menu_state().can_undo);
    app.run(&ctx, Command::Undo);
    assert!(app.docs[0].assembly.is_empty());
    app.run(&ctx, Command::Redo);
    assert_eq!(app.docs[0].assembly.design.components.len(), 1);

    app.docs[0]
        .assembly
        .edit(|d| d.steps.push(assembly::Step::new_ring()));
    let mut commands = Vec::new();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        ui::assembly::panel(
            ui,
            app.docs.first_mut(),
            &mut app.assembly_view,
            &mut ui::viewport3d::Display3d::default(),
            &mut app.searches.scan,
            &mut commands,
        );
        ui::assembly::viewer_area(
            ui,
            "test",
            app.docs.first_mut(),
            &mut app.assembly_view,
            &ui::viewport3d::Display3d::default(),
            None,
        );
    });
    output.textures_delta.clear();
    assert!(commands.is_empty());
    assert_eq!(app.docs[0].assembly.built().unwrap().atoms.len(), 18);
}

/// Later changes of the 3D model an assembly was made from — a hand edit, an optimisation,
/// segments made, a model with other atoms — flow into its monomer when the assembly is
/// shown, each one assembly undo step that keeps the steps; what no longer fits is reset
/// and the status bar says so. A monomer read from a file is never touched, nor is one of
/// an opened `.odasm`.
#[test]
fn the_assembly_follows_the_3d_models_changes() {
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    app.run(&ctx, Command::CreateAssembly);
    assert!(app.docs[0].assembly.design.components[0].from_document_model);
    app.docs[0].assembly.edit(|d| {
        d.steps.push(assembly::Step::new_ring());
        d.components[0].orient = Some([1, 0, 2]);
        d.components
            .push(Component::from_model("file", &water_model()));
    });
    let file = app.docs[0].assembly.design.components[1].clone();
    let follow = |app: &mut OpenDrawApp| {
        app.status.clear();
        app.follow_3d_model(&ctx);
        app.status.clone()
    };
    assert_eq!(follow(&mut app), "", "nothing changed");

    // A hand edit in the 3D view.
    {
        let (model, edit) = app.docs[0].three_d.model_and_edit().unwrap();
        let mut coords: Vec<_> = model.atoms.iter().map(|a| a.pos).collect();
        coords[1][0] = 1.2;
        edit.apply(model, coords, "move");
    }
    assert!(follow(&mut app).contains("updated from the 3D model"));
    let design = &app.docs[0].assembly.design;
    assert_eq!(design.components[0].atoms[1].pos[0], 1.2);
    assert_eq!(design.components[0].orient, Some([1, 0, 2]));
    assert_eq!(design.steps.len(), 1);
    assert_eq!(design.components[1], file);

    // An optimisation: the model replaced by one of the same atoms.
    {
        let (model, edit) = app.docs[0].three_d.model_and_edit().unwrap();
        let before = model.clone();
        let mut next = model.clone();
        next.atoms[2].pos[1] = 1.1;
        edit.record_replacement(&before, &next, "optimise");
        *model = next;
    }
    assert!(!follow(&mut app).is_empty());
    assert_eq!(
        app.docs[0].assembly.design.components[0].atoms[2].pos[1],
        1.1
    );

    // Segments made in the 3D view.
    {
        let (model, edit) = app.docs[0].three_d.model_and_edit().unwrap();
        let (segments, _) = edit.segments.with_new(&[0], 3).unwrap();
        edit.set_segments(model, segments, "segment");
    }
    assert!(!follow(&mut app).is_empty());
    assert_eq!(
        app.docs[0].assembly.design.components[0].segments,
        app.docs[0].three_d.edit.segments
    );

    // Undo in the assembly takes it back, and it is not taken again.
    app.view = ViewMode::Assembly;
    app.run(&ctx, Command::Undo);
    assert!(
        app.docs[0].assembly.design.components[0]
            .segments
            .is_empty()
    );
    assert_eq!(follow(&mut app), "");
    assert!(
        app.docs[0].assembly.design.components[0]
            .segments
            .is_empty()
    );

    // Other atoms (a hydrogen taken out): the orientation named it, so it is reset.
    {
        let (model, edit) = app.docs[0].three_d.model_and_edit().unwrap();
        let mut next = model.clone();
        next.atoms.pop();
        next.bonds.pop();
        edit.restructure(model, next, &[Some(0), Some(1), None], "delete");
    }
    let status = follow(&mut app);
    assert!(status.contains("orientation was reset"), "{status}");
    let design = &app.docs[0].assembly.design;
    assert_eq!(design.components[0].atoms.len(), 2);
    assert_eq!(design.components[0].orient, None);
    assert_eq!(design.components[1], file, "the file's monomer stays");
    assert!(app.docs[0].assembly.built().is_ok());

    // An .odasm opened over it: its monomers follow nothing.
    let dir = std::env::temp_dir().join(format!("odc-follow-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.odasm");
    assembly::file::save(&path, &app.docs[0].assembly.design).unwrap();
    app.import_assembly_path(&path);
    assert!(
        app.docs[0]
            .assembly
            .design
            .components
            .iter()
            .all(|c| !c.from_document_model)
    );
    {
        let (model, edit) = app.docs[0].three_d.model_and_edit().unwrap();
        let coords: Vec<_> = model
            .atoms
            .iter()
            .map(|a| [a.pos[0] + 1.0, 0.0, 0.0])
            .collect();
        edit.apply(model, coords, "move");
    }
    let before = app.docs[0].assembly.design.clone();
    assert_eq!(follow(&mut app), "");
    assert_eq!(app.docs[0].assembly.design, before);
    std::fs::remove_dir_all(&dir).ok();
}

/// The canvas's 3D化 is disabled with nothing drawn.
#[test]
fn make_3d_needs_a_drawing() {
    let app = app_with_one_untitled();
    let editor = &app.docs[0].editor;
    assert_eq!(three_d::part::target(&editor.molecule, [], None), None);
}

/// The 3D view's copy is drawn and embedded with the look on screen: its style and its
/// outline.
#[test]
fn the_3d_copy_takes_the_views_style_and_outline() {
    use crate::ui::viewport3d::Style3d;
    let mut app = app_with_one_untitled();
    app.view = ViewMode::ThreeD;
    for (style, kind, outline) in [
        (Style3d::Spheres, LookKind::Standard, true),
        (Style3d::BallAndStick, LookKind::Standard, false),
        (Style3d::Wireframe, LookKind::Paper, false),
        (Style3d::BallAndStick, LookKind::Porcelain, true),
    ] {
        app.view3d.style = style;
        app.view3d.look.kind = kind;
        // The checkbox of the look shown, not another look's.
        app.view3d.outlines = Outlines::from_fn(|k| (k == kind) == outline);
        let look = app.shown_look_3d();
        assert_eq!((look.style, look.outline), (style, outline));
    }
    app.view3d.look.kind = LookKind::Standard;
    // And its look, and whether its background is light (the standard colours follow it).
    let sketch = crate::ui::viewport3d::ViewLook {
        kind: crate::ui::viewport3d::LookKind::Sketch,
        ..crate::ui::viewport3d::ViewLook::STANDARD
    };
    app.view3d.look = sketch;
    let look = app.shown_look_3d();
    assert_eq!(look.look, sketch);
    assert!(look.light_background, "the sketch's paper");
    app.view3d.background = Some([0, 0, 0]);
    assert!(!app.shown_look_3d().light_background, "the colour picked");
    app.view3d.background = None;
    app.view3d.look = crate::ui::viewport3d::ViewLook::STANDARD;
    assert!(!app.shown_look_3d().light_background, "the dark default");
    app.view3d.background = Some([255, 255, 255]);
    assert!(app.shown_look_3d().light_background);
}

/// Every view's 全体表示 button says what it fits and that Ctrl+0 does it too.
#[test]
fn every_view_s_fit_button_names_ctrl_0() {
    let mut app = app_with_one_untitled();
    let mut h = ui::appearance::tests::Harness::new();
    h.ctx
        .all_styles_mut(|style| style.interaction.tooltip_delay = 0.0);
    let mut bars = Bars::default();
    // Something to fit in each view (the button is greyed out, without its tip, otherwise).
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    app.run(&egui::Context::default(), Command::CreateAssembly);
    for (view, tip) in [
        (ViewMode::TwoD, t!("toolbar.fit_drawing_tip")),
        (ViewMode::ThreeD, t!("toolbar.fit_model_tip")),
        (ViewMode::Assembly, t!("toolbar.fit_model_tip")),
    ] {
        app.view = view;
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            h.hover(t!("toolbar.fit"), &mut *show);
            h.frame(Vec::new(), show);
            let expected = format!("{tip} (Ctrl+0)");
            assert!(h.labels().contains(&expected), "{view:?}: {:?}", h.labels());
        });
    }
}

/// Undo and redo in the 3D view act on the model's hand edits, not on the drawing behind it.
#[test]
fn undo_in_the_3d_view_undoes_the_model_s_edit() {
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    app.docs[0].editor.push_undo();
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    app.view = ViewMode::ThreeD;
    assert!(
        !app.menu_state().can_undo,
        "the drawing's undo is not the 3D view's"
    );

    // Move the oxygen, as a drag in the viewer does.
    let (model, edit3d) = app.docs[0].three_d.model_and_edit().unwrap();
    let mut coords = three_d::edit::coords(model);
    coords[0] = [0.0, 0.0, 1.0];
    edit3d.apply(model, coords, "move");
    let oxygen = |app: &OpenDrawApp| app.docs[0].three_d.model().unwrap().atoms[0].pos;
    assert_eq!(oxygen(&app), [0.0, 0.0, 1.0]);
    assert!(app.menu_state().can_undo);
    // The toolbar's undo names the edit it takes back.
    assert!(
        app.menu_state()
            .undo_tip
            .is_some_and(|tip| tip.contains("move")),
        "{:?}",
        app.menu_state().undo_tip
    );
    assert_eq!(app.menu_state().redo_tip, None);

    app.run(&ctx, Command::Undo);
    assert_eq!(oxygen(&app), [0.0, 0.0, 0.0]);
    assert_eq!(app.menu_state().undo_tip, None);
    assert!(
        app.menu_state()
            .redo_tip
            .is_some_and(|tip| tip.contains("move")),
        "{:?}",
        app.menu_state().redo_tip
    );
    // The drawing's undo and redo keep their plain tips.
    app.view = ViewMode::TwoD;
    assert_eq!(app.menu_state().redo_tip, None);
    app.view = ViewMode::ThreeD;
    assert_eq!(app.docs[0].editor.molecule, drawing);
    assert_eq!(
        app.docs[0].editor.undo_stack.len(),
        1,
        "the drawing's history"
    );
    assert!(app.menu_state().can_redo);
    app.run(&ctx, Command::Redo);
    assert_eq!(oxygen(&app), [0.0, 0.0, 1.0]);
}

/// Run frames of `w` until its document's 3D work is done.
pub(super) fn finish_3d(w: &mut Window) {
    while w.app.docs[0].three_d.is_running() {
        std::thread::sleep(std::time::Duration::from_millis(20));
        w.frame(Vec::new());
    }
    // The frame that collects the result.
    w.frame(Vec::new());
}

/// 2D の変更を 3D に: switching to the 3D view regenerates a model the drawing has changed
/// since, as "Regenerate from 2D" does — not while the drawing is shown, and not again
/// after that regeneration is undone, until the drawing changes further. The button still
/// regenerates on demand.
#[test]
fn showing_the_3d_view_regenerates_a_model_the_drawing_changed_since() {
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let [c1, c2, o, ..] = draw_two_molecules(&mut app);
    app.docs[0].three_d.force_field = three_d::ForceField::Uff;
    app.run(&ctx, Command::Generate3d);
    let mut w = Window::new(app);
    finish_3d(&mut w);
    let first = w.app.docs[0].three_d.model().expect("generated").clone();
    let stale = |w: &Window| {
        let doc = &w.app.docs[0];
        doc.three_d.is_stale(&doc.editor.molecule)
    };
    assert!(!stale(&w));
    // A segment of the ethanol, to see carried over.
    w.app.docs[0].three_d.edit.selected = [0, 1, 2].into();
    w.app.run(
        &ctx,
        Command::Segments(three_d::segments::Action::FromSelection),
    );

    // The view switch's commands, as the toolbar and the View menu give them.
    w.app.run(&ctx, Command::SetView(ViewMode::TwoD));
    w.frame(Vec::new());
    let mol = &mut w.app.docs[0].editor.molecule;
    let cl = mol.add_atom("Cl".to_owned(), [3.0, 2.0], 0);
    mol.add_bond(o, cl, chembuider_rs::BondOrder::Single);
    for _ in 0..3 {
        w.frame(Vec::new());
    }
    assert!(stale(&w), "not regenerated while the drawing is shown");
    assert!(!w.app.docs[0].three_d.is_running());

    w.app.run(&ctx, Command::SetView(ViewMode::ThreeD));
    w.frame(Vec::new());
    assert!(w.app.docs[0].three_d.is_running() || !stale(&w));
    finish_3d(&mut w);
    assert!(!stale(&w), "{}", w.app.status);
    let doc = &w.app.docs[0];
    let model = doc.three_d.model().unwrap();
    assert_ne!(model.formula, first.formula);
    assert_eq!(
        doc.three_d.edit.undo_label(),
        Some(t!("three_d.job.undo_generate"))
    );
    let segments = &doc.three_d.edit.segments;
    assert_eq!(segments.list.len(), 1, "carried over");
    let report = t!(
        "three_d.job.carried",
        kept = tn!("three_d.job.carry_segments", 1)
    );
    assert!(w.app.status.ends_with(&report), "{}", w.app.status);
    assert_eq!(doc.three_d.edit.report, Some((report, false)));
    let drawn = doc.three_d.drawing_atoms().unwrap();
    for id in [c1, c2, o] {
        let atom = drawn.iter().position(|&d| d == Some(id)).unwrap();
        assert!(segments.of(atom).is_some(), "drawing atom {id}");
    }

    // Undone in 3D: the old model stays, stale, frame after frame.
    let (model, edit3d) = w.app.docs[0].three_d.model_and_edit().unwrap();
    edit3d.undo(model);
    assert_eq!(w.app.docs[0].three_d.model(), Some(&first));
    for _ in 0..3 {
        w.frame(Vec::new());
    }
    assert!(stale(&w));
    assert!(!w.app.docs[0].three_d.is_running());
    assert_eq!(w.app.docs[0].three_d.model(), Some(&first));

    // The button regenerates on demand.
    w.app.view3d.tab = ui::view3d::Tab3d::Model;
    w.frame(Vec::new());
    w.click(t!("three_d.view.regenerate"));
    finish_3d(&mut w);
    assert!(!stale(&w));
    let (model, edit3d) = w.app.docs[0].three_d.model_and_edit().unwrap();
    edit3d.undo(model);
    w.frame(Vec::new());
    assert!(stale(&w), "undone again");

    // Edited further: regenerated again.
    let mol = &mut w.app.docs[0].editor.molecule;
    mol.atom_by_id_mut(cl).unwrap().element = "Br".to_owned();
    w.frame(Vec::new());
    finish_3d(&mut w);
    assert!(!stale(&w));
    assert!(
        w.app.docs[0]
            .three_d
            .model()
            .unwrap()
            .formula
            .contains("Br")
    );
}

/// While the 3D model is generated or optimised, the button (and the 3D menu's item) that
/// started it cancels it, as wide as before; the other one stays greyed out. The second
/// click of a double click does not cancel what the first started.
#[test]
fn the_button_that_starts_3d_work_cancels_it_while_it_runs() {
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    app.docs[0].three_d.force_field = three_d::ForceField::Uff;
    app.run(&ctx, Command::Generate3d);
    let mut w = Window::new(app);
    finish_3d(&mut w);
    let before = w.app.docs[0].three_d.model().expect("generated").clone();
    let (regenerate, optimize, cancel) = (
        t!("three_d.view.regenerate"),
        t!("three_d.view.optimize"),
        t!("common.cancel"),
    );
    w.app.view3d.tab = ui::view3d::Tab3d::Model;
    w.frame(Vec::new());
    w.frame(Vec::new());
    let has = |w: &Window, label: &str| w.h.labels().iter().any(|l| l == label);
    assert!(!has(&w, cancel) && w.h.enabled(regenerate) && w.h.enabled(optimize));

    // The third time the drawing has changed since, which the panel says in the same row.
    for (stale, task, own, other) in [
        (false, three_d::Task::Generate, regenerate, optimize),
        (false, three_d::Task::Optimize, optimize, regenerate),
        (true, three_d::Task::Optimize, optimize, regenerate),
    ] {
        if stale {
            // Cancelled with the drawing as it is now, it is not regenerated by itself.
            w.app.docs[0].three_d.run_for_test(three_d::Task::Generate);
            draw_two_molecules(&mut w.app);
            w.frame(Vec::new());
            w.click(cancel);
            w.frame(Vec::new());
            assert!(has(&w, t!("three_d.view.stale")));
        }
        // Two atoms picked, which the panel names and measures above its tabs.
        w.app.docs[0].three_d.edit.picked = vec![0, 1];
        w.frame(Vec::new());
        w.frame(Vec::new());
        let (place, beside) = (w.h.pos(own), w.h.pos(other));
        let last = w.h.pos(t!("toolbar.save_image"));
        // Running until it is cancelled.
        w.app.docs[0].three_d.run_for_test(task);
        w.frame(Vec::new());
        assert!(!has(&w, own) && !w.h.enabled(other), "{task:?}");
        assert!(w.h.enabled(cancel), "{task:?}");
        assert_eq!(w.h.pos(cancel), place, "{task:?}: in the same place");
        assert_eq!(w.h.pos(other), beside, "{task:?}: the other stays put");
        assert_eq!(w.h.pos(t!("toolbar.save_image")), last, "{task:?}");
        let menu_item = match task {
            three_d::Task::Generate => t!("menu.three_d.optimize"),
            three_d::Task::Optimize => t!("menu.three_d.generate"),
        };
        with_menu_open(&w.app, "3D", |h| {
            assert!(item_enabled(h, cancel) && !item_enabled(h, menu_item));
        });
        // The commands that start work do nothing meanwhile.
        w.app.run(&ctx, Command::Generate3d);
        w.app.run(&ctx, Command::Optimize3d);
        assert_eq!(w.app.docs[0].three_d.task(), Some(task));

        w.click(cancel);
        let doc = &w.app.docs[0];
        assert!(!doc.three_d.is_running(), "{task:?}");
        assert_eq!(doc.three_d.model(), Some(&before));
        assert_eq!(w.app.status, t!("three_d.job.cancelled"));
        w.frame(Vec::new());
        assert!(!has(&w, cancel) && w.h.enabled(own) && w.h.enabled(other));
    }
}

/// The second click of a double click on a button that starts 3D work does not cancel it.
#[test]
fn a_double_click_does_not_cancel_what_it_started() {
    let mut app = app_with_one_untitled();
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    app.view = ViewMode::ThreeD;
    let mut w = Window::new(app);
    let optimize = w.h.pos(t!("three_d.view.optimize"));
    let press = |pressed| egui::Event::PointerButton {
        pos: optimize,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    w.frame(vec![egui::Event::PointerMoved(optimize)]);
    w.frame(vec![press(true)]);
    w.frame(vec![press(false)]);
    // However soon the real one is done.
    if w.app.docs[0].three_d.is_running() {
        w.app.docs[0].three_d.cancel(&drawing);
    }
    w.app.docs[0].three_d.run_for_test(three_d::Task::Optimize);
    w.frame(Vec::new());
    w.frame(vec![press(true)]);
    w.frame(vec![press(false)]);
    assert!(w.app.docs[0].three_d.is_running());
    w.click(t!("common.cancel"));
    assert!(!w.app.docs[0].three_d.is_running());
}

/// A package saved in the 3D view with a model the drawing has changed since is opened in
/// that view, and the model is regenerated there.
#[test]
fn opening_a_package_in_the_3d_view_regenerates_its_stale_model() {
    let ctx = egui::Context::default();
    let dir = std::env::temp_dir().join(format!("odc-package-regen-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = app_with_one_untitled();
    let [_, _, o, ..] = draw_two_molecules(&mut app);
    app.docs[0].three_d.force_field = three_d::ForceField::Uff;
    app.run(&ctx, Command::Generate3d);
    while app.docs[0].three_d.is_running() {
        std::thread::sleep(std::time::Duration::from_millis(20));
        app.poll_3d(&ctx);
    }
    let mol = &mut app.docs[0].editor.molecule;
    let cl = mol.add_atom("Cl".to_owned(), [3.0, 2.0], 0);
    mol.add_bond(o, cl, chembuider_rs::BondOrder::Single);
    let path = dir.join("stale.odchem");
    app.docs[0].path = Some(path.clone());
    assert_eq!(app.view, ViewMode::ThreeD);
    app.run(&ctx, Command::Save);

    let mut w = Window::new(app_with_one_untitled());
    w.app.run(&ctx, Command::OpenPath(path));
    assert_eq!(w.app.view, ViewMode::ThreeD);
    let doc = &w.app.docs[0];
    assert!(doc.three_d.is_stale(&doc.editor.molecule), "saved stale");
    w.frame(Vec::new());
    finish_3d(&mut w);
    let doc = &w.app.docs[0];
    assert!(
        !doc.three_d.is_stale(&doc.editor.molecule),
        "{}",
        w.app.status
    );
    assert_eq!(
        doc.three_d.edit.undo_label(),
        Some(t!("three_d.job.undo_generate"))
    );
    std::fs::remove_dir_all(dir).ok();
}

/// Nothing is generated by showing the 3D view without a model, nor for a model read from
/// a 3D file.
#[test]
fn showing_the_3d_view_makes_no_first_model_and_leaves_one_read_from_a_file() {
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    let mut w = Window::new(app);
    w.app.run(
        &egui::Context::default(),
        Command::SetView(ViewMode::ThreeD),
    );
    for _ in 0..3 {
        w.frame(Vec::new());
    }
    assert!(matches!(
        w.app.docs[0].three_d.state,
        three_d::JobState::Idle
    ));

    let drawing = w.app.docs[0].editor.molecule.clone();
    w.app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    w.app.docs[0]
        .editor
        .molecule
        .add_atom("N".to_owned(), [20.0, 0.0], 0);
    for _ in 0..3 {
        w.frame(Vec::new());
    }
    let doc = &w.app.docs[0];
    assert!(doc.three_d.is_stale(&doc.editor.molecule));
    assert!(!doc.three_d.is_running());
    assert_eq!(doc.three_d.model(), Some(&water_model()));
}

/// Fitting the drawing (the toolbar's button, Ctrl+0, a double-click on empty canvas) glides
/// there: the frame it is asked for in still shows the view as it was, and it ends where the
/// editor's own fit is. A press on the way stops it.
#[test]
fn fitting_the_drawing_glides_there() {
    use egui::{Key, Modifiers};
    let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    let mut w = Window::new(app);
    let view = |w: &Window| (w.app.docs[0].editor.zoom, w.app.docs[0].editor.pan);
    let settle = |w: &mut Window| (0..40).for_each(|_| w.frame(Vec::new()));
    settle(&mut w);
    w.app.docs[0].editor.request_fit();
    w.frame(Vec::new());
    let fit = view(&w);
    let away = (fit.0 * 4.0, egui::vec2(900.0, 700.0));
    let empty = w.h.pos(t!("toolbar.fit")) + egui::vec2(300.0, 300.0);
    let press = |pressed| egui::Event::PointerButton {
        pos: empty,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for asked in ["button", "key", "double-click"] {
        let editor = &mut w.app.docs[0].editor;
        (editor.zoom, editor.pan) = away;
        editor.tool = chembuider_rs::Tool::Select;
        w.frame(vec![egui::Event::PointerMoved(empty)]);
        w.frame(Vec::new());
        assert_eq!(view(&w), away, "{asked}");
        match asked {
            "button" => w.click(t!("toolbar.fit")),
            "key" => {
                let passes = w.h.ctx.cumulative_pass_nr();
                w.key(Key::Num0, ctrl);
                // Three frames, and the pass that showed the fit, not painted.
                assert_eq!(w.h.ctx.cumulative_pass_nr() - passes, 3 + 1);
            }
            _ => {
                for pressed in [true, false, true, false] {
                    w.frame(vec![press(pressed)]);
                }
            }
        }
        let mut zooms = vec![away.0];
        for _ in 0..40 {
            zooms.push(view(&w).0);
            w.frame(Vec::new());
        }
        assert_eq!(view(&w), fit, "{asked}: arrived");
        assert!(zooms.is_sorted_by(|a, b| a >= b), "{asked}: {zooms:?}");
        // No step is a jump: at most a fifth of the way in one frame.
        let longest = zooms
            .windows(2)
            .map(|z| (z[0] / z[1]).ln())
            .fold(0.0, f32::max);
        assert!(longest < 4f32.ln() / 5.0, "{asked}: {zooms:?}");
    }

    (w.app.docs[0].editor.zoom, w.app.docs[0].editor.pan) = away;
    w.key(Key::Num0, ctrl);
    for _ in 0..5 {
        w.frame(Vec::new());
    }
    w.frame(vec![press(true)]);
    w.frame(vec![press(false)]);
    let stopped = view(&w);
    settle(&mut w);
    assert_eq!(view(&w), stopped);
    assert!(stopped != away && stopped != fit);
}

/// The 3D and the assembly view are shown in a window wider than the GPU's largest texture.
#[test]
#[ignore = "draws on a GPU: run with --ignored"]
fn the_3d_views_are_shown_wider_than_the_gpu_can_draw() {
    use crate::ui::viewport3d::tests::headless_render_state;
    let Some(render_state) = headless_render_state() else {
        eprintln!("no GPU: skipped");
        return;
    };
    let max_side = render_state.device.limits().max_texture_dimension_2d;
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    app.run(&ctx, Command::CreateAssembly);
    let look = app.view3d.display().look;
    while !app.view3d.compile_shaders(&render_state, &ctx)
        || !(app.assembly_view).compile_shaders(look, &render_state, &ctx)
    {
        std::thread::yield_now();
    }
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(max_side as f32 + 1500.0, 300.0),
        )),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| {
        let area = ui.max_rect();
        let state = Some(&render_state);
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            let doc = app.docs.get_mut(0);
            ui::view3d::viewer_area(ui, "test", doc, &mut app.view3d, state, &mut Vec::new());
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            let (doc, display) = (app.docs.get_mut(0), app.view3d.display());
            let view = &mut app.assembly_view;
            ui::assembly::viewer_area(ui, "test", doc, view, &display, state);
        });
    });
    output.textures_delta.clear();
    assert!(app.view3d.render_png(&render_state).is_ok(), "3D shown");
    let assembly = app.assembly_view.render_png(&render_state);
    assert!(assembly.is_ok(), "assembly shown");
}
