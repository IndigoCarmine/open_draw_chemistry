//! What is remembered between runs, and read of what other versions saved.

use super::*;
use crate::app::zoom::{DEFAULT_UI_ZOOM, sanitized_ui_zoom, start_ui_zoom};
use crate::app::{OpenDrawApp, load_config};
use crate::ui::viewport3d::{LookKind, OutlineMode, Outlines, ViewLook};

/// eframe's storage holding one saved state, as `app.ron` would.
pub(super) struct SavedState(pub(super) String);

impl eframe::Storage for SavedState {
    fn get_string(&self, key: &str) -> Option<String> {
        (key == eframe::APP_KEY).then(|| self.0.clone())
    }
    fn set_string(&mut self, _key: &str, value: String) {
        self.0 = value;
    }
    fn remove_string(&mut self, _key: &str) {
        self.0.clear();
    }
    fn flush(&mut self) {}
}

/// Settings a later version saved with values this one does not have still load: the right
/// panel's tab and the push's kind as their defaults, the rest as saved, rather than every
/// setting going back to its default. Settings this version saves still load as saved.
#[test]
fn settings_of_a_later_version_load_with_their_unknown_values_as_defaults() {
    use crate::three_d::push::PushKind;
    let storage = SavedState(
        "(show_properties: false, properties_tab: Reactions, \
         view3d: (numbers: true, push: (kind: Magnet, angle: 30.0)), check_updates: false)"
            .to_owned(),
    );
    let app: OpenDrawApp =
        eframe::get_value(&storage, eframe::APP_KEY).expect("the saved state did not load");
    assert_eq!(app.properties_tab, ui::properties::Tab::default());
    assert_eq!(app.view3d.push.kind, PushKind::default());
    assert_eq!(app.view3d.push.angle, 30.0);
    assert!(app.view3d.numbers);
    assert!(!app.show_properties && !app.check_updates);

    let mut storage = SavedState(String::new());
    let mut app = OpenDrawApp {
        properties_tab: ui::properties::Tab::Design,
        ..Default::default()
    };
    app.view3d.push.kind = PushKind::Spin;
    eframe::set_value(&mut storage, eframe::APP_KEY, &app);
    let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
    assert_eq!(back.properties_tab, ui::properties::Tab::Design);
    assert_eq!(back.view3d.push.kind, PushKind::Spin);
}

/// The push's strengths read however many kinds were saved: as 0.16 saved them (and this
/// version does), with a kind a later version added after them, as a list, with fewer, or
/// by kind with one this version does not know. The other settings load as saved.
#[test]
fn the_push_strengths_of_any_version_load_with_the_other_settings() {
    use crate::three_d::push::PushKind;
    let defaults = crate::push::Settings::default().strengths;
    for (strengths, expected) in [
        ("(6.0, 3.0, 7.0)", [6.0, 3.0, 7.0]),
        ("(6.0, 3.0, 7.0, 4.0)", [6.0, 3.0, 7.0]),
        ("[6.0, 3.0, 7.0, 4.0, 1.0]", [6.0, 3.0, 7.0]),
        ("(6.0,)", [6.0, defaults[1], defaults[2]]),
        (
            "{Floor: 7.0, Magnet: 4.0, Dryer: 6.0}",
            [6.0, defaults[1], 7.0],
        ),
    ] {
        let storage = SavedState(format!(
            "(recent: [\"a.cdxml\"], show_properties: false, \
             view3d: (numbers: true, push: (kind: Spin, strengths: {strengths}, angle: 30.0)), \
             check_updates: false)"
        ));
        let app: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY)
            .unwrap_or_else(|| panic!("{strengths}: the saved state did not load"));
        let push = app.view3d.push;
        assert_eq!(push.strengths, expected, "{strengths}");
        assert_eq!(
            (push.kind, push.angle),
            (PushKind::Spin, 30.0),
            "{strengths}"
        );
        assert!(app.view3d.numbers && !app.show_properties && !app.check_updates);
        assert_eq!(app.recent, [PathBuf::from("a.cdxml")], "{strengths}");
    }

    // Written as 0.16 wrote them, one for each kind in order, and read back.
    let mut storage = SavedState(String::new());
    let mut app = OpenDrawApp::default();
    app.view3d.push.strengths = [6.0, 3.0, 7.0];
    eframe::set_value(&mut storage, eframe::APP_KEY, &app);
    assert!(
        storage.0.contains("strengths:(6.0,3.0,7.0)"),
        "{}",
        storage.0
    );
    let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
    assert_eq!(back.view3d.push.strengths, [6.0, 3.0, 7.0]);
}

