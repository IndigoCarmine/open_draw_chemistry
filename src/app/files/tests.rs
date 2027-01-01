use std::path::{Path, PathBuf};

use egui::{Key, Modifiers};

use super::super::OpenDrawApp;
use super::super::dialogs::answers;
use super::*;
use crate::assembly::{Component, Design, Step};
use crate::export::Format as FileFormat;
use crate::ui::Command;
use crate::ui::appearance::tests::Harness;

/// A folder of the test's own, removed when it ends.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("odc-files-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The names of the files in it, sorted.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn untitled() -> OpenDrawApp {
    let mut app = OpenDrawApp::default();
    app.new_document();
    app
}

fn draw(app: &mut OpenDrawApp) {
    let mol = &mut app.docs[app.active].editor.molecule;
    let c = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
    let o = mol.add_atom("O".to_owned(), [1.3, 0.75], 0);
    mol.add_bond(c, o, chembuider_rs::BondOrder::Single);
}

/// An app whose document has something of every kind to export but dimers.
fn with_everything() -> OpenDrawApp {
    let mut app = untitled();
    app.docs[0] = crate::document::tests::with_results();
    draw(&mut app);
    app.run(&egui::Context::default(), Command::CreateAssembly);
    app.view = ViewMode::TwoD;
    app
}

fn water() -> Component {
    let model = three_d::read::read(
        StructureFormat::Xyz,
        "3\nwater\nO 0 0 0\nH 0.96 0 0\nH -0.24 0.93 0\n",
    );
    Component::from_model("water", &model.unwrap().model.unwrap())
}

fn design() -> Design {
    Design {
        components: vec![water()],
        steps: vec![Step::new_ring()],
        ..Default::default()
    }
}

/// The dialogs' lists of formats, by extension.
fn offered() -> Vec<Vec<&'static str>> {
    let formats = |d: Dialog| d.formats.into_iter().flat_map(|(_, e)| e).collect();
    answers::asked().into_iter().map(formats).collect()
}

/// The rows of the menu opened by clicking `path`, each with whether it is enabled.
fn rows(app: &OpenDrawApp, path: &[&str]) -> Vec<(String, bool)> {
    let mut h = Harness::new();
    let mut appearance = Default::default();
    let state = app.menu_state();
    let mut out = Vec::new();
    let mut show =
        |ui: &mut egui::Ui| crate::ui::menu::menu_bar(ui, &state, &mut appearance, &mut out);
    h.frame(Vec::new(), &mut show);
    let mut before = h.labels();
    for name in path {
        before = h.labels();
        h.click(name, &mut show);
        h.frame(Vec::new(), &mut show);
    }
    let new = h.labels().into_iter().filter(|l| !before.contains(l));
    // One without a shortcut has a space for it.
    new.map(|l| (l.trim_end().to_owned(), h.enabled(&l)))
        .collect()
}

fn row(name: &str, enabled: bool) -> (String, bool) {
    (name.to_owned(), enabled)
}

#[test]
fn the_file_menu_has_its_rows() {
    let file = |app: &OpenDrawApp| rows(app, &["File"]);
    let expected = |document: bool| {
        vec![
            row("New Ctrl+N", true),
            row("Open… Ctrl+O", true),
            row("Open recent", false),
            row("Import", true),
            row("Save Ctrl+S", document),
            row("Save as… Ctrl+Shift+S", document),
            row("Export", true),
            row("Close Ctrl+W", document),
            row("Quit", true),
        ]
    };
    assert_eq!(file(&OpenDrawApp::default()), expected(false));
    assert_eq!(file(&untitled()), expected(true));

    let import = |app: &OpenDrawApp| rows(app, &["File", "Import"]);
    for (app, document) in [(OpenDrawApp::default(), false), (untitled(), true)] {
        assert_eq!(
            import(&app),
            [
                row("Add as a monomer…", document),
                row("Load an assembly…", document)
            ]
        );
    }
}

