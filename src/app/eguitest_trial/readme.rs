//! The pictures of the README, in English and Japanese, from `docs/samples`. Not tests: they need
//! the feature `ui-pictures`, and a GPU. They go to `target/readme`; those used are in `docs/images`.
//!
//! ```text
//! cargo test --lib --features ui-pictures readme_pictures
//! ```
use super::*;
use crate::assembly::file;
use crate::document::Document;
use crate::scan::Axis;
use crate::scan::param::{Param, StepField};
use crate::scan::source::Source;
use crate::three_d::{self, ForceField, Solvation};
use crate::ui::assembly::PanelTab;
use crate::ui::view3d::Tab3d;
use crate::ui::viewport3d::{LookKind, ViewLook};
use crate::view_state::ViewMode;

/// Benzene-1,3,5-tricarboxamide with methyl groups, the monomer of `bta-helix.odasm`.
const BTA: &str = "CNC(=O)c1cc(C(=O)NC)cc(C(=O)NC)c1";

const SIZE: [f32; 2] = [1280.0, 900.0];

fn sample(name: &str) -> crate::assembly::model::Design {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/samples");
    file::open(&path.join(name)).expect(name)
}

/// A renderer on the graphics card: eguitest's own takes the processor, too slow for these models.
fn graphics_card() -> eguitest::egui_kittest::wgpu::WgpuTestRenderer {
    let mut setup = eguitest::egui_kittest::wgpu::default_wgpu_setup();
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(new) = &mut setup {
        new.native_adapter_selector = None;
        new.power_preference = eframe::wgpu::PowerPreference::HighPerformance;
    }
    eguitest::egui_kittest::wgpu::WgpuTestRenderer::from_setup(setup)
}

/// The window with one document, as `set_up` leaves it, after `script`.
fn picture(
    name: &str,
    lang: Lang,
    look: LookKind,
    set_up: impl FnOnce(&mut OpenDrawApp, &mut Document) + 'static,
    script: Script,
) {
    let mut app = harness()
        .with_size(SIZE)
        .with_pixels_per_point(1.5)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .renderer(graphics_card())
        .build_eframe(|cc| {
            theme::apply(&cc.egui_ctx);
            let mut app = OpenDrawApp::default();
            app.prepare_context(&cc.egui_ctx);
            app.apply_language(lang);
            app.new_document();
            app.view3d.look = ViewLook {
                kind: look,
                ..ViewLook::STANDARD
            };
            let mut doc = app.docs.pop().unwrap();
            set_up(&mut app, &mut doc);
            app.view = doc.view;
            app.docs.push(doc);
            app
        });
    app.run_steps(30);
    script
        .move_to(pos2(SIZE[0] / 2.0, SIZE[1] - 5.0))
        .wait(60)
        .run(&mut app);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/readme");
    std::fs::create_dir_all(&dir).unwrap();
    let suffix = if lang == Lang::Ja { "-ja" } else { "" };
    let image = app.render().expect("drawn");
    image.save(dir.join(format!("{name}{suffix}.png"))).unwrap();
}

/// Turn the viewer: the camera orbits with a drag.
fn turn(by: egui::Vec2) -> Script {
    let from = pos2(480.0, 420.0);
    Script::new().drag_to(from, from + by, 12).wait(10)
}

fn drawn() -> chembuider_rs::Molecule {
    chembuider_rs::molecule::smiles::read::parse_laid_out(BTA)
        .unwrap()
        .mol
}

fn helix(lang: Lang, look: LookKind, name: &str) {
    let set_up = |app: &mut OpenDrawApp, doc: &mut Document| {
        doc.assembly = crate::assembly::AssemblyState::with_design(sample("bta-helix.odasm"));
        doc.view = ViewMode::Assembly;
        app.assembly_view.expanded = Some(0);
    };
    picture(name, lang, look, set_up, turn(vec2(0.0, -250.0)));
}

#[test]
fn readme_pictures_helix() {
    for lang in [Lang::En, Lang::Ja] {
        helix(lang, LookKind::Standard, "assembly");
    }
}