/// The 3D panel's tab is remembered with the settings; one a later version added, or none
/// saved (an earlier version's settings), reads as the default, 編集, the rest as saved.
#[test]
fn the_3d_panels_tab_is_remembered() {
    use ui::view3d::Tab3d;
    assert_eq!(Tab3d::default(), Tab3d::Edit);
    for tab in Tab3d::ALL {
        let mut storage = SavedState(String::new());
        let mut app = OpenDrawApp::default();
        app.view3d.tab = tab;
        eframe::set_value(&mut storage, eframe::APP_KEY, &app);
        let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
        assert_eq!(back.view3d.tab, tab);
    }
    for saved in ["(tab: Lighting, numbers: true)", "(numbers: true)"] {
        let storage = SavedState(format!("(show_properties: false, view3d: {saved})"));
        let app: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY)
            .unwrap_or_else(|| panic!("{saved}: the saved state did not load"));
        assert_eq!(app.view3d.tab, Tab3d::default(), "{saved}");
        assert!(app.view3d.numbers && !app.show_properties, "{saved}");
    }
}

/// Every 3D style name saved by an earlier version loads as the style that draws it now:
/// the old light style (ball-and-stick with small atoms) and ball-and-stick as
/// ball-and-stick, the sphere styles as spheres, an unknown name as the default. The state
/// around them loads as saved.
#[test]
fn a_saved_3d_style_loads_as_the_style_that_draws_it() {
    use crate::ui::viewport3d::Style3d;
    for (saved, expected) in [
        ("Light", Style3d::BallAndStick),
        ("BallStick", Style3d::BallAndStick),
        ("BallAndStick", Style3d::BallAndStick),
        ("Spheres", Style3d::Spheres),
        ("SpaceFilling", Style3d::Spheres),
        ("Wireframe", Style3d::Wireframe),
        ("SomethingNewer", Style3d::default()),
    ] {
        let storage = SavedState(format!(
            "(show_properties: false, view3d: (style: {saved}, numbers: true))"
        ));
        let app: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY)
            .unwrap_or_else(|| panic!("{saved}: the saved state did not load"));
        assert_eq!(app.view3d.style, expected, "{saved}");
        assert!(app.view3d.numbers, "{saved}");
        // Saved before the outline existed: each look's checkbox as it is designed (off in
        // the standard look), as it was.
        assert_eq!(app.view3d.outlines, Outlines::designed(), "{saved}");
        assert!(!app.show_properties, "{saved}");
        // Saved before the background could be picked: the look's own, dark, as it was.
        assert_eq!(app.view3d.background, None, "{saved}");
        assert_eq!(app.viewer_background(), theme::VIEWER_BACKGROUND);
        // Saved before looks existed: the standard renderer in both views.
        assert_eq!(app.view3d.look, ViewLook::STANDARD, "{saved}");
    }
    // The default looks as it did before: ball-and-stick.
    assert_eq!(Style3d::default(), Style3d::BallAndStick);
}

/// Each look, with the schematic's and the sketch's options, is saved and restored as
/// chosen; the toolbar's command sets the one the 3D and the assembly views share, from
/// either of them.
#[test]
fn the_3d_look_round_trips() {
    use crate::ui::viewport3d::{LookKind, RingStyle, SchematicColors, SketchMedium};
    for kind in LookKind::ALL {
        let look = ViewLook {
            kind,
            rings: RingStyle::Loop,
            palette: SchematicColors::WarmGraphite,
            sketch: SketchMedium::ColoredPencil,
        };
        let mut storage = SavedState(String::new());
        let mut app = OpenDrawApp::default();
        app.view3d.look = look;
        eframe::set_value(&mut storage, eframe::APP_KEY, &app);
        let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
        assert_eq!(back.view3d.look, look);
    }
    let ctx = egui::Context::default();
    let mut app = app_with_one_untitled();
    let schematic = ViewLook {
        kind: LookKind::Schematic,
        ..ViewLook::STANDARD
    };
    app.view = ViewMode::Assembly;
    app.run(&ctx, Command::SetLook3d(schematic));
    assert_eq!(app.view3d.look, schematic, "the 3D view's too");
    app.view = ViewMode::ThreeD;
    app.run(&ctx, Command::SetLook3d(ViewLook::STANDARD));
    assert_eq!(app.view3d.display().look, ViewLook::STANDARD);
}

