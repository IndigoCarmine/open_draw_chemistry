//! Tasks played as a person would, with a picture of the window after each step: to look at, for
//! a review of the UI or after a change to it. Nothing is compared, and they are not among the
//! tests: they need the feature `ui-pictures`, and a GPU.
//!
//! ```text
//! cargo test --lib --features ui-pictures ux_windows
//! ```
//!
//! The pictures and what the steps cost go to `target/ux-review`. A red cross is the pointer.
//! `ux_langs`, `ux_windows`, `ux_menus_en` and `ux_file_menu` show the window as it is; the others are the tasks
//! of one review, some of which aim at bare points of the page.
use super::*;
use eguitest::egui_kittest::kittest::NodeT as _;

struct U {
    app: Option<App>,
    suite: Suite<OpenDrawApp>,
    name: String,
    n: usize,
}

fn dir() -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ux-review");
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn start_with(size: [f32; 2], lang: Lang, theme: egui::Theme) -> App {
    let mut app = harness()
        .with_size(size)
        .with_theme(theme)
        .build_eframe(|cc| {
            theme::apply(&cc.egui_ctx);
            let mut app = OpenDrawApp::default();
            app.prepare_context(&cc.egui_ctx);
            app.apply_language(lang);
            app.new_document();
            app
        });
    app.run_steps(3);
    app
}