/// Each row of Export can be used when there is that thing, in whatever view.
#[test]
fn the_export_rows_are_enabled_by_what_there_is() {
    let export = |app: &OpenDrawApp| {
        let rows = rows(app, &["File", "Export"]);
        let names: Vec<&str> = rows.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "What is shown… Ctrl+Shift+E",
                "2D figure…",
                "3D model…",
                "Assembly…",
                "Conformer search results…",
                "Dimer search results…",
                "Scan results…",
            ]
        );
        rows.iter().map(|(_, enabled)| *enabled).collect::<Vec<_>>()
    };
    let (yes, no) = (true, false);
    assert_eq!(export(&OpenDrawApp::default()), [no; 7]);
    let mut app = untitled();
    assert_eq!(export(&app), [no; 7]);
    draw(&mut app);
    assert_eq!(export(&app), [yes, yes, no, no, no, no, no]);
    app.view = ViewMode::ThreeD;
    assert_eq!(export(&app), [no, yes, no, no, no, no, no]);

    let mut app = with_everything();
    for view in ViewMode::ALL {
        app.view = view;
        assert_eq!(export(&app), [yes, yes, yes, yes, yes, no, yes], "{view:?}");
    }
}

/// A command given though its row is greyed out (a key) opens no dialog and says why.
#[test]
fn what_cannot_be_exported_says_why() {
    let ctx = egui::Context::default();
    let mut app = untitled();
    for subject in Subject::ALL {
        app.status.clear();
        app.run(&ctx, Command::Export(subject));
        assert_eq!(
            Some(app.status.as_str()),
            refusal(app.docs.first(), subject)
        );
        assert!(!app.status.is_empty(), "{subject:?}");
    }
    let mut none = OpenDrawApp::default();
    for command in [
        Command::ExportShown,
        Command::AssemblyAddFile,
        Command::AssemblyOpen,
    ] {
        none.status.clear();
        none.run(&ctx, command);
        assert_eq!(none.status, t!("menu.file.needs.document"));
    }
    none.run(&ctx, Command::Save);
    none.run(&ctx, Command::SaveAs);
    assert_eq!(answers::asked(), []);
}

/// Ctrl+Shift+E exports what the view shows, and is no Save.
#[test]
fn the_shortcut_exports_what_the_view_shows() {
    let mut app = with_everything();
    for (view, first) in [
        (ViewMode::TwoD, "png"),
        (ViewMode::ThreeD, "mol"),
        (ViewMode::Assembly, "pdb"),
    ] {
        let ctx = egui::Context::default();
        let modifiers = Modifiers::COMMAND | Modifiers::CTRL | Modifiers::SHIFT;
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::E,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let mut commands = Vec::new();
        ctx.run_ui(input, |ui| {
            crate::ui::app_keys::take_app_keys(ui.ctx(), view, &mut commands);
        })
        .textures_delta
        .clear();
        assert_eq!(commands, [Command::ExportShown]);
        app.view = view;
        app.run(&ctx, Command::ExportShown);
        let asked = offered();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0][0], first);
        assert_eq!(app.view, view);
    }
}

/// 保存 and 名前を付けて保存 write the document in every view: only document formats are
/// offered, and the file is the document's.
#[test]
fn save_saves_the_document_in_every_view() {
    let ctx = egui::Context::default();
    let dir = Dir::new("save");
    for view in ViewMode::ALL {
        for format in [Format::Package, Format::Cdxml] {
            let mut app = with_everything();
            app.view = view;
            app.docs[0].format = format;
            let mut formats = vec![format.extension()];
            formats.extend(["odchem", "cdx", "cdxml"]);
            formats.dedup();
            if format == Format::Cdxml {
                formats.pop();
            }
            for command in [Command::Save, Command::SaveAs] {
                app.run(&ctx, command);
                assert_eq!(offered(), [formats.clone()], "{view:?}");
                assert_eq!(app.docs[0].path, None, "cancelled");
            }
            // A name with another extension is a document's all the same.
            let name = format!("{view:?}-{format:?}");
            answers::give(dir.file(&format!("{name}.xyz")));
            app.run(&ctx, Command::Save);
            let path = dir.file(&format!("{name}.{}", format.extension()));
            assert_eq!(app.docs[0].path.as_ref(), Some(&path));
            assert_eq!(app.docs[0].format, format);
            assert!(!app.docs[0].is_dirty());
            assert_eq!(app.view, view);
            // Then to that file, without asking.
            answers::asked();
            draw(&mut app);
            let old = std::fs::read(&path).unwrap();
            app.run(&ctx, Command::Save);
            assert_eq!(answers::asked(), []);
            assert_ne!(std::fs::read(&path).unwrap(), old);
            // What a ChemDraw file has no place for is said, and is still unsaved work.
            assert_eq!(
                app.status.contains("Not in this file"),
                format != Format::Package,
                "{}",
                app.status
            );
            assert_eq!(app.docs[0].has_unsaved_work(), format != Format::Package);
        }
    }
    assert_eq!(dir.names().len(), 6, "{:?}", dir.names());
}