/// Each 3D style and each look's 輪郭線 checkbox, which the 3D view and the assembly view
/// share, is saved and restored as chosen.
#[test]
fn the_3d_style_round_trips() {
    use crate::ui::viewport3d::Style3d;
    let patterns = [
        Outlines::designed(),
        Outlines::from_fn(|kind| !kind.designed_outline()),
        Outlines::from_fn(|_| true),
        Outlines::from_fn(|_| false),
    ];
    for style in Style3d::ALL {
        for outlines in patterns {
            let mut storage = SavedState(String::new());
            let mut app = OpenDrawApp::default();
            app.view3d.style = style;
            app.view3d.outlines = outlines;
            eframe::set_value(&mut storage, eframe::APP_KEY, &app);
            assert!(!storage.0.contains("outline_mode"), "{}", storage.0);
            let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
            assert_eq!(back.view3d.style, style);
            assert_eq!(back.view3d.outlines, outlines);
        }
    }
}

/// The viewers' background is one for both: picked in the 3D view or the assembly view for
/// both, put back to the look's own with `None`, ignored in the drawing, and remembered. A
/// colour picked is shown in any look.
#[test]
fn the_viewer_background_is_shared_by_both_views_and_remembered() {
    use crate::ui::viewport3d::LookKind;
    let ctx = egui::Context::default();
    let mut app = OpenDrawApp::default();
    assert_eq!(app.view3d.background, None);
    app.view = ViewMode::ThreeD;
    app.run(&ctx, Command::SetBackground3d(Some([255, 255, 255])));
    assert_eq!(app.view3d.display().background, Some([255, 255, 255]));
    app.view = ViewMode::Assembly;
    app.run(&ctx, Command::SetBackground3d(Some([10, 20, 30])));
    assert_eq!(app.view3d.display().background, Some([10, 20, 30]));
    app.view = ViewMode::TwoD;
    app.run(&ctx, Command::SetBackground3d(None));
    assert_eq!(
        app.view3d.background,
        Some([10, 20, 30]),
        "not from the drawing"
    );

    // In any look.
    app.view3d.look.kind = LookKind::Sketch;
    assert_eq!(app.viewer_background(), [10, 20, 30]);

    let mut storage = SavedState(String::new());
    eframe::set_value(&mut storage, eframe::APP_KEY, &app);
    let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
    assert_eq!(back.view3d.background, Some([10, 20, 30]));

    app.view = ViewMode::Assembly;
    app.run(&ctx, Command::SetBackground3d(None));
    assert_eq!(app.view3d.background, None);
    assert_eq!(app.viewer_background(), app.view3d.look.own_background());
    app.view3d.look.kind = LookKind::Standard;
    assert_eq!(
        app.viewer_background(),
        theme::VIEWER_BACKGROUND,
        "the standard look's own"
    );
}

