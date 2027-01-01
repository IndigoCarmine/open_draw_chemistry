//! The app as a whole, by what is done with it: what the tests share is here.

use std::path::{Path, PathBuf};

use chembuider_rs::Config;

use super::OpenDrawApp;
use super::frame::{after_bars, editor_canvas};
use crate::assembly::Component;
use crate::document::Document;
use crate::fragments::{self, FragmentStore};
use crate::i18n::Lang;
use crate::io::{self, Format};
use crate::softcore;
use crate::theme;
use crate::three_d;
use crate::ui::{self, Command, ViewMode};
use crate::update;
use crate::update::flow::UpdateFlow;

mod documents;
mod keys;
mod menus;
mod settings;
mod toolbar;
mod typing;
mod views_3d;

pub(super) fn app_with_one_clean_document() -> OpenDrawApp {
    let mut app = OpenDrawApp::default();
    let config = Config::default();
    app.docs = vec![Document::new(&config, 1)];
    app
}

pub(super) fn app_with_one_untitled() -> OpenDrawApp {
    let mut app = OpenDrawApp::default();
    app.new_document();
    app
}

/// Two molecules drawn: ethanol (C–C–O) and, apart from it, methylamine (C–N). Returns
/// the ids [c1, c2, o, c3, n].
pub(super) fn draw_two_molecules(app: &mut OpenDrawApp) -> [u32; 5] {
    use chembuider_rs::BondOrder;
    let mol = &mut app.docs[app.active].editor.molecule;
    let c1 = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
    let c2 = mol.add_atom("C".to_owned(), [1.3, 0.0], 0);
    let o = mol.add_atom("O".to_owned(), [2.0, 1.0], 0);
    mol.add_bond(c1, c2, BondOrder::Single);
    mol.add_bond(c2, o, BondOrder::Single);
    let c3 = mol.add_atom("C".to_owned(), [10.0, 0.0], 0);
    let n = mol.add_atom("N".to_owned(), [11.3, 0.0], 0);
    mol.add_bond(c3, n, BondOrder::Single);
    [c1, c2, o, c3, n]
}

/// A hand-built water model, so the assembly tests need no 3D generation.
pub(super) fn water_model() -> three_d::Model3d {
    use three_d::{Atom3d, Bond3d};
    let atom = |element: &str, pos| Atom3d {
        element: element.to_owned(),
        pos,
        ..Default::default()
    };
    three_d::Model3d {
        atoms: vec![
            atom("O", [0.0, 0.0, 0.0]),
            atom("H", [0.96, 0.0, 0.0]),
            atom("H", [-0.24, 0.93, 0.0]),
        ],
        bonds: vec![
            Bond3d {
                begin: 0,
                end: 1,
                order: 1,
                ..Default::default()
            },
            Bond3d {
                begin: 0,
                end: 2,
                order: 1,
                ..Default::default()
            },
        ],
        force_field: three_d::ForceField::Uff,
        solvation: crate::three_d::Solvation::default(),
        energy: 0.0,
        energy_unit: String::new(),
        formula: "H2O".to_owned(),
        name: "water".to_owned(),
    }
}

/// The toolbar's state between walks: the text controls' and the 書式 colours.
#[derive(Default)]
pub(super) struct Bars {
    pub(super) text: ui::text_format::TextFormatBar,
    pub(super) appearance: ui::appearance::Appearance,
}

/// `act` on a headless toolbar showing `app` as it is, then run the commands it gave.
pub(super) fn on_toolbar(
    h: &mut ui::appearance::tests::Harness,
    app: &mut OpenDrawApp,
    bars: &mut Bars,
    act: impl FnOnce(&mut ui::appearance::tests::Harness, &mut dyn FnMut(&mut egui::Ui)),
) {
    let mut out = Vec::new();
    {
        let state = app.menu_state();
        let mut show = |ui: &mut egui::Ui| {
            ui::menu::toolbar(ui, &state, &mut bars.text, &mut bars.appearance, &mut out);
        };
        // Twice, so the format section has measured its groups.
        h.frame(Vec::new(), &mut show);
        h.frame(Vec::new(), &mut show);
        act(h, &mut show);
        // Whatever stayed open closes, so the next walk starts from the toolbar.
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        h.frame(vec![escape], &mut show);
        h.frame(Vec::new(), &mut show);
    }
    let ctx = egui::Context::default();
    for command in out {
        app.run(&ctx, command);
    }
}

