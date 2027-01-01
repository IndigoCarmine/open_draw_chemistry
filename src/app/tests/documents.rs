//! Opening, closing and saving documents.

use super::*;
use crate::app::OpenDrawApp;
use crate::app::closing::PendingClose;
use crate::app::opening::MAX_RECENT;
use crate::assembly;

/// A download ending must not take a running scan down with it.
#[test]
fn a_finished_download_does_not_quit_during_a_scan() {
    let mut app = app_with_one_clean_document();
    app.docs[0].scan = Some(crate::scan::Run::running_for_test());
    app.update = UpdateFlow::downloaded(update::install::Prepared::for_test());

    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        app.update_update(&ui.ctx().clone());
    });
    output.textures_delta.clear();
    assert_eq!(app.update.view(), update::flow::View::Ready);
    assert!(!app.quit_confirmed);
    app.docs[0].scan.as_mut().unwrap().cancel();
    app.docs[0].scan.as_mut().unwrap().wait();
}

#[test]
fn a_finished_download_quits_when_nothing_is_running() {
    let mut app = app_with_one_clean_document();
    app.update = UpdateFlow::downloaded(update::install::Prepared::for_test());
    app.update_update(&egui::Context::default());
    assert!(app.quit_confirmed);
    assert!(app.update.is_quitting());
}