/// Settings saved by the versions with one background for both viewers and a 輪郭線
/// checkbox load as they were shown. The background was shown in the standard look only:
/// a view in that look keeps it, a view in another look keeps showing the look's own. The
/// checkbox rimmed the standard renderer and the schematic and nothing else; it loads as
/// the checkboxes that draw the same in every look, as the list after it read it (see
/// `Outlines::saved`).
#[test]
fn settings_of_earlier_versions_load_as_they_were_shown() {
    let load = |text: String| -> OpenDrawApp {
        let storage = SavedState(text);
        eframe::get_value(&storage, eframe::APP_KEY).unwrap_or_else(|| panic!("{}", storage.0))
    };
    for kind in LookKind::ALL {
        for on in [false, true] {
            let app = load(format!(
                "(background_3d: (10, 20, 30), \
                 view3d: (look: (kind: {kind:?}), outline: {on}), \
                 assembly_view: (look: (kind: {kind:?}), outline: {on}))"
            ));
            let standard = kind == LookKind::Standard;
            let display = app.view3d.display();
            assert_eq!(display.look.kind, kind);
            assert_eq!(
                display.background,
                standard.then_some([10, 20, 30]),
                "{kind:?}"
            );
            assert_eq!(
                display.outlines,
                OutlineMode::from_checkbox(on, kind).outlines(),
                "{kind:?} {on}"
            );
            // Saved again, the earlier keys are gone and the checkboxes stay.
            let mut storage = SavedState(String::new());
            eframe::set_value(&mut storage, eframe::APP_KEY, &app);
            assert!(!storage.0.contains("background_3d"), "{}", storage.0);
            assert!(!storage.0.contains("outline:"), "{}", storage.0);
            let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
            assert_eq!(back.view3d.display(), app.view3d.display());
        }
    }
    // The default dark background is the standard look's own.
    let [r, g, b] = crate::theme::VIEWER_BACKGROUND;
    let app = load(format!("(background_3d: ({r}, {g}, {b}))"));
    assert_eq!(app.view3d.background, None);
    // The same in JSON.
    let app: OpenDrawApp = serde_json::from_str(
        r#"{"background_3d": [1, 2, 3], "view3d": {"outline": true},
            "assembly_view": {"look": {"kind": "Paper"}}}"#,
    )
    .unwrap();
    assert_eq!(app.view3d.background, Some([1, 2, 3]));
    assert_eq!(app.view3d.outlines, Outlines::from_fn(|_| true));
    assert_eq!(
        app.view3d.look.kind,
        LookKind::Standard,
        "the 3D view's look"
    );
}

/// Settings saved by the version with the 輪郭線 list (one setting for every look: the
/// look's own lines, on or off) load as the checkboxes that draw the same in every look:
/// the look's own as each look's designed value, on and off as on and off. The list wins
/// over the older checkbox; saved again, only the checkboxes are written.
#[test]
fn settings_of_the_outline_list_load_as_they_were_shown() {
    let load = |text: String| -> OpenDrawApp {
        let storage = SavedState(text);
        eframe::get_value(&storage, eframe::APP_KEY).unwrap_or_else(|| panic!("{}", storage.0))
    };
    for kind in LookKind::ALL {
        for (mode, other) in [
            (OutlineMode::LookDefault, OutlineMode::On),
            (OutlineMode::On, OutlineMode::Off),
            (OutlineMode::Off, OutlineMode::LookDefault),
        ] {
            let app = load(format!(
                "(view3d: (look: (kind: {kind:?}), outline_mode: {mode:?}), \
                 assembly_view: (look: (kind: {kind:?}), outline_mode: {other:?}, \
                 outline: true))"
            ));
            // The 3D view's, which both views now share.
            assert_eq!(
                app.view3d.outlines,
                mode.outlines(),
                "{kind:?} {mode:?} {other:?}"
            );
            // The look shown draws what it drew.
            assert_eq!(app.view3d.outlines.get(kind), mode.draws(kind));
            let mut storage = SavedState(String::new());
            eframe::set_value(&mut storage, eframe::APP_KEY, &app);
            assert!(!storage.0.contains("outline_mode"), "{}", storage.0);
            let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
            assert_eq!(back.view3d.outlines, app.view3d.outlines);
        }
    }
    // The same in JSON.
    let app: OpenDrawApp = serde_json::from_str(
        r#"{"view3d": {"look": {"kind": "Paper"}, "outline_mode": "Off"},
            "assembly_view": {"outline_mode": "LookDefault"}}"#,
    )
    .unwrap();
    assert_eq!(app.view3d.outlines, Outlines::from_fn(|_| false));
}