/// An embedded object's 名前を付けて保存 writes a copy: the object is still to go back into its
/// document.
#[test]
fn saving_an_embedded_object_as_a_file_makes_a_copy() {
    let dir = Dir::new("embedded");
    let mut app = untitled();
    app.docs[0] = Document::embedded(
        &app.config,
        None,
        crate::document::Embedded {
            id: 1,
            container: "Word".to_owned(),
            document: String::new(),
            model3d: None,
        },
    );
    draw(&mut app);
    answers::give(dir.file("copy.odchem"));
    app.run(&egui::Context::default(), Command::SaveAs);
    assert_eq!(dir.names(), ["copy.odchem"]);
    let doc = &app.docs[0];
    assert!(doc.is_dirty() && doc.embedded.is_some());
    assert_eq!((&doc.path, doc.format), (&None, Format::Cdx));
}

/// What each export offers, and that every one of its files is what its extension says. The
/// document's own file and its unsaved changes stay.
#[test]
fn each_export_is_written_in_its_formats() {
    let ctx = egui::Context::default();
    let dir = Dir::new("export");
    let mut app = with_everything();
    // (Pictures of the 3D views are drawn on the GPU: see below.)
    for (subject, formats) in [
        (Subject::Figure, &["png", "smi"][..]),
        (Subject::Model, &["mol", "sdf", "xyz", "pdb", "mol2", "png"]),
        (Subject::Assembly, &["pdb", "xyz", "mol2", "png", "odasm"]),
        (Subject::Conformers, &["sdf"]),
        (Subject::Scan, &["csv"]),
    ] {
        app.last_formats = Default::default();
        app.run(&ctx, Command::Export(subject));
        assert_eq!(offered(), [formats.to_vec()], "{subject:?}");
        for extension in formats {
            let path = dir.file(&format!("{subject:?}.{extension}"));
            answers::give(&path);
            app.run(&ctx, Command::Export(subject));
            answers::asked();
            if *extension == "png" && subject != Subject::Figure {
                let (view, to) = app.pending_image.take().expect("a picture to take");
                assert_eq!((Subject::shown_in(view), to), (subject, path));
                assert_eq!(app.view, view);
                continue;
            }
            assert!(
                app.status.contains(&path.display().to_string()),
                "{}",
                app.status
            );
            let bytes = std::fs::read(&path).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            let sign = match *extension {
                "smi" => "CO",
                "png" => "PNG",
                "mol" => "M  END",
                "sdf" => "$$$$",
                "xyz" => "\nC ",
                "pdb" => "HETATM",
                "mol2" => "@<TRIPOS>ATOM",
                "csv" => "\u{feff}",
                _ => "components",
            };
            assert!(text.contains(sign), "{subject:?} {extension}: {text}");
        }
        app.last_formats = Default::default();
    }
    let doc = &app.docs[0];
    assert!(doc.path.is_none() && doc.is_dirty());
    assert!(app.recent.is_empty());

    // Its CIF only with a crystal.
    let steps = &mut app.docs[0].assembly;
    steps.edit(|d| d.steps = vec![Step::new_lattice()]);
    assert!(has_crystal(&app.docs[0]));
    let formats = app.export_formats(Subject::Assembly);
    assert!(formats.contains(&FileFormat::Structure(StructureFormat::Cif)));
    let cif = dir.file("a.cif");
    answers::give(&cif);
    app.run(&ctx, Command::Export(Subject::Assembly));
    assert!(
        std::fs::read_to_string(cif)
            .unwrap()
            .contains("_cell_length_a")
    );
}

/// The names suggested say what is in the file, after the document's.
#[test]
fn the_suggested_names_are_the_document_s() {
    let ctx = egui::Context::default();
    let mut app = with_everything();
    app.docs[0].path = Some(PathBuf::from("/nowhere/butane.odchem"));
    let mut names = Vec::new();
    for subject in Subject::ALL {
        app.run(&ctx, Command::Export(subject));
        names.extend(answers::asked().into_iter().map(|d| d.name));
    }
    assert_eq!(
        names,
        [
            "butane.png",
            "butane.mol",
            "butane_assembly.pdb",
            "butane_conformers.sdf",
            "butane_scan.csv"
        ]
    );
    for (view, name) in [
        (ViewMode::ThreeD, "butane_3d.png"),
        (ViewMode::Assembly, "butane_assembly.png"),
    ] {
        app.view = view;
        app.run(&ctx, Command::SaveImage);
        let asked = answers::asked();
        assert_eq!(asked[0].name, name);
        assert_eq!(asked[0].formats.len(), 1);
    }
}