pub(super) fn text_summary(app: &OpenDrawApp) -> ui::text_format::TextSummary {
    ui::text_format::TextSummary::of(&app.docs[0].editor)
}

/// A character of a label as the canvas draws it: whether it is bold and italic, its font
/// without those, its size and where it stands (in hundredths of a pixel).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct DrawnChar {
    pub(super) text: String,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) font: String,
    pub(super) size: f32,
    pub(super) at: [i32; 2],
}

pub(super) fn canvas(
    mol: &chembuider_rs::Molecule,
    look: bool,
) -> chembuider_rs::widget::scene::MoleculeScene {
    use chembuider_rs::widget::{SCALE_FACTOR, fonts, scene};
    let mut fonts = fonts::standalone_fonts();
    let mut view = fonts.with_pixels_per_point(1.0);
    let xf = scene::RenderTransform {
        coord_scale: SCALE_FACTOR,
        offset: egui::Vec2::ZERO,
        visual_scale: 1.0,
    };
    let style = chembuider_rs::config::StyleConfig {
        chemdraw_look: look,
        ..Default::default()
    };
    scene::MoleculeScene::build(mol, &style, xf, |job| view.layout_job(job))
}

/// `check` the menu bar, drawn as `app` is, with the menu titled `title` open.
pub(super) fn with_menu_open(
    app: &OpenDrawApp,
    title: &str,
    check: impl FnOnce(&ui::appearance::tests::Harness),
) {
    let mut h = ui::appearance::tests::Harness::new();
    let mut appearance = ui::appearance::Appearance::default();
    let state = app.menu_state();
    let mut out = Vec::new();
    let mut show = |ui: &mut egui::Ui| ui::menu::menu_bar(ui, &state, &mut appearance, &mut out);
    h.frame(Vec::new(), &mut show);
    h.click(title, &mut show);
    check(&h);
}

/// Whether the menu item labelled `label` (followed by its shortcut, if it has one) is
/// enabled.
pub(super) fn item_enabled(h: &ui::appearance::tests::Harness, label: &str) -> bool {
    let labels = h.labels();
    let full = labels
        .iter()
        .find(|l| *l == label || l.strip_prefix(label).is_some_and(|s| s.starts_with(' ')))
        .unwrap_or_else(|| panic!("no item {label:?} in {labels:?}"));
    h.enabled(full)
}

/// `act` on the top of the window and the drawing as `ui` draws them: the toolbar, then
/// [`after_bars`], then the canvas, each frame's commands run after it.
pub(super) fn on_window(
    h: &mut ui::appearance::tests::Harness,
    app: &mut OpenDrawApp,
    bars: &mut Bars,
    act: impl FnOnce(&mut ui::appearance::tests::Harness, &mut dyn FnMut(&mut egui::Ui)),
) {
    let mut context_atom = None;
    let mut show = |ui: &mut egui::Ui| {
        let ctx = ui.ctx().clone();
        let mut out = Vec::new();
        let popup_was_open = egui::Popup::is_any_open(&ctx);
        let state = app.menu_state();
        let format = ui::menu::toolbar(ui, &state, &mut bars.text, &mut bars.appearance, &mut out);
        after_bars(
            &ctx,
            app.docs.get_mut(0).map(|d| &mut d.editor),
            format,
            popup_was_open,
        );
        editor_canvas(
            ui,
            &mut app.docs[0],
            &mut context_atom,
            &mut bars.appearance,
            &mut out,
        );
        for command in out {
            app.run(&ctx, command);
        }
    };
    // Twice, so the format section has measured its groups.
    h.frame(Vec::new(), &mut show);
    h.frame(Vec::new(), &mut show);
    act(h, &mut show);
}