/// The shortcuts and drawing style saved in the user's directory win; without them, the
/// defaults (or a file in the folder the app was started from).
#[test]
fn the_shortcuts_come_from_the_user_directory_when_it_has_them() {
    let dir = std::env::temp_dir().join(format!("odc-app-config-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let default_width = Config::default().style.bond_width;

    // An empty user directory: the defaults (the tests start in the repository, which has
    // no `chembuilder_config.json`).
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(load_config(Some(&dir)).style.bond_width, default_width);
    assert_eq!(load_config(None).style.bond_width, default_width);

    let mut saved = Config::default();
    saved.style.bond_width = default_width * 2.0;
    saved.save_to(&dir).unwrap();
    assert_eq!(
        load_config(Some(&dir)).style.bond_width,
        default_width * 2.0
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The update check is on unless the user turned it off, including for the state files of
/// versions from before there was one.
#[test]
fn the_update_check_setting_defaults_on_and_round_trips() {
    let older = SavedState("(show_properties: false)".to_owned());
    let app: OpenDrawApp = eframe::get_value(&older, eframe::APP_KEY).unwrap();
    assert!(app.check_updates);

    for check_updates in [false, true] {
        let mut storage = SavedState(String::new());
        let app = OpenDrawApp {
            check_updates,
            ..Default::default()
        };
        eframe::set_value(&mut storage, eframe::APP_KEY, &app);
        let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
        assert_eq!(back.check_updates, check_updates);
    }
}

/// Nothing is sent to NCI unless the user said yes, in the panel or in the 構造 menu.
#[test]
fn the_online_lookup_is_undecided_until_the_user_says_so() {
    let older = SavedState("(show_properties: false)".to_owned());
    let mut app: OpenDrawApp = eframe::get_value(&older, eframe::APP_KEY).unwrap();
    assert_eq!(app.online_lookup, None);
    for expected in [true, false] {
        app.run(&egui::Context::default(), Command::ToggleOnlineLookup);
        let mut storage = SavedState(String::new());
        eframe::set_value(&mut storage, eframe::APP_KEY, &app);
        app = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
        assert_eq!(app.online_lookup, Some(expected));
    }
}

/// Curly arrows are suggested unless the user turned that off in the 反応 menu.
#[test]
fn the_mechanism_setting_defaults_on_and_round_trips() {
    let older = SavedState("(show_properties: false)".to_owned());
    let mut app: OpenDrawApp = eframe::get_value(&older, eframe::APP_KEY).unwrap();
    assert!(app.suggest_mechanism);
    for expected in [false, true] {
        app.run(&egui::Context::default(), Command::ToggleMechanism);
        let mut storage = SavedState(String::new());
        eframe::set_value(&mut storage, eframe::APP_KEY, &app);
        app = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
        assert_eq!(app.suggest_mechanism, expected);
    }
}

/// The most level bond is put straight unless the user chose otherwise in the 構造 menu; what a
/// later version may add reads as that.
#[test]
fn the_straighten_setting_round_trips() {
    use chembuider_rs::molecule::Straighten;
    for saved in ["(show_properties: false)", "(straighten: Slanted)"] {
        let saved = SavedState(saved.to_owned());
        let app: OpenDrawApp = eframe::get_value(&saved, eframe::APP_KEY).unwrap();
        assert_eq!(app.straighten, Straighten::Level);
    }
    let mut app = OpenDrawApp::default();
    for way in [Straighten::Upright, Straighten::Off, Straighten::Level] {
        app.run(&egui::Context::default(), Command::Straighten(way));
        let mut storage = SavedState(String::new());
        eframe::set_value(&mut storage, eframe::APP_KEY, &app);
        app = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
        assert_eq!(app.straighten, way);
    }
}

/// The gap between an arrow and what is placed on it is remembered; settings saved before there was one
/// have the usual.
#[test]
fn the_arrow_gap_round_trips() {
    use chembuider_rs::molecule::on_arrow::DEFAULT_ARROW_GAP;
    let saved = SavedState("(show_properties: false)".to_owned());
    let mut app: OpenDrawApp = eframe::get_value(&saved, eframe::APP_KEY).unwrap();
    assert_eq!(app.arrow_gap, DEFAULT_ARROW_GAP);
    app.run(&egui::Context::default(), Command::ArrowGap(8.5));
    let mut storage = SavedState(String::new());
    eframe::set_value(&mut storage, eframe::APP_KEY, &app);
    app = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
    assert_eq!(app.arrow_gap, 8.5);
}

/// Guards the persistence contract: state must survive a serialize round-trip, which is
/// what eframe does between launches.
#[test]
fn state_survives_a_serde_round_trip() {
    let mut app = OpenDrawApp::default();
    app.remember(Path::new("x.cdxml"));
    app.show_properties = false;
    app.view3d.background = Some([0xFA, 0xF0, 0xE6]);
    app.view3d.outlines.set(LookKind::Paper, true);
    app.assembly_view.color = ui::assembly::ColorMode::Component;
    app.new_document();

    let json = serde_json::to_string(&app).expect("serialize");
    let restored: OpenDrawApp = serde_json::from_str(&json).expect("deserialize");

    assert_eq!(restored.recent, vec![PathBuf::from("x.cdxml")]);
    assert!(!restored.show_properties);
    assert_eq!(restored.view3d.background, Some([0xFA, 0xF0, 0xE6]));
    assert!(restored.view3d.outlines.get(LookKind::Paper));
    assert_eq!(
        restored.assembly_view.color,
        ui::assembly::ColorMode::Component
    );
    assert!(restored.docs.is_empty(), "documents are not persisted");
}

/// The first frame is laid out for the window, not for egui's placeholder of 10000 points:
/// a 3D view that wide is more than the GPU can draw.
#[test]
fn the_first_frame_is_laid_out_for_the_window() {
    let ctx = egui::Context::default();
    start_ui_zoom(&ctx, DEFAULT_UI_ZOOM);
    // As egui-winit gives the window's size: in points at the zoom in effect.
    let window = egui::vec2(1280.0, 820.0) / ctx.zoom_factor();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, window)),
        ..Default::default()
    };
    let mut seen = None;
    let mut output = ctx.run_ui(raw, |ui| {
        seen = Some((ui.ctx().viewport_rect().size(), ui.ctx().pixels_per_point()));
    });
    output.textures_delta.clear();
    let (size, ppp) = seen.unwrap();
    assert!((size - window).length() < 0.1, "{size:?}");
    assert_eq!(ppp, DEFAULT_UI_ZOOM);
}

/// The UI scale is relative to the OS's: remembered, defaulted for older state files and
/// kept usable whatever a state file says.
#[test]
fn the_ui_zoom_is_remembered_and_kept_sane() {
    let app = OpenDrawApp {
        ui_zoom: 1.5,
        ..Default::default()
    };
    let json = serde_json::to_string(&app).expect("serialize");
    let restored: OpenDrawApp = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(restored.ui_zoom, 1.5);

    let old: OpenDrawApp = serde_json::from_str("{}").expect("deserialize");
    assert_eq!(old.ui_zoom, DEFAULT_UI_ZOOM);

    assert_eq!(sanitized_ui_zoom(0.0), 0.5);
    assert_eq!(sanitized_ui_zoom(100.0), 4.0);
    assert_eq!(sanitized_ui_zoom(f32::NAN), DEFAULT_UI_ZOOM);
    assert_eq!(sanitized_ui_zoom(1.25), 1.25);
}

/// The 2D＋3D split view is gone: a saved state in it opens in 2D, the rest as saved.
#[test]
fn a_saved_split_view_opens_in_2d() {
    for (saved, expected) in [
        ("Split", ViewMode::TwoD),
        ("TwoD", ViewMode::TwoD),
        ("ThreeD", ViewMode::ThreeD),
        ("SomethingNewer", ViewMode::TwoD),
    ] {
        let storage = SavedState(format!(
            "(show_properties: false, view: {saved}, view3d: (numbers: true))"
        ));
        let app: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY)
            .unwrap_or_else(|| panic!("{saved}: the saved state did not load"));
        assert_eq!(app.view, expected, "{saved}");
        assert!(!app.show_properties && app.view3d.numbers, "{saved}");
    }
}