/// The settings file's text.
struct Settings(String);

impl Settings {
    fn read(&self) -> OpenDrawApp {
        eframe::get_value(self, eframe::APP_KEY).expect("the settings did not load")
    }
}

impl eframe::Storage for Settings {
    fn get_string(&self, _: &str) -> Option<String> {
        Some(self.0.clone())
    }
    fn set_string(&mut self, _: &str, value: String) {
        self.0 = value;
    }
    fn remove_string(&mut self, _: &str) {}
    fn flush(&mut self) {}
}

/// The format used is offered first the next time, also after a restart; the picture button
/// has its own, and a cancelled dialog changes nothing. Settings without it, or with things
/// and formats of a later version, load.
#[test]
fn the_last_format_is_remembered_in_the_settings() {
    let ctx = egui::Context::default();
    let dir = Dir::new("last");
    let mut app = with_everything();
    answers::give(dir.file("a.XYZ"));
    app.run(&ctx, Command::Export(Subject::Model));
    app.view = ViewMode::ThreeD;
    answers::give(dir.file("a.png"));
    app.run(&ctx, Command::SaveImage);
    app.run(&ctx, Command::Export(Subject::Model));
    let expected = ["xyz", "mol", "sdf", "pdb", "mol2", "png"];
    assert_eq!(offered().last().unwrap(), &expected);

    let mut settings = Settings(String::new());
    eframe::set_value(&mut settings, eframe::APP_KEY, &app);
    assert!(settings.0.contains("last_formats"));
    let again = settings.read();
    assert_eq!(again.last_formats, app.last_formats);
    let old = Settings("(check_updates: false)".to_owned()).read();
    assert_eq!(old.last_formats, Default::default());
    let later = Settings(
        r#"(check_updates: false, last_formats: {"spectrum": "jdx", "model": "gltf"})"#.to_owned(),
    )
    .read();
    assert!(!later.check_updates);
    let model = Subject::Model.formats();
    assert_eq!(later.last_formats.first(Subject::Model, model), model);
}

/// A name without an extension offered gets the first one's; where a file of that name is
/// there already, which the dialog has not asked about, it asks again.
#[test]
fn a_file_is_not_replaced_without_asking() {
    let ctx = egui::Context::default();
    let dir = Dir::new("replace");
    let mut app = with_everything();
    std::fs::write(dir.file("a.mol"), "mine").unwrap();
    answers::give(dir.file("a.doc"));
    app.run(&ctx, Command::Export(Subject::Model));
    let asked = answers::asked();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].name, "a.mol");
    assert_eq!(asked[1].dir.as_deref(), Some(dir.0.as_path()));
    assert_eq!(std::fs::read_to_string(dir.file("a.mol")).unwrap(), "mine");

    answers::give(dir.file("a.doc"));
    answers::give(dir.file("a.mol"));
    app.run(&ctx, Command::Export(Subject::Model));
    assert_ne!(std::fs::read_to_string(dir.file("a.mol")).unwrap(), "mine");
    answers::give(dir.file("b"));
    app.run(&ctx, Command::Export(Subject::Model));
    assert_eq!(dir.names(), ["a.mol", "b.mol"]);
}

/// Opening an `.odasm` makes a document of it (by the dialog, a drop or the recent files, which
/// all open a path): unchanged, and never saved over the file it came from.
#[test]
fn an_assembly_file_opens_as_a_new_document() {
    let ctx = egui::Context::default();
    let dir = Dir::new("open");
    let path = dir.file("rosette.odasm");
    assembly::file::save(&path, &design()).unwrap();
    let text = std::fs::read(&path).unwrap();

    let mut app = untitled();
    draw(&mut app);
    answers::give(&path);
    app.run(&ctx, Command::Open);
    assert!(offered()[0].contains(&"odasm"));
    assert_eq!((app.docs.len(), app.active), (2, 1));
    assert!(app.docs[0].assembly.is_empty(), "the other document");
    let doc = &app.docs[1];
    assert_eq!(doc.assembly.design, design());
    assert_eq!(doc.title(), "rosette.odasm");
    assert!(!doc.has_unsaved_work());
    assert_eq!(app.view, ViewMode::Assembly);
    assert_eq!(app.recent, std::slice::from_ref(&path));
    app.run(&ctx, Command::OpenPath(path.clone()));
    assert_eq!(app.docs.len(), 2, "shown, not opened twice");

    // Saving asks for a document's file.
    app.run(&ctx, Command::Save);
    let asked = answers::asked();
    assert_eq!(asked[0].name, "rosette.odchem");
    answers::give(dir.file("rosette.odchem"));
    app.run(&ctx, Command::Save);
    assert_eq!(std::fs::read(&path).unwrap(), text);
    let mut app = OpenDrawApp::default();
    app.open_path(&dir.file("rosette.odchem"));
    assert_eq!(app.docs[0].assembly.design, design());

    // One that cannot be read opens nothing.
    std::fs::write(&path, "no assembly").unwrap();
    app.open_path(&path);
    assert_eq!(app.docs.len(), 1);
    assert!(app.status.contains("Could not open"), "{}", app.status);
}