/// Press and release `key`.
pub(super) fn press(
    h: &mut ui::appearance::tests::Harness,
    key: egui::Key,
    show: &mut dyn FnMut(&mut egui::Ui),
) {
    let event = |pressed| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    h.frame(vec![event(true)], &mut *show);
    h.frame(vec![event(false)], &mut *show);
    h.frame(Vec::new(), show);
}

/// An app with phenol's caption open in its text box, `typed` typed over "phenol".
pub(super) fn typing(typed: &str) -> (OpenDrawApp, u32) {
    let mut app = app_with_one_untitled();
    let (.., text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
    type_into(&mut app, text, typed);
    (app, text)
}

pub(super) fn type_into(app: &mut OpenDrawApp, text: u32, typed: &str) {
    let editor = &mut app.docs[0].editor;
    assert!(editor.edit_text(text));
    editor.text_edit.as_mut().unwrap().text = typed.to_owned();
}

/// What the open text box holds.
pub(super) fn open_box(app: &OpenDrawApp) -> Option<&str> {
    app.docs[0]
        .editor
        .text_edit
        .as_ref()
        .map(|e| e.text.as_str())
}

pub(super) fn page_text(app: &OpenDrawApp, id: u32) -> String {
    let mol = &app.docs[0].editor.molecule;
    mol.object_by_id(id)
        .unwrap()
        .as_text()
        .unwrap()
        .text
        .clone()
}

/// The whole window, a frame at a time, as eframe runs it (without a GPU: the 3D and
/// assembly viewers show why they cannot draw).
pub(super) struct Window {
    pub(super) h: ui::appearance::tests::Harness,
    pub(super) app: OpenDrawApp,
    pub(super) frame: eframe::Frame,
}

impl Window {
    pub(super) fn new(app: OpenDrawApp) -> Self {
        Self::on(egui::os::OperatingSystem::Nix, app)
    }

    /// The window as `os` has it.
    pub(super) fn on(os: egui::os::OperatingSystem, app: OpenDrawApp) -> Self {
        let mut window = Self {
            h: ui::appearance::tests::Harness::new(),
            app,
            frame: eframe::Frame::_new_kittest(),
        };
        window.h.ctx.set_os(os);
        window.app.prepare_context(&window.h.ctx);
        window.frame(Vec::new());
        window.frame(Vec::new());
        window
    }

    pub(super) fn frame(&mut self, events: Vec<egui::Event>) {
        let (app, frame) = (&mut self.app, &mut self.frame);
        self.h.frame(events, |ui| eframe::App::ui(app, ui, frame));
    }

    /// Press and release `key` with `modifiers`.
    pub(super) fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        self.frame(vec![egui::Event::ModifiersChanged(modifiers), event(true)]);
        self.frame(vec![
            event(false),
            egui::Event::ModifiersChanged(Default::default()),
        ]);
        self.frame(Vec::new());
    }

    /// Drag with the left button from `from` to `to`, `modifiers` held.
    pub(super) fn drag(&mut self, from: egui::Pos2, to: egui::Pos2, modifiers: egui::Modifiers) {
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        };
        let held = egui::Event::ModifiersChanged(modifiers);
        self.frame(vec![held.clone(), egui::Event::PointerMoved(from)]);
        self.frame(vec![held.clone(), button(from, true)]);
        for step in 1..=8 {
            let at = from + (to - from) * (step as f32 / 8.0);
            self.frame(vec![held.clone(), egui::Event::PointerMoved(at)]);
        }
        self.frame(vec![held, button(to, false)]);
        self.frame(vec![egui::Event::ModifiersChanged(Default::default())]);
        self.frame(Vec::new());
    }

    /// Click the widget labelled `label`.
    pub(super) fn click(&mut self, label: &str) {
        let (app, frame) = (&mut self.app, &mut self.frame);
        self.h.click(label, |ui| eframe::App::ui(app, ui, frame));
    }

    /// Click the right button at `at`.
    pub(super) fn right_click(&mut self, at: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(vec![egui::Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(Vec::new());
    }
}