/// A saved assembly view (and its display options) loads as saved; the style, look,
/// outlines and background an earlier version saved for it apart from the 3D view's give
/// way to the 3D view's, which both views now share.
#[test]
fn the_assembly_view_and_its_options_are_remembered() {
    use crate::ui::viewport3d::Style3d;
    let storage = SavedState(
        "(view: Assembly, view3d: (style: Spheres, background: Some((1, 2, 3))), \
         assembly_view: (style: Wireframe, look: (kind: Sketch), background: Some((9, 9, 9)), \
         outlines: (standard: true), color: Molecule))"
            .to_owned(),
    );
    let app: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
    assert_eq!(app.view, ViewMode::Assembly);
    assert_eq!(app.assembly_view.color, ui::assembly::ColorMode::Molecule);
    let display = app.view3d.display();
    assert_eq!(display.style, Style3d::Spheres, "the 3D view's");
    assert_eq!(display.look, ViewLook::STANDARD);
    assert_eq!(display.background, Some([1, 2, 3]));
    assert_eq!(display.outlines, Outlines::designed());
    // Saved again, the assembly view's own are gone.
    let mut storage = SavedState(String::new());
    eframe::set_value(&mut storage, eframe::APP_KEY, &app);
    let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
    assert_eq!(back.view3d.display(), display);
    assert_eq!(back.assembly_view.color, ui::assembly::ColorMode::Molecule);
    // Without the 3D view's saved, the defaults: still not the assembly view's.
    let storage = SavedState("(assembly_view: (style: Wireframe))".to_owned());
    let app: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
    assert_eq!(app.view3d.style, Style3d::default());
}