/// An untitled document that holds only an assembly is not one to replace when a file opens.
#[test]
fn opening_a_file_keeps_an_untitled_document_with_an_assembly() {
    let dir = Dir::new("keep");
    let path = dir.file("a.odasm");
    assembly::file::save(&path, &design()).unwrap();
    let mut app = untitled();
    app.docs[0].assembly.edit(|d| d.components.push(water()));
    app.open_path(&path);
    assert_eq!(app.docs.len(), 2);
    assert_eq!(app.docs[0].assembly.design.components.len(), 1);
}

/// A copy of such a document brought back after a crash is not saved over the `.odasm` file.
#[test]
fn a_recovered_assembly_document_asks_for_a_file() {
    let (config, path) = (Default::default(), Path::new("/nowhere/a.odasm"));
    let doc = Document::from_assembly(&config, path, design());
    let bytes = io::package::encode(&doc.to_package().0).unwrap();
    let package = io::package::decode(&bytes).unwrap();
    let mut back = Document::recovered(
        &config,
        package,
        doc.path.clone(),
        doc.format,
        doc.imported,
        1,
    );
    assert!(back.imported);
    assert_eq!(back.save().unwrap(), None);
}

/// Import reads into the document there is, as one undo step.
#[test]
fn imports_go_into_the_document() {
    let ctx = egui::Context::default();
    let dir = Dir::new("import");
    let path = dir.file("rosette.odasm");
    assembly::file::save(&path, &design()).unwrap();
    std::fs::write(dir.file("w.xyz"), "1\nneon\nNe 0 0 0\n").unwrap();
    let mut app = untitled();
    draw(&mut app);

    answers::give(dir.file("w.xyz"));
    app.run(&ctx, Command::AssemblyAddFile);
    assert_eq!(offered(), [StructureFormat::READ_EXTENSIONS.to_vec()]);
    assert_eq!(app.docs[0].assembly.design.components.len(), 1);
    assert_eq!(app.view, ViewMode::Assembly);

    app.view = ViewMode::TwoD;
    answers::give(&path);
    app.run(&ctx, Command::AssemblyOpen);
    assert_eq!(offered(), [["odasm"]]);
    assert_eq!(app.docs.len(), 1);
    assert_eq!(app.docs[0].assembly.design, design());
    assert_eq!(app.docs[0].path, None);
    assert_eq!(app.view, ViewMode::Assembly);
    app.run(&ctx, Command::Undo);
    assert_eq!(app.docs[0].assembly.design.components.len(), 1);
    app.run(&ctx, Command::Undo);
    assert!(app.docs[0].assembly.is_empty());
}

/// Files another program hands over as the app runs open beside what is there: nothing unsaved
/// is touched, and one that is open already is shown.
#[test]
fn files_handed_over_open_beside_unsaved_work() {
    let ctx = egui::Context::default();
    let dir = Dir::new("handed");
    let (a, b) = (dir.file("a.odchem"), dir.file("b.odchem"));
    for path in [&a, &b] {
        let mut app = untitled();
        draw(&mut app);
        answers::give(path);
        app.run(&ctx, Command::Save);
    }
    let mut app = untitled();
    draw(&mut app);
    let mine = app.docs[0].editor.molecule.clone();
    app.open_handed_over(vec![a.clone(), b, a.clone()], &ctx);
    assert_eq!((app.docs.len(), app.active), (3, 1));
    assert_eq!(app.docs[1].path.as_deref(), Some(a.as_path()));
    assert_eq!(app.docs[0].editor.molecule, mine);
    assert!(app.docs[0].has_unsaved_work());

    // An untouched untitled document makes room, as for any file.
    let mut app = untitled();
    app.open_handed_over(vec![a], &ctx);
    assert_eq!(app.docs.len(), 1);
}