/// A file holding one carbon atom, in a fresh directory.
pub(super) fn one_atom_file(name: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("odc-app-test-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let mut mol = chembuider_rs::Molecule::default();
    mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
    io::save(&path, Format::from_path(&path).unwrap(), &mol, None).unwrap();
    (dir, path)
}

#[test]
fn opening_a_file_replaces_an_untouched_untitled_document() {
    let (dir, path) = one_atom_file("a.cdx");
    let mut app = app_with_one_untitled();
    app.open_path(&path);
    assert_eq!(app.docs.len(), 1);
    assert_eq!(app.docs[0].title(), "a.cdx");
    assert_eq!(app.recent, vec![path]);
    std::fs::remove_dir_all(dir).ok();
}

/// The installer's file association starts the app with `"%1"`, and `main` hands each
/// argument on as a `PathBuf`, unchanged: a package at a path with spaces and characters
/// outside ASCII opens as given.
#[test]
fn a_package_opens_from_a_path_with_spaces_and_non_ascii_characters() {
    let dir = std::env::temp_dir().join(format!("odc app test {} 化学 ü", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ベンゼン 1.odchem");
    let mut app = app_with_one_untitled();
    let mol = &mut app.docs[0].editor.molecule;
    mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
    app.docs[0].save_as(&path, Format::Package).unwrap();

    let mut reopened = app_with_one_untitled();
    reopened.open_path(&path);
    assert_eq!(reopened.docs.len(), 1, "{}", reopened.status);
    assert_eq!(reopened.docs[0].title(), "ベンゼン 1.odchem");
    assert_eq!(reopened.docs[0].editor.molecule.atoms.len(), 1);
    assert_eq!(reopened.recent, vec![path]);
    std::fs::remove_dir_all(dir).ok();
}

/// A file saved here and changed in another program since opens as a standard file, and
/// the status bar says the extra data saved with it was not used; opened unchanged, it says
/// nothing of it.
#[test]
fn opening_a_file_changed_elsewhere_says_its_extra_data_was_not_used() {
    use chembuider_rs::molecule::cdx::{
        cdxml_document, cdxml_of_document, document_tag, set_document_tag,
    };
    const TAG: &str = "ODC/Molecule";
    let (dir, path) = one_atom_file("saved.cdxml");
    let mut app = app_with_one_untitled();
    app.open_path(&path);
    assert_eq!(app.status, "Opened saved.cdxml");
    // As another program leaves it once the drawing is edited: the tag no longer describes
    // the drawing.
    let mut doc = cdxml_document(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let tag = document_tag(&doc, TAG).unwrap();
    let mut stale: serde_json::Value = serde_json::from_str(&tag).unwrap();
    stale["fingerprint"] = "0".into();
    stale["outline"]["atoms"] = serde_json::json!([]);
    set_document_tag(&mut doc, TAG, &stale.to_string());
    let edited = dir.join("edited.cdxml");
    std::fs::write(&edited, cdxml_of_document(&doc)).unwrap();
    app.open_path(&edited);
    assert_eq!(app.docs.len(), 2);
    assert_eq!(
        app.status,
        format!("Opened edited.cdxml{}", t!("io.summary.extended_changed"))
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn opening_an_open_file_switches_to_its_tab() {
    let (dir, path) = one_atom_file("b.cdxml");
    let mut app = app_with_one_untitled();
    app.open_path(&path);
    app.new_document();
    assert_eq!(app.active, 1);
    app.open_path(&path);
    assert_eq!(app.docs.len(), 2);
    assert_eq!(app.active, 0);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn an_unreadable_file_leaves_the_documents_alone() {
    let mut app = app_with_one_untitled();
    app.open_path(Path::new("does/not/exist.cdx"));
    app.open_path(Path::new("picture.png"));
    assert_eq!(app.docs.len(), 1);
    assert!(app.recent.is_empty());
    assert!(app.status.contains("picture.png"));
}

#[test]
fn opening_a_3d_file_shows_its_model_and_saves_elsewhere() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/ethanol.xyz");
    let mut app = app_with_one_untitled();
    app.view = ViewMode::TwoD;
    app.open_path(&path);
    assert_eq!(
        app.docs.len(),
        1,
        "replaces the untouched untitled document"
    );
    let doc = &app.docs[0];
    assert_eq!(doc.title(), "ethanol.xyz");
    assert!(doc.three_d.model().is_some(), "{}", app.status);
    assert_eq!(doc.editor.molecule.atoms.len(), 3);
    assert_eq!(app.view, ViewMode::ThreeD, "the 3D view is shown");
    assert_eq!(app.recent, vec![path.clone()]);
    assert!(app.status.contains("Save as…"), "{}", app.status);
    // Opening it again switches to it rather than reading it twice.
    app.new_document();
    app.open_path(&path);
    assert_eq!((app.docs.len(), app.active), (2, 0));
}

#[test]
fn recent_files_are_newest_first_and_capped() {
    let mut app = OpenDrawApp::default();
    for i in 0..MAX_RECENT + 3 {
        app.remember(Path::new(&format!("{i}.cdx")));
    }
    app.remember(Path::new("5.cdx"));
    assert_eq!(app.recent.len(), MAX_RECENT);
    assert_eq!(app.recent[0], PathBuf::from("5.cdx"));
    assert_eq!(
        app.recent
            .iter()
            .filter(|p| p.as_path() == Path::new("5.cdx"))
            .count(),
        1
    );
}

#[test]
fn closing_asks_only_when_there_are_unsaved_changes() {
    let mut app = app_with_one_untitled();
    app.new_document();
    app.docs[1]
        .editor
        .molecule
        .add_atom("C".to_owned(), [0.0, 0.0], 0);

    app.close_tab(1);
    assert_eq!(app.pending_close, Some(PendingClose::Tab(1)));
    assert_eq!(app.docs.len(), 2);

    app.pending_close = None;
    app.close_tab(0);
    assert_eq!(app.docs.len(), 1);
    assert_eq!(app.active, 0);
    assert!(app.docs[0].is_dirty());
}

/// A ChemDraw document whose file is up to date but whose 3D model is not in it: closing
/// the tab or quitting asks, and the window title marks it unsaved.
#[test]
fn closing_asks_about_3d_work_a_chemdraw_file_cannot_hold() {
    let ctx = egui::Context::default();
    let dir = std::env::temp_dir().join(format!("odc-close-3d-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    app.docs[0]
        .save_as(&dir.join("drawn.cdx"), Format::Cdx)
        .unwrap();
    app.close_tab(0);
    assert_eq!(app.docs.len(), 0, "a saved drawing closes at once");

    app.new_document();
    draw_two_molecules(&mut app);
    app.docs[0]
        .save_as(&dir.join("drawn.cdx"), Format::Cdx)
        .unwrap();
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    assert!(!app.docs[0].is_dirty());
    app.close_tab(0);
    assert_eq!(app.pending_close, Some(PendingClose::Tab(0)));
    assert_eq!(app.docs.len(), 1);
    app.pending_close = None;
    app.request_quit(&ctx);
    assert_eq!(app.pending_close, Some(PendingClose::Quit));
    assert!(!app.quit_confirmed);
    app.update_window_title(&ctx);
    assert!(app.window_title.contains('●'), "{}", app.window_title);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn removing_a_tab_keeps_the_active_document() {
    let mut app = app_with_one_untitled();
    app.new_document();
    app.new_document();
    app.active = 2;
    app.remove_tab(0);
    assert_eq!(app.docs[app.active].title(), "Untitled 3");
    app.remove_tab(1);
    assert_eq!(app.active, 0);
    app.remove_tab(0);
    assert!(app.docs.is_empty());
    assert_eq!(app.active, 0);
}

#[test]
fn reloading_fragments_reaches_every_open_editor() {
    let dir = std::env::temp_dir().join(format!("odc-app-frag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut app = app_with_one_untitled();
    app.fragment_store = FragmentStore::at(&dir);
    app.new_document();

    let editor = &mut app.docs[0].editor;
    let a = editor.molecule.add_atom("C".to_owned(), [0.0, 0.0], 0);
    let b = editor.molecule.add_atom("N".to_owned(), [1.5, 0.0], 0);
    editor
        .molecule
        .add_bond(a, b, chembuider_rs::BondOrder::Triple);
    editor.selected_atoms.extend([a, b]);
    let def = fragments::selection_fragment(editor, "MyCN").unwrap();
    app.fragment_store.save(&def).unwrap();
    app.reload_fragments();

    assert!(app.config.resolve_fragment("MyCN").is_some());
    for doc in &app.docs {
        assert!(doc.editor.config.resolve_fragment("MyCN").is_some());
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// A saved `.odasm` opens into the active document's assembly, as one undo step.
#[test]
fn an_assembly_file_opens_into_the_active_document() {
    let ctx = egui::Context::default();
    let dir = std::env::temp_dir().join(format!("odc-app-asm-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rosette.odasm");
    let design = assembly::Design {
        components: vec![assembly::Component::from_model("water", &water_model())],
        steps: vec![assembly::Step::new_ring(), assembly::Step::new_stack()],
        ..Default::default()
    };
    assembly::file::save(&path, &design).unwrap();

    let mut app = app_with_one_untitled();
    app.import_assembly_path(&path);
    assert_eq!(app.view, ViewMode::Assembly);
    assert_eq!(app.docs[0].assembly.design, design);
    assert_eq!(app.docs[0].assembly.built().unwrap().molecule_count(), 60);
    app.run(&ctx, Command::Undo);
    assert!(app.docs[0].assembly.is_empty());

    app.import_assembly_path(&dir.join("missing.odasm"));
    assert!(app.status.contains("Could not open"), "{}", app.status);
    std::fs::remove_dir_all(&dir).ok();
}

/// A package document's Save saves the whole document in every view, the assembly view
/// too (the package holds the assembly): under the document's own label, and its assembly
/// edits count as unsaved changes.
#[test]
fn a_package_s_save_saves_the_document_in_the_assembly_view() {
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    let dir = std::env::temp_dir().join(format!("odc-package-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("drawing.odchem");
    assert_eq!(app.docs[0].format, Format::Package, "the default format");
    app.docs[0].path = Some(path.clone());
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    app.run(&ctx, Command::CreateAssembly);
    assert_eq!(app.view, ViewMode::Assembly);
    let state = app.menu_state();
    assert!(state.has_document);
    let mut h = ui::appearance::tests::Harness::new();
    let mut bars = Bars::default();
    let bar_save = format!("{} (Ctrl+S)", t!("toolbar.save"));
    on_toolbar(&mut h, &mut app, &mut bars, |h, _| {
        assert!(h.enabled(&bar_save));
    });
    with_menu_open(&app, t!("menu.file.title"), |h| {
        assert!(item_enabled(h, t!("menu.file.save")));
    });

    app.run(&ctx, Command::Save);
    assert!(!app.docs[0].is_dirty(), "{}", app.status);
    let saved = io::package::load(&path).unwrap();
    assert_eq!(saved.assembly, app.docs[0].assembly.design);
    assert_eq!(
        saved.view.unwrap().mode,
        ViewMode::Assembly,
        "the view shown"
    );
    app.docs[0]
        .assembly
        .edit(|d| d.steps.push(assembly::Step::new_ring()));
    assert!(app.docs[0].is_dirty());
    std::fs::remove_dir_all(&dir).ok();
}

/// Opening a package (from the dialog, the recent files, a drop or the command line, all
/// through `open_path`) shows it in the view it was saved in, at the zoom and pan it was
/// saved at, with its 3D model; a view with nothing to show falls back to the drawing.
#[test]
fn opening_a_package_restores_its_view() {
    let ctx = egui::Context::default();
    let dir = std::env::temp_dir().join(format!("odc-package-open-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    let drawing = app.docs[0].editor.molecule.clone();
    app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
    app.run(&ctx, Command::CreateAssembly);
    app.docs[0].editor.zoom = 2.0;
    app.docs[0].editor.pan = egui::vec2(10.0, -20.0);
    // Saved with no frame drawn to note the view: Save notes it itself.
    let with_assembly = dir.join("assembly.odchem");
    app.docs[0].path = Some(with_assembly.clone());
    app.run(&ctx, Command::Save);
    app.view = ViewMode::ThreeD;
    let in_3d = dir.join("in 3d.odchem");
    app.docs[0].path = Some(in_3d.clone());
    app.run(&ctx, Command::Save);
    app.docs[0].three_d = three_d::Job::default();
    let no_model = dir.join("no model.odchem");
    app.docs[0].path = Some(no_model.clone());
    app.run(&ctx, Command::Save);

    let mut app = app_with_one_untitled();
    app.view = ViewMode::TwoD;
    app.open_path(&with_assembly);
    assert_eq!(
        app.docs.len(),
        1,
        "replaces the untouched untitled document"
    );
    assert_eq!(app.view, ViewMode::Assembly);
    assert_eq!(app.docs[0].editor.zoom, 2.0);
    assert_eq!(app.docs[0].editor.pan, egui::vec2(10.0, -20.0));
    assert_eq!(app.recent, vec![with_assembly.clone()]);
    assert!(!app.docs[0].is_dirty());
    assert_eq!(app.status, "Opened assembly.odchem");

    // Saved in the 3D view with its model: the model is shown.
    app.open_path(&in_3d);
    assert_eq!(app.docs.len(), 2);
    assert_eq!(app.view, ViewMode::ThreeD);
    assert_eq!(app.docs[1].three_d.model(), Some(&water_model()));
    assert!(!app.docs[1].is_dirty());
    // Saved in the 3D view without one: the drawing is.
    app.open_path(&no_model);
    assert_eq!(app.docs.len(), 3);
    assert_eq!(app.view, ViewMode::TwoD);

    // What is not a package says why.
    let fake = dir.join("fake.odchem");
    std::fs::write(&fake, b"not a zip").unwrap();
    app.open_path(&fake);
    assert_eq!(app.docs.len(), 3);
    assert!(app.status.contains("not a ZIP"), "{}", app.status);
    std::fs::remove_dir_all(&dir).ok();
}

/// Saving while a scan runs says the file is without it; opening a package whose scan
/// cannot be read opens the rest and says the scan was left out.
#[test]
fn results_left_out_of_a_package_are_said_to_be() {
    let ctx = egui::Context::default();
    let dir = std::env::temp_dir().join(format!("odc-app-results-left-out-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = app_with_one_untitled();
    draw_two_molecules(&mut app);
    app.docs[0].scan = Some(crate::scan::Run::running_for_test());
    let path = dir.join("scanning.odchem");
    app.docs[0].path = Some(path.clone());
    app.run(&ctx, Command::Save);
    assert!(
        app.status
            .ends_with(t!("io.package.saved_without_running_scan")),
        "{}",
        app.status
    );
    app.docs[0].scan.as_mut().unwrap().cancel();

    // The same file with a scan.json that cannot be read.
    let bytes = std::fs::read(&path).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        writer.raw_copy_file(archive.by_index(i).unwrap()).unwrap();
    }
    writer
        .start_file(
            io::package::part::SCAN,
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
    std::io::Write::write_all(&mut writer, b"{}").unwrap();
    let damaged = dir.join("damaged.odchem");
    std::fs::write(&damaged, writer.finish().unwrap().into_inner()).unwrap();
    let mut app = app_with_one_untitled();
    app.open_path(&damaged);
    assert_eq!(app.docs.len(), 1);
    assert!(app.docs[0].scan.is_none());
    assert!(
        app.status.starts_with("Opened damaged.odchem"),
        "{}",
        app.status
    );
    assert!(app.status.contains("parameter scan"), "{}", app.status);
    assert!(
        app.status.contains(io::package::part::SCAN),
        "{}",
        app.status
    );
    std::fs::remove_dir_all(&dir).ok();
}