/// The language list (behind the toolbar's globe button and in the View menu) offers every
/// language; choosing one switches the UI to it, and the choice is saved.
#[test]
fn choosing_a_language_switches_the_ui_and_is_remembered() {
    let ctx = egui::Context::default();
    let mut app = OpenDrawApp::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let input = |events: Vec<egui::Event>| egui::RawInput {
        screen_rect: Some(screen),
        events,
        ..Default::default()
    };

    // A headless frame of the toolbar (with its globe button) and of the language list,
    // whose rows are the languages in order.
    let mut out = Vec::new();
    let mut list = egui::Rect::NOTHING;
    let frame = |events, out: &mut Vec<Command>, list: &mut egui::Rect| {
        let state = app.menu_state();
        let mut output = ctx.run_ui(input(events), |ui| {
            ui::menu::toolbar(
                ui,
                &state,
                &mut Default::default(),
                &mut Default::default(),
                out,
            );
            let top = ui.next_widget_position();
            ui.vertical(|ui| ui::menu::language_list(ui, state.language, out));
            *list = egui::Rect::from_min_max(top, ui.min_rect().max);
        });
        output.textures_delta.clear();
    };
    frame(Vec::new(), &mut out, &mut list);
    assert!(out.is_empty());
    assert!(list.height() > 0.0);

    // Click the row of Deutsch.
    let index = Lang::ALL.iter().position(|&l| l == Lang::De).unwrap();
    let row = list.height() / Lang::ALL.len() as f32;
    let pos = egui::pos2(list.left() + 8.0, list.top() + row * (index as f32 + 0.5));
    let press = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(vec![egui::Event::PointerMoved(pos)], &mut out, &mut list);
    frame(vec![press(true)], &mut out, &mut list);
    frame(vec![press(false)], &mut out, &mut list);
    assert_eq!(out, vec![Command::SetLanguage(Lang::De)]);

    for command in out {
        app.run(&ctx, command);
    }
    assert_eq!(app.language, Some(Lang::De));
    assert_eq!(crate::i18n::language(), Lang::De);
    assert_eq!(app.menu_state().language, Lang::De);

    let mut storage = SavedState(String::new());
    eframe::set_value(&mut storage, eframe::APP_KEY, &app);
    assert!(storage.0.contains("\"de\""), "{}", storage.0);
    let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
    assert_eq!(back.language, Some(Lang::De));
}

/// Every app language has a chembuider-rs language with the same tag, so the language hook
/// in `apply_language` localises the library's panels (the analysis panel's "Other names"
/// section and its kind labels among them) in every language the app offers.
#[test]
fn every_app_language_reaches_the_library() {
    for lang in Lang::ALL {
        let library = chembuider_rs::i18n::Language::from_tag(lang.code());
        assert_eq!(library.map(|l| l.tag()), Some(lang.code()), "{lang:?}");
    }
}

/// The UI scale steps by tenths, as egui's own keyboard zoom did, within its range.
#[test]
fn the_ui_scale_steps_by_tenths_within_its_range() {
    use ui::UiZoom::{In, Out, Reset};
    assert_eq!(In.after(1.1), 1.2);
    assert_eq!(Out.after(1.1), 1.0);
    assert_eq!(In.after(1.23), 1.3);
    assert_eq!(Reset.after(2.0), 1.0);
    assert_eq!(In.after(4.0), 4.0);
    assert_eq!(Out.after(0.5), 0.5);
    assert!(!In.changes(4.0) && !Out.changes(0.5) && !Reset.changes(1.0));
    assert!(In.changes(1.0) && Out.changes(1.0) && Reset.changes(1.1));
}