#[test]
fn readme_pictures_nanotube() {
    for (look, name) in [
        (LookKind::Standard, "nanotube"),
        (LookKind::Paper, "nanotube-paper"),
        (LookKind::Schematic, "nanotube-schematic"),
    ] {
        let set_up = |app: &mut OpenDrawApp, doc: &mut Document| {
            doc.assembly =
                crate::assembly::AssemblyState::with_design(sample("isophthalic-nanotube.odasm"));
            doc.view = ViewMode::Assembly;
            app.assembly_view.expanded = Some(0);
        };
        picture(name, Lang::En, look, set_up, turn(vec2(40.0, -60.0)));
    }
}

/// How the energy of two stacked molecules goes with their distance and the turn between them.
#[test]
fn readme_pictures_scan() {
    for lang in [Lang::En, Lang::Ja] {
        let set_up = |app: &mut OpenDrawApp, doc: &mut Document| {
            let mut design = sample("bta-helix.odasm");
            if let crate::assembly::model::Step::Stack(stack) = &mut design.steps[0] {
                // The turn and the distance of the minimum the scan finds.
                (stack.n, stack.twist_deg, stack.rise) = (2, 57.0, 3.7);
            }
            let axis = |field, start, end, points| Axis {
                param: Param::Step { step: 0, field },
                start,
                end,
                points,
            };
            let axes = [
                axis(StepField::StackTwist, 0.0, 120.0, 41),
                axis(StepField::StackRise, 3.2, 4.6, 29),
            ];
            let source = Source::assembly(&design, axes.iter().map(|a| a.param.clone()).collect());
            let mut run =
                crate::scan::Run::start(source, &axes, ForceField::Mmff94, Solvation::default())
                    .unwrap();
            run.wait();
            if let Some((at, energy)) = run.scan.minimum() {
                println!("scan minimum {energy} at {:?}", run.scan.values_at(at));
            }
            doc.scan = Some(run);
            doc.assembly = crate::assembly::AssemblyState::with_design(design);
            doc.view = ViewMode::Assembly;
            app.assembly_view.tab = PanelTab::Scan;
        };
        picture(
            "scan",
            lang,
            LookKind::Standard,
            set_up,
            turn(vec2(0.0, -250.0)),
        );
    }
}

/// How two molecules lie together, found by the dimer search.
#[test]
fn readme_pictures_dimer() {
    for lang in [Lang::En, Lang::Ja] {
        let set_up = |app: &mut OpenDrawApp, doc: &mut Document| {
            let drawing = drawn();
            let model = three_d::generate(
                &drawing,
                &doc.editor.config,
                ForceField::Mmff94,
                Solvation::default(),
            )
            .unwrap();
            let mut run = crate::dimer::Run::start(&model, Default::default(), &[], &[]).unwrap();
            run.wait();
            for found in run.dimers.iter().take(3) {
                println!("dimer {} {}", found.energy, found.interaction);
            }
            doc.editor.molecule = drawing.clone();
            doc.three_d = three_d::Job::with_model(run.model_of(&run.dimers[0]), &drawing);
            doc.dimers = Some(run);
            doc.view = ViewMode::ThreeD;
            app.view3d.tab = Tab3d::Conformers;
        };
        picture(
            "dimer",
            lang,
            LookKind::Standard,
            set_up,
            turn(vec2(0.0, -40.0)),
        );
    }
}

#[test]
fn readme_pictures_drawing() {
    for lang in [Lang::En, Lang::Ja] {
        let (clean_up, design) = {
            let _lang = crate::i18n::ScopedLanguage::new(lang);
            (t!("toolbar.cleanup"), t!("format.design"))
        };
        let set_up = |_: &mut OpenDrawApp, doc: &mut Document| doc.editor.molecule = drawn();
        let script = Script::new()
            .click(At::role(Role::Button, clean_up))
            .wait(30)
            .click(At::role(Role::Tab, design))
            .wait(5)
            .then(chord(scripts::CTRL, Key::Num0));
        picture("drawing", lang, LookKind::Standard, set_up, script);
    }
}