impl U {
    fn new(name: &str) -> Self {
        Self::with(
            name,
            start_with([1280.0, 900.0], Lang::En, egui::Theme::Light),
        )
    }
    fn with(name: &str, app: App) -> Self {
        let suite = Suite::new(dir().to_str().unwrap(), &format!("ux_{name}.txt"))
            .observe(see)
            .widgets(false)
            .settle(0);
        let mut u = Self {
            app: Some(app),
            suite,
            name: name.into(),
            n: 0,
        };
        u.snap("start");
        u
    }
    fn a(&mut self) -> &mut App {
        self.app.as_mut().unwrap()
    }
    fn go(&mut self, what: &str, script: Script) {
        let app = self.app.take().unwrap();
        self.app = Some(self.suite.play(what, app, script.wait(20)));
        self.snap(what);
        let st = self.a().state().status.clone();
        println!("[{} {}] status: {:?}", self.name, what, st);
    }
    /// The picture, with a cross where the pointer is.
    fn snap(&mut self, what: &str) {
        let what: String = what
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let path = dir().join(format!("{}_{:02}_{what}.png", self.name, self.n));
        self.n += 1;
        let app = self.a();
        let mut image = app.render().expect("drawn");
        let scale = app.ctx.pixels_per_point();
        if let Some(p) = app.ctx.input(|i| i.pointer.latest_pos()) {
            for d in -6i32..=6 {
                for (x, y) in [(d, 0), (0, d)] {
                    let (x, y) = ((p.x * scale) as i32 + x, (p.y * scale) as i32 + y);
                    if x >= 0 && y >= 0 && x < image.width() as i32 && y < image.height() as i32 {
                        let px = image.get_pixel_mut(x as u32, y as u32);
                        px.0 = [255, 0, 0, 255];
                    }
                }
            }
        }
        image.save(path).unwrap();
    }
    fn ed(&mut self) -> &chembuider_rs::ChemStructEditor {
        &self.a().state().docs.iter().next_back().unwrap().editor
    }
    fn at(&mut self, x: f32, y: f32) -> At {
        let app = self.app.as_mut().unwrap();
        At::from(page(app)(x, y)).within([30.0, 30.0])
    }
    fn atom(&mut self, n: usize) -> At {
        let [x, y] = self.ed().molecule.atoms[n].pos;
        self.at(x, y)
    }
    /// Where the next bond from atom `n` has the most room to go.
    fn beside(&mut self, n: usize) -> At {
        let atom = &self.ed().molecule.atoms[n];
        let (id, [x, y]) = (atom.id, atom.pos);
        let (sin, cos) = self.ed().best_new_bond_angle(id).sin_cos();
        self.at(x + BOND * cos, y + BOND * sin)
    }
    fn bond(&mut self, n: usize) -> At {
        let m = &self.ed().molecule;
        let b = &m.bonds[n];
        let [p, q] = [b.begin, b.end].map(|id| m.atom_by_id(id).unwrap().pos);
        self.at((p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0)
    }
    /// The widget whose name begins so, the first or the `nth`, by height.
    fn w(&mut self, begin: &str, nth: usize) -> At {
        let mut found: Vec<egui::Rect> = self
            .a()
            .query_all_by(|n| {
                n.label().is_some_and(|l| l.starts_with(begin)) && n.role() != Role::Label
            })
            .map(|n| n.rect())
            .collect();
        found.sort_by(|a, b| a.top().total_cmp(&b.top()));
        if found.len() <= nth {
            panic!("no {begin:?} {nth}: {}", self.list());
        }
        At::from(found[nth].center()).within(found[nth].size())
    }
    fn list(&mut self) -> String {
        let mut out = String::new();
        for n in self.a().query_all_by(|n| n.label().is_some()) {
            let r = n.rect();
            let k = n.accesskit_node();
            out += &format!(
                "{:?} {:?} [{:.0} {:.0} {:.0}x{:.0}]{}\n",
                k.role(),
                k.label().unwrap(),
                r.left(),
                r.top(),
                r.width(),
                r.height(),
                if k.is_disabled() { " disabled" } else { "" }
            );
        }
        out
    }
    fn dump(&mut self, what: &str) {
        let s = self.list();
        std::fs::write(dir().join(format!("{}_{what}.txt", self.name)), s).unwrap();
    }
    fn end(self) {
        table(&self.name, &self.suite);
        self.suite.try_check(true).unwrap();
    }
}

fn click(at: impl Into<At>) -> Script {
    Script::new().click(at)
}
fn hover(at: impl Into<At>) -> Script {
    Script::new().move_to(at).wait(60)
}

// 1. First minutes, first-time user: only what is seen, the mouse.
#[test]
fn ux_first() {
    let mut u = U::new("first");
    u.dump("start");
    for t in [
        "Single bond",
        "Select",
        "Curly arrow",
        "Benzene ring",
        "3D rotate",
    ] {
        let s = hover(t);
        u.go(&format!("hover {t}"), s);
    }
    // A plain click on the page, then a click on that.
    let p = At::from(pos2(550.0, 450.0)).within([200.0, 200.0]);
    u.go("click page", click(p));
    let a = u.atom(0);
    u.go("click atom", click(a));
    u.go("undo", chord(scripts::CTRL, Key::Z));
    u.go("undo2", chord(scripts::CTRL, Key::Z));
    // aspirin: a ring, then substituents
    let p = u.at(0.0, 0.0);
    u.go("ring", click("Benzene ring").click(p));
    let a = u.atom(1);
    u.go("single bond on ring atom", click("Single bond").click(a));
    let n = u.ed().molecule.atoms.len() - 1;
    let (a, away) = (u.atom(n), u.beside(n));
    u.go("O picked", click(At::role(Role::Button, "O")));
    u.go(
        "O double on it",
        click("Double bond").drag_to(a.clone(), away, 6),
    );
    let away = u.beside(n);
    u.go("O single on it", click("Single bond").drag_to(a, away, 6));
    let (a, away) = (u.atom(2), u.beside(2));
    u.go("O on neighbour", Script::new().drag_to(a, away, 6));
    let n = u.ed().molecule.atoms.len() - 1;
    let (o, away) = (u.atom(n), u.beside(n));
    u.go("acetyl carbon wrong element", click(o.clone()));
    let un = u.w("Undo", 0);
    u.go("undo wrong", click(un));
    u.go(
        "C on O",
        click(At::role(Role::Button, "C")).drag_to(o, away, 6),
    );
    let n = u.ed().molecule.atoms.len() - 1;
    let c = u.atom(n);
    u.go("methyl", click(c.clone()));
    let away = u.beside(n);
    u.go(
        "carbonyl",
        click(At::role(Role::Button, "O"))
            .click("Double bond")
            .drag_to(c, away, 6),
    );
    u.dump("end");
    u.end();
}

// Practised: ibuprofen by keys and mistakes with keys where one cannot see where they go.
#[test]
fn ux_keys() {
    let mut u = U::new("keys");
    u.go("ca", keys("ca"));
    u.go("away", Script::new().move_to("Fit to window"));
    u.go("space", keys("_"));
    u.go("arrow right x3", keys("→→→"));
    u.go("c there", keys("c"));
    let b = u.bond(1);
    u.go("hover bond", hover(b));
    let a = u.atom(1);
    u.go("hover atom", hover(a));
    u.go("n on it", keys("n"));
    u.go("backtick", Script::new().key(Key::Backtick).wait(3));
    u.go("typed", Script::new().type_text("OMe"));
    u.go("click outside", click(pos2(300.0, 700.0)));
    u.end();
}

// Menus in all languages wanted, in all states.
fn menus(name: &str, app: App, tops: &[&str]) {
    let mut u = U::with(name, app);
    for t in tops {
        let at = u.w(t, 0);
        u.go(&format!("menu {}", t), click(at.clone()));
        u.go(&format!("closed {}", u.n), Script::new().key(Key::Escape));
    }
    u.dump("end");
    u.end();
}
#[test]
fn ux_menus_en() {
    menus(
        "menus_en",
        drawn(),
        &[
            "File",
            "Edit",
            "View",
            "Structure",
            "Format",
            "Reaction",
            "3D",
            "Tools",
            "Help",
        ],
    );
}
/// The ファイル menu and its submenus in every language: with nothing but a drawing, where a row
/// that cannot be used says why, and with everything there is to export.
#[test]
fn ux_file_menu() {
    let button = |name: &'static str| At::role(Role::Button, name);
    for lang in Lang::ALL {
        for all in [false, true] {
            let mut app = start_with([1000.0, 650.0], lang, egui::Theme::Light);
            if all {
                keys("ca").run(&mut app);
                let done = crate::document::tests::with_results();
                let doc = &mut app.state_mut().docs[0];
                doc.three_d = done.three_d;
                doc.conformers = done.conformers;
                doc.scan = done.scan;
                app.run_steps(3);
            }
            let name = format!("file_{}_{}", lang.code(), if all { "all" } else { "none" });
            let mut u = U::with(&name, app);
            u.go("file", click(button(t!("menu.file.title"))));
            u.go("import", click(button(t!("menu.file.import"))));
            u.go("export", click(button(t!("menu.file.export"))));
            // A disabled row is found by what it says, as any other.
            u.go("why", hover(button(t!("menu.file.export_model"))).wait(60));
            u.end();
        }
    }
}
#[test]
fn ux_windows() {
    for (n, size, lang, th) in [
        ("w1000_en", [1000.0, 650.0], Lang::En, egui::Theme::Light),
        ("w1000_ja", [1000.0, 650.0], Lang::Ja, egui::Theme::Light),
        ("w1000_de", [1000.0, 650.0], Lang::De, egui::Theme::Light),
        ("w800_en", [800.0, 560.0], Lang::En, egui::Theme::Light),
        ("w1280_ja", [1280.0, 900.0], Lang::Ja, egui::Theme::Light),
        ("w1280_dark", [1280.0, 900.0], Lang::En, egui::Theme::Dark),
    ] {
        let mut u = U::with(n, start_with(size, lang, th));
        u.go("keys", keys("ca1c2"));
        u.go("select all", chord(scripts::CTRL, Key::A).wait(60));
        u.dump("sel");
        let [_, v] = {
            let mut f: Vec<_> = u
                .a()
                .query_all_by_role_and_label(Role::Button, "3D")
                .map(|b| b.rect().center())
                .collect();
            f.sort_by(|a, b| a.y.total_cmp(&b.y));
            f.try_into().unwrap()
        };
        u.go("3D view", click(v));
        u.dump("3d");
        u.end();
    }
}

impl U {
    fn views3d(&mut self) -> [Pos2; 2] {
        three_d_buttons(self.app.as_ref().unwrap())
    }
    fn pt(&mut self, x: f32, y: f32) -> Pos2 {
        page(self.app.as_mut().unwrap())(x, y)
    }
    fn p_atom(&mut self, n: usize) -> Pos2 {
        let [x, y] = self.ed().molecule.atoms[n].pos;
        self.pt(x, y)
    }
}
fn press_at(p: Pos2) -> Script {
    Script::new()
        .move_to(p)
        .wait(2)
        .press(PointerButton::Primary)
        .wait(1)
}
use egui::PointerButton;
fn right(at: impl Into<At>) -> Script {
    Script::new()
        .move_to(at)
        .wait(2)
        .click_button(PointerButton::Secondary)
        .wait(5)
}

#[test]
fn ux_drag() {
    let mut u = U::new("drag");
    let (a, b) = (pos2(400.0, 450.0), pos2(520.0, 400.0));
    u.go(
        "bond tool, dragging on the empty page",
        press_at(a)
            .move_by(vec2(30.0, -10.0))
            .wait(2)
            .move_to(b)
            .wait(2),
    );
    u.go("released", Script::new().release(PointerButton::Primary));
    u.go("click", click(a));
    u.go("double bond on a lone atom", click("Double bond").click(a));
    let n = u.p_atom(1);
    u.go("O chosen", click(At::role(Role::Button, "O")));
    u.go("click the end to make it O", click(n));
    u.go("again quickly", Script::new().click(n).click(n));
    u.go("periodic table", click("Periodic table…"));
    u.dump("pt");
    u.go("outside", click(pos2(800.0, 700.0)));
    u.end();
}

#[test]
fn ux_edit() {
    let mut u = U::new("edit");
    // ibuprofen-like: toluene drawn with keys first, then edited with the mouse.
    u.go("drawn", keys("ca→→1zA"));
    u.go("off", Script::new().move_to("Fit to window"));
    let r = u.w("Fit to window", 0);
    u.go("fit", click(r).wait(60));
    let n1 = u.p_atom(1);
    let n2 = u.p_atom(3);
    u.go("select tool", click("Select"));
    u.go("atom 1", click(n1));
    let n2b = u.p_atom(3);
    println!("moved by the panel: {:?} to {:?}", n2, n2b);
    u.go("atom 3", click(n2b));
    u.go(
        "N of the palette with two selected",
        click(At::role(Role::Button, "N")),
    );
    let n1 = u.p_atom(1);
    u.go(
        "key N over one",
        Script::new()
            .move_to(n1)
            .wait(2)
            .then(chord(Modifiers::SHIFT, Key::N)),
    );
    u.go("undo", chord(scripts::CTRL, Key::Z));
    u.go("esc", Script::new().key(Key::Escape));
    let b = u.bond(7);
    u.go("wedge on a bond", click("Wedge bond").click(b.clone()));
    u.go("again", click(b.clone()));
    u.go("right-click bond", right(b.clone()));
    u.dump("bondmenu");
    u.go("esc menu", Script::new().key(Key::Escape));
    let e = u.pt(9.0, 9.0);
    u.go("right-click page", right(pos2(300.0, 700.0)));
    let _ = e;
    u.go("esc menu2", Script::new().key(Key::Escape));
    u.go("eraser", click("Eraser"));
    let a = u.p_atom(1);
    u.go("eraser over an atom", hover(a));
    let c = u.p_atom(4);
    u.go(
        "eraser dragged over the ring",
        press_at(a)
            .move_to(a + (c - a) * 0.3)
            .wait(1)
            .move_to(a + (c - a) * 0.7)
            .wait(1)
            .move_to(c)
            .wait(2),
    );
    u.go(
        "eraser released",
        Script::new().release(PointerButton::Primary),
    );
    u.go("erased a click", click(a));
    u.go("clean up by the button", click("Clean up").wait(80));
    u.end();
}

#[test]
fn ux_dead() {
    let mut u = U::new("dead");
    u.go("ring", keys("ca1"));
    for t in [
        "Bracket",
        "Insert reaction table",
        "Arrange in a frame",
        "Text color",
        "3D rotate",
        "Clean up",
        "Chain",
    ] {
        u.go(&format!("hover {t}"), hover(t));
        u.go(&format!("press {t}"), click(t));
        if !["3D rotate", "Clean up", "Chain"].contains(&t) {
            u.go(&format!("esc {t}"), Script::new().key(Key::Escape));
        }
    }
    let m = u.w("Structure", 0);
    u.go("structure menu", click(m));
    let r = u.w("Rotate", 0);
    u.go("hover disabled rotate", hover(r));
    let r = u.w("Flip", 0);
    u.go("hover disabled flip", hover(r));
    let r = u.w("Enclose", 0);
    u.go("brackets with nothing selected", click(r));
    for i in [
        "Arrange as",
        "Insert reaction table",
        "Flip curly",
        "Reaction cond",
        "Apply sugg",
        "Back to auto",
    ] {
        let m = u.w("Reaction", 0);
        // the palette's "Reaction arrow" is lower
        u.go(&format!("reaction menu {i}"), click(m));
        let r = u.w(i, 0);
        u.go(&format!("reaction {i}"), click(r));
    }
    for i in ["Generate", "Optimize", "Conformer", "Parameter"] {
        let [m, _] = u.views3d();
        u.go(&format!("3d menu {i}"), click(m));
        let r = u.w(i, 0);
        if i == "Optimize" {
            u.go("hover disabled optimize", hover(r));
            u.go("esc 3d", Script::new().key(Key::Escape));
        } else {
            u.go(&format!("3d {i}"), click(r).wait(200));
        }
        u.dump(&format!("3d{i}"));
    }
    u.end();
}

#[test]
fn ux_reaction() {
    let mut u = U::new("reaction");
    zoom_out(u.a(), 3);
    // Drawn in the order they come to mind: product in the middle.
    let app = u.app.take().unwrap();
    let mut app = app;
    let at = page(&mut app);
    let s = aminobenzoic_acid(&at, -8.0, 0.0);
    u.app = Some(app);
    u.go("acid", s);
    let app = u.app.as_mut().unwrap();
    let at = page(app);
    let s = quinazolinedione(&at, 0.0, -1.0);
    u.go("product in the middle", s);
    let app = u.app.as_mut().unwrap();
    let at = page(app);
    let s = urea(&at, 8.0, 1.0);
    u.go("urea right", s);
    let m = u.w("Reaction", 0);
    u.go("menu", click(m));
    let r = u.w("Arrange as", 0);
    u.go("hover arrange", hover(r.clone()));
    u.go("arrange", click(r).wait(80));
    u.dump("arranged");
    u.go("undo", chord(scripts::CTRL, Key::Z).wait(80));
    // repair: arrange again, then what?
    let m = u.w("Reaction", 0);
    u.go("menu2", click(m));
    let r = u.w("Arrange as", 0);
    u.go("arrange2", click(r).wait(80));
    let c = reactant_cell(u.app.as_ref().unwrap(), 0, "Sample Mass");
    u.go("hover a cell", hover(c.clone()));
    u.go("one click on a cell", click(c.clone()));
    u.go(
        "double-click",
        Script::new().click(c.clone()).click(c.clone()),
    );
    u.go("typed", Script::new().type_text("1.00g"));
    u.go("tab", Script::new().key(Key::Tab));
    u.go("enter", Script::new().key(Key::Enter));
    let c = reactant_cell(u.app.as_ref().unwrap(), 0, "Equivalents");
    u.go(
        "bad value",
        Script::new()
            .click(c.clone())
            .click(c.clone())
            .wait(3)
            .type_text("abc")
            .key(Key::Enter),
    );
    u.go("esc", Script::new().key(Key::Escape));
    // conditions over the arrow
    let arrow = u
        .ed()
        .molecule
        .objects
        .iter()
        .find_map(|o| o.as_arrow().map(|a| (a.tail, a.head)));
    println!("arrow {arrow:?}");
    let m = u.w("Reaction", 0);
    u.go("menu3", click(m));
    let r = u.w("Reaction cond", 0);
    u.go("conditions item", click(r));
    if let Some((s, e)) = arrow {
        let p = u.pt((s[0] + e[0]) / 2.0, s[1] - 0.8);
        u.go("click over the arrow", click(p));
        u.go("conditions", Script::new().type_text("HOAc, 120 C").wait(3));
        u.go("click away", click(p + vec2(0.0, -200.0)));
        u.go("esc2", Script::new().key(Key::Escape));
    }
    // swap product and urea by dragging
    u.go("select tool", click("Select"));
    let n = u.ed().molecule.atoms.len();
    let last = u.p_atom(n - 1);
    let first = u.p_atom(12);
    u.go("double-click urea", Script::new().click(last).click(last));
    let last = u.p_atom(n - 1);
    u.go(
        "drag urea to the left",
        Script::new().drag_to(last, first + vec2(0.0, -120.0), 8),
    );
    let m = u.w("Reaction", 0);
    u.go("menu4", click(m));
    let r = u.w("Arrange as", 0);
    u.go("arrange3", click(r).wait(80));
    u.end();
}

#[test]
fn ux_mech() {
    let mut u = U::new("mech");
    u.go("hydroxide and MeBr", keys("o"));
    u.go("br", keys("_→→→c1b"));
    u.go("off", Script::new().move_to("Fit to window"));
    let r = u.w("Fit to window", 0);
    u.go("fit", click(r).wait(60));
    u.go("curly", click("Curly arrow"));
    let (o, c) = (u.p_atom(0), u.p_atom(1));
    u.go("click atom with curly", click(o));
    u.go(
        "dragging",
        press_at(o)
            .move_to(o + (c - o) * 0.5)
            .wait(2)
            .move_to(c)
            .wait(2),
    );
    u.go("released", Script::new().release(PointerButton::Primary));
    let b = u.bond(0);
    let br = u.p_atom(2);
    let bc = {
        let p = u.p_atom(1);
        p + (br - p) * 0.6
    };
    let _ = b;
    u.go("bond to Br", Script::new().drag_to(bc, br, 6));
    u.go(
        "wrong start",
        Script::new().drag_to(pos2(300.0, 700.0), pos2(420.0, 640.0), 6),
    );
    u.go("text tool", click("Text"));
    u.go("text click", click(pos2(400.0, 700.0)));
    u.go("text typed", Script::new().type_text("SN2, k2").wait(2));
    u.go("bold", click("Bold"));
    u.go("typed more", Script::new().type_text(" fast"));
    u.go("click elsewhere", click(pos2(700.0, 750.0)));
    u.go("typed there", Script::new().type_text("oops"));
    u.go("single bond picked", click("Single bond"));
    u.go("select all", chord(scripts::CTRL, Key::A));
    u.go("brackets", click("Bracket"));
    let i = u.w("Multiple", 0);
    u.go("brackets multiple", click(i));
    u.end();
}

#[test]
fn ux_3d() {
    let mut u = U::new("3d");
    let [_, v] = u.views3d();
    u.go("3D empty document", click(v));
    let g = u.w("Regenerate", 0);
    u.go("generate with nothing", click(g).wait(60));
    u.go("2D", click(At::role(Role::Button, "2D")));
    u.go("draw", keys("ca1O"));
    let [m, _] = u.views3d();
    u.go("menu", click(m));
    let g = u.w("Generate 3D", 0);
    u.go(
        "generate",
        click(g).wait_for("Generated the 3D model (C6H6O, 13 atoms)"),
    );
    u.dump("model");
    for t in ["Display", "Edit", "Push", "Scan", "Conformers", "Model"] {
        let t2 = At::role(Role::Tab, t);
        u.go(&format!("tab {t}"), click(t2));
        u.dump(t);
    }
    u.end();
}

#[test]
fn ux_badlabel() {
    let mut u = U::new("badlabel");
    u.go("draw", keys("ca1"));
    u.go(
        "label",
        Script::new()
            .key(Key::Backtick)
            .wait(3)
            .type_text("Foo")
            .key(Key::Enter),
    );
    u.go("select all", chord(scripts::CTRL, Key::A).wait(60));
    let [m, _] = u.views3d();
    u.go("menu", click(m));
    let g = u.w("Generate 3D", 0);
    u.go("generate", click(g).wait(300));
    u.dump("after");
    u.go("2D", click(At::role(Role::Button, "2D")));
    u.go("five bonds", keys("_↓↓↓c1←1←1←1←1"));
    u.go("all", chord(scripts::CTRL, Key::A).wait(60));
    u.end();
}

#[test]
fn ux_docs() {
    let mut u = U::with(
        "docs",
        start_with([1000.0, 650.0], Lang::En, egui::Theme::Light),
    );
    u.go("draw", keys("ca1"));
    let mut p = Script::new();
    for _ in 0..9 {
        p = p.click("+").wait(20);
    }
    u.go("ten tabs", p);
    for (i, d) in u.a().state_mut().docs.iter_mut().enumerate().take(2) {
        d.path = Some(format!("/x/2026-12-29 Synthesis of quinazolinedione derivatives, batch {i} final (2).odchem").into());
    }
    u.go("long names", Script::new().wait(5));
    u.dump("tabs");
    let c = u.w("Close (unsaved", 0);
    u.go("close dirty", click(c));
    u.go("esc", Script::new().key(Key::Escape));
    u.dump("esc");
    u.end();
}

#[test]
fn ux_assembly() {
    let mut u = U::new("assembly");
    u.go("draw", keys("ca1"));
    u.go("assembly", click(At::role(Role::Button, "Assembly")));
    u.dump("empty");
    let [m, _] = u.views3d();
    u.go("menu", click(m));
    u.end();
}

fn count(u: &mut U) -> (usize, usize) {
    let e = &u.a().state().active_doc().unwrap().editor;
    (e.molecule.atoms.len(), e.undo_stack.len())
}

#[test]
fn ux_popups() {
    let mut u = U::new("popups");
    u.go("ring", keys("ca"));
    let page_at = pos2(850.0, 780.0);
    for t in [
        "Bracket",
        "Arrange in a frame",
        "Periodic table…",
        "Structure",
        "File",
    ] {
        let before = count(&mut u);
        let w = u.w(t, 0);
        u.go(&format!("open {t}"), click(w));
        u.go(&format!("outside {t}"), click(page_at));
        let after = count(&mut u);
        println!("POPUP {t}: atoms,undo {before:?} -> {after:?}");
        if after != before {
            u.go(&format!("undo {t}"), chord(scripts::CTRL, Key::Z));
        }
    }
    u.go("right click", right(pos2(850.0, 600.0)));
    let before = count(&mut u);
    u.go("outside right click", click(pos2(300.0, 300.0)));
    println!("POPUP context: {before:?} -> {:?}", count(&mut u));
    let a = u.p_atom(1);
    u.go("right-click atom", right(a));
    u.dump("atommenu");
    u.go("esc", Script::new().key(Key::Escape));
    // the label box: wider labels
    for l in ["OMe", "CO2Me", "OC12H25"] {
        let a = u.p_atom(1);
        u.go(
            &format!("label {l}"),
            Script::new()
                .move_to(a)
                .wait(2)
                .key(Key::Backtick)
                .wait(3)
                .type_text(l)
                .wait(5),
        );
        u.go(
            &format!("label {l} cancelled"),
            Script::new().key(Key::Escape),
        );
    }
    u.end();
}

/// Benzene to pyridine.
#[test]
fn ux_pyridine() {
    let mut u = U::new("pyridine");
    u.go("ring", click("Benzene ring").click(pos2(500.0, 450.0)));
    let ps: Vec<Pos2> = (0..6).map(|n| u.p_atom(n)).collect();
    let near = |p: Pos2| At::from(p).within([30.0, 30.0]);
    u.go(
        "key way",
        Script::new()
            .move_to(near(ps[1]))
            .wait(2)
            .then(chord(Modifiers::SHIFT, Key::N)),
    );
    u.go("undo", chord(scripts::CTRL, Key::Z));
    u.go(
        "mouse: N, click",
        click(At::role(Role::Button, "N")).click(near(ps[1])),
    );
    u.go("undo2", chord(scripts::CTRL, Key::Z));
    u.go("mouse: erase", click("Eraser").click(near(ps[1])));
    u.go(
        "mouse: N",
        click(At::role(Role::Button, "N")).click("Single bond"),
    );
    u.go(
        "mouse: bonds",
        Script::new()
            .drag_to(near(ps[0]), near(ps[1]), 6)
            .wait(20)
            .drag_to(near(ps[1]), near(ps[2]), 6)
            .wait(20),
    );
    println!(
        "SMILES {:?}",
        crate::smiles::compute(&u.ed().molecule, &Config::default())
    );
    u.end();
}

/// A wrong product put right, and the table filled.
#[test]
fn ux_fix() {
    let mut u = U::new("fix");
    zoom_out(u.a(), 3);
    let at = page(u.a());
    let s = aminobenzoic_acid(&at, -8.0, 0.0)
        .then(quinazolinedione(&at, 0.0, -1.0))
        .then(urea(&at, 8.0, 1.0));
    u.go("drawn", s);
    let m = u.w("Reaction", 0);
    u.go("menu", click(m));
    let r = u.w("Arrange as", 0);
    u.go("arrange", click(r).wait(80));
    // 1: try again on all
    let m = u.w("Reaction", 0);
    u.go("again menu", click(m));
    let r = u.w("Arrange as", 0);
    u.go("again", click(r).wait(80));
    // 2: undo, move, arrange
    let un = u.w("Undo", 0);
    u.go("fix undo", click(un).wait(80));
    let n = u.ed().molecule.atoms.len();
    let (c, first) = (u.p_atom(n - 1), u.p_atom(0));
    u.go(
        "fix drag",
        Script::new()
            .click("Select")
            .wait(40)
            .click(At::from(c).within([30.0, 30.0]))
            .click(At::from(c).within([30.0, 30.0])),
    );
    let (c, first2) = (u.p_atom(n - 1), u.p_atom(0));
    let _ = first;
    u.go(
        "fix move",
        Script::new().drag_to(
            At::from(c).within([30.0, 30.0]),
            At::from(first2 + vec2(60.0, 160.0)).within([60.0, 60.0]),
            8,
        ),
    );
    u.go("fix esc", Script::new().key(Key::Escape));
    let m = u.w("Reaction", 0);
    u.go("fix menu", click(m));
    let r = u.w("Arrange as", 0);
    u.go("fix arrange", click(r).wait(80));
    for (k, row, v) in [
        (0, "Sample Mass", "1.00g"),
        (1, "Equivalents", "1.5"),
        (1, "Density", "1.3"),
        (0, "%Weight", "98"),
    ] {
        let c = reactant_cell(u.app.as_ref().unwrap(), k, row);
        u.go(
            &format!("cell {row}"),
            click(c.clone())
                .click(c)
                .wait(2)
                .type_text(v)
                .key(Key::Enter),
        );
    }
    u.end();
}

#[test]
fn ux_tabs() {
    let mut u = U::with(
        "tabs",
        start_with([1280.0, 900.0], Lang::En, egui::Theme::Light),
    );
    let mut p = Script::new();
    for _ in 0..12 {
        p = p.click("+").wait(20);
    }
    u.go("+ twelve times", p);
    println!("TABS {}", u.a().state().docs.len());
    u.dump("tabs");
    for i in 0..3 {
        u.go(&format!("ctrl n {i}"), chord(scripts::CTRL, Key::N));
    }
    println!("TABS {}", u.a().state().docs.len());
    let e = Script::new().move_to("Fit to window");
    u.go("away", e);
    u.end();
}

#[test]
fn ux_3dtips() {
    let mut u = U::with(
        "3dtips",
        start_with([1000.0, 650.0], Lang::En, egui::Theme::Light),
    );
    u.go("ring", keys("ca1"));
    let [_, v] = u.views3d();
    u.go("view", click(v));
    for t in ["Edit", "Push", "Conformers"] {
        let w = At::role(Role::Tab, t);
        u.go(&format!("hover {t}"), hover(w));
    }
    u.go("hover ToTwoD", hover(At::from("To 2D (keep conformation)")));
    let g = u.w("Regenerate", 0);
    u.go(
        "generated",
        click(g).wait_for("Generated the 3D model (C7H8, 15 atoms)"),
    );
    for t in ["Display", "Model", "Edit", "Push", "Scan", "Conformers"] {
        u.go(&format!("tab {t}"), click(At::role(Role::Tab, t)));
        u.dump(t);
    }
    u.go("back", click(At::role(Role::Button, "2D")));
    u.go("changed", keys("c1o"));
    let [_, v] = u.views3d();
    u.go("3D after a change", click(v));
    u.end();
}

#[test]
fn ux_more() {
    let mut u = U::new("more");
    // A carbon with too many bonds: does it say what is wrong?
    let a = pos2(500.0, 450.0);
    u.go(
        "too many bonds",
        click("Double bond")
            .click(a)
            .wait(30)
            .click(a)
            .wait(30)
            .click(a)
            .wait(30)
            .click(a),
    );
    u.go("away", Script::new().move_to("Fit to window"));
    u.go("over it", hover(a));
    u.go("all", chord(scripts::CTRL, Key::A).wait(60));
    // Erasing by a drag from empty space.
    u.go(
        "eraser from the page",
        click("Eraser").drag_to(pos2(380.0, 330.0), pos2(620.0, 560.0), 8),
    );
    u.end();
}

#[test]
fn ux_langs() {
    for (n, l) in [
        ("en", Lang::En),
        ("ko", Lang::Ko),
        ("hans", Lang::ZhHans),
        ("hant", Lang::ZhHant),
        ("ru", Lang::Ru),
        ("de", Lang::De),
    ] {
        U::with(
            &format!("lang_{n}"),
            start_with([1000.0, 650.0], l, egui::Theme::Light),
        )
        .end();
    }
}
