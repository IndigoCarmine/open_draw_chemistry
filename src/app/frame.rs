//! One frame of the window: its bars, its panels and the view between them.

use chembuider_rs::bond_menu;

use super::OpenDrawApp;
use super::closing::PendingClose;
use super::updating::report_failed_install;
use super::zoom::ui_zoom_keys;
use crate::document::Document;
use crate::fragments;
use crate::theme;
use crate::three_d;
use crate::ui::{self, Command, ViewMode};
use crate::update;
use crate::widgets::button::Button;

/// What an open text box needs of the bars drawn before the canvas, after them: a press on the
/// toolbar's format section (`format`) is part of typing the text, not the press elsewhere that
/// commits it; and the Escape or Enter that closed a bar's popup this frame (one was open as the
/// frame began, `popup_was_open`, and none is now) was the popup's, not the box's to cancel or
/// commit it (the editor only sees that no popup is open).
pub(super) fn after_bars(
    ctx: &egui::Context,
    editor: Option<&mut chembuider_rs::ChemStructEditor>,
    format: Option<egui::Rect>,
    popup_was_open: bool,
) {
    if let (Some(editor), Some(format)) = (editor, format)
        && editor.text_edit.is_some()
    {
        editor.keep_text_edit_open_over(format);
    }
    if popup_was_open && !egui::Popup::is_any_open(ctx) {
        ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
            i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
        });
    }
}

/// Before the central view: an Escape pressed while a popup had the keyboard (one was open as
/// the frame began, `popup_was_open`) is the popup's, to close it, not the view's to clear its
/// selection with. A popup the view draws itself (the canvas's or the 3D view's right-click
/// menu) would only see the key after the view, so it is closed here; one drawn earlier (a
/// menu, a list in a bar or a panel) has closed already.
pub(super) fn escape_for_popups(ctx: &egui::Context, popup_was_open: bool) {
    if popup_was_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        egui::Popup::close_all(ctx);
    }
}

/// The analysis panel, labelled in Japanese like the rest of the window.
/// The canvas of the active document, with a menu on right-click: ChemDraw's bond menu on a
/// bond, 3D化 for the molecule clicked on (or the selected ones, or the whole drawing), and the
/// 書式 menu's items.
pub(super) fn editor_canvas(
    ui: &mut egui::Ui,
    doc: &mut Document,
    context_atom: &mut Option<u32>,
    appearance: &mut ui::appearance::Appearance,
    out: &mut Vec<Command>,
) {
    let response = doc.show(ui).response;
    if doc.take_paste_request() {
        out.push(Command::Paste);
    }
    if doc.take_mechanism_request() {
        out.push(Command::ApplyMechanism);
    }
    match doc.take_clipboard_request() {
        Some(crate::ole::Clip::Copy) => out.push(Command::Copy),
        Some(crate::ole::Clip::Cut) => out.push(Command::Cut),
        None => {}
    }
    let editor = &mut doc.editor;
    if editor.take_clicked_layout().is_some() {
        out.push(Command::LayoutTab);
    }
    // The eyedropper takes the canvas's clicks while a colour is being picked.
    ui::eyedropper::canvas(ui, response.rect, editor, appearance, out);
    // The pointer is over the menu while it is open, so the atom under it is taken now, the
    // way the editor keeps the bond (see `context_bond`).
    let clicked_at = egui::Id::unique("canvas_clicked_at");
    if response.secondary_clicked() {
        *context_atom = response
            .interact_pointer_pos()
            .and_then(|pos| editor.hit_test_atom(pos, response.rect.center()));
        let at = response
            .interact_pointer_pos()
            .map(|pos| editor.screen_to_mol(pos, response.rect.center()));
        ui.data_mut(|d| d.insert_temp(clicked_at, at));
    }
    if let Some(tip) = editor
        .hovered_atom
        .and_then(|a| crate::compound::tip(editor, a))
        .or_else(|| crate::compound::text_tip(editor, editor.hovered_object?))
        && !egui::Popup::is_any_open(ui.ctx())
    {
        response.clone().on_hover_text_at_pointer(tip);
    }
    // The choice is applied after the menu closure lets go of the editor.
    let mut chosen = None;
    let mut make_3d = None;
    let menu = response.context_menu(|ui| {
        let bond = editor
            .context_bond()
            .and_then(|id| editor.molecule.bond_by_id(id));
        match bond {
            Some(bond) => chosen = bond_menu(ui, bond, true),
            None => {
                ui.weak(t!("app.canvas.bond_hint"));
            }
        }
        ui.separator();
        let clicked = context_atom.or(bond.map(|b| b.begin));
        let target = three_d::part::target(
            &editor.molecule,
            editor.selected_atoms.iter().copied(),
            clicked,
        );
        if ui
            .add_enabled(target.is_some(), Button::new(t!("app.canvas.make_3d")))
            .on_hover_text(make_3d_tip(editor, clicked))
            .on_disabled_hover_text(t!("app.canvas.drawing_empty"))
            .clicked()
        {
            make_3d = target;
            ui.close();
        }
        ui.separator();
        let at = ui
            .data(|d| d.get_temp::<Option<[f32; 2]>>(clicked_at))
            .flatten();
        crate::ui::compound_items::Items::of(editor, clicked, at).show(ui, out);
        ui.separator();
        ui::layout_panel::context_items(ui, editor, out);
        ui.separator();
        ui::menu::on_arrow_items(ui, editor.can_add_layout(), editor.is_on_arrow(), out);
        ui.separator();
        let selection = ui::appearance::Selection::of(editor);
        ui::appearance::items(ui, appearance, Some(selection), out);
    });
    if menu.is_none() {
        editor.clear_context_bond();
        *context_atom = None;
    }
    if let (Some(action), Some(id)) = (chosen, editor.context_bond()) {
        editor.apply_bond_menu(id, action);
    }
    if let Some(scope) = make_3d {
        out.push(Command::Make3d(scope));
    }
}

/// What 3D化 in the canvas's menu turns into a model, for its tooltip.
pub(super) fn make_3d_tip(
    editor: &chembuider_rs::ChemStructEditor,
    clicked: Option<u32>,
) -> &'static str {
    let exists = |id: &u32| editor.molecule.atom_by_id(*id).is_some();
    if editor.selected_atoms.iter().any(exists) {
        t!("app.canvas.make_3d_selection_tip")
    } else if clicked.as_ref().is_some_and(exists) {
        t!("app.canvas.make_3d_molecule_tip")
    } else {
        t!("app.canvas.make_3d_drawing_tip")
    }
}

/// Shown when every document is closed.
pub(super) fn welcome(ui: &mut egui::Ui, out: &mut Vec<Command>) {
    ui.centered_and_justified(|ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() / 3.0);
            ui.heading(crate::APP_NAME);
            ui.add_space(12.0);
            if ui.add(Button::new(t!("app.welcome.new"))).clicked() {
                out.push(Command::New);
            }
            if ui.add(Button::new(t!("app.welcome.open"))).clicked() {
                out.push(Command::Open);
            }
            ui.add_space(8.0);
            ui.weak(t!("app.welcome.drop_hint"));
        });
    });
}

impl OpenDrawApp {
    /// The expanded right panel of the active document in the current view: its title, then
    /// what the view keeps in sight, its tabs, the tab's contents (scrolling) and a footer if
    /// it has one, laid out alike in every view (see [`ui::panel`]). Returns `true` when its
    /// collapse button was clicked.
    pub(super) fn right_panel(&mut self, ui: &mut egui::Ui, commands: &mut Vec<Command>) -> bool {
        let view = self.view;
        let Some(doc) = self.docs.get_mut(self.active) else {
            return false;
        };
        let mut message = None;
        let collapse = ui::panel::expanded(ui, ui::panel::title(view), |ui| match view {
            ViewMode::Assembly => {
                let mut display = self.view3d.display();
                message = ui::assembly::panel(
                    ui,
                    Some(doc),
                    &mut self.assembly_view,
                    &mut display,
                    &mut self.searches.scan,
                    commands,
                );
                self.view3d.set_display(display);
            }
            ViewMode::ThreeD => {
                message = ui::view3d::edit_panel(
                    ui,
                    Some(doc),
                    &mut self.view3d,
                    &mut self.searches,
                    commands,
                );
                self.devices = crate::compute::devices();
            }
            ViewMode::TwoD => {
                ui::properties::tabs(ui, &mut self.properties_tab);
                let tab = self.properties_tab;
                ui::panel::scroll(ui, tab, |ui| match tab {
                    // Of the selection only: nothing is analysed without one.
                    ui::properties::Tab::Analysis => ui::properties::analysis(
                        ui,
                        &mut self.analysis,
                        &doc.editor.molecule,
                        &doc.editor.selected_atoms,
                        &self.config,
                        &mut self.online_lookup,
                    ),
                    ui::properties::Tab::Design => {
                        ui::design_panel::panel(ui, &doc.editor, &mut self.appearance, commands);
                    }
                    ui::properties::Tab::Layout => {
                        ui::layout_panel::panel(ui, &doc.editor, commands);
                    }
                });
            }
        });
        if let Some(message) = message {
            self.status = message;
        }
        collapse
    }

    /// Show the search `tab` in the right panel, expanding it: the 3D panel's tab, or the
    /// assembly panel's スキャン tab when the scan is asked for in the assembly view (where it
    /// scans the design).
    pub(super) fn open_search(&mut self, tab: ui::view3d::Tab3d) {
        if tab == ui::view3d::Tab3d::Scan && self.view.is_assembly() {
            self.assembly_view.tab = ui::assembly::PanelTab::Scan;
        } else {
            self.view = ViewMode::ThreeD;
            self.view3d.tab = tab;
        }
        self.show_properties = true;
    }

    /// Whether the right panel shows one of the searches, which needs it wider.
    pub(super) fn wide_panel(&self) -> bool {
        match self.view {
            ViewMode::ThreeD => {
                let has_model = self
                    .docs
                    .get(self.active)
                    .is_some_and(|d| d.three_d.shown_model().is_some());
                self.view3d.tab.shown(has_model).is_search()
            }
            ViewMode::Assembly => self.assembly_view.tab == ui::assembly::PanelTab::Scan,
            ViewMode::TwoD => false,
        }
    }
}

impl eframe::App for OpenDrawApp {
    /// Called by eframe on a timer and at shutdown (needs the `persistence` feature).
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, self);
    }

    /// egui is only told of the focus when it changes, and misses the window getting it as it
    /// opens: until another window was switched to and back, the app would run as if it had none,
    /// and Ctrl+V (which asks for it) would do nothing. The window itself knows.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if raw.viewport().focused == Some(true) {
            raw.focused = true;
        }
    }

    /// The last thing the app does: the installer needs it gone.
    fn on_exit(&mut self) {
        crate::compute::gpu::closing();
        crate::ole::closing();
        self.finish_recovery();
        self.update.cancel();
        if self.quit_confirmed
            && let Some((prepared, release_page)) = self.update.take_for_exit()
            && let Err(error) = prepared.apply(&release_page)
        {
            report_failed_install(&error);
            update::open_page(&release_page);
        }
    }

    /// Runs every frame, also while the window is hidden: the OLE server's messages.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.cumulative_frame_nr() > 0 {
            crate::recovery::crash::note_window();
        }
        self.poll_ole(ctx);
        self.open_handed_over(crate::opened::take(), ctx);
        self.autosave_tick(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // Cloning a Context is cheap (it is an Arc) and frees up `ui` for the panels below.
        let ctx = ui.ctx().clone();
        self.render_state = frame.wgpu_render_state().cloned();
        // The window must not grow past what the GPU can draw (see `window_size`).
        #[cfg(windows)]
        if let Some(render_state) = &self.render_state {
            super::window_size::limit(frame, render_state.device.limits().max_texture_dimension_2d);
        }
        // Remember the UI scale the user set with Ctrl + / Ctrl - for the next launch. (Read
        // here, inside a pass: before the first one it is still what egui itself remembered.)
        self.ui_zoom = ctx.zoom_factor();
        let mut commands = Vec::new();

        crate::i18n::keys::set_os(ctx.os());
        let lang = crate::i18n::language();
        if self.fonts_for != Some(lang) {
            crate::i18n::fonts::install(&ctx, lang);
            self.fonts_for = Some(lang);
        }
        ui::app_keys::take_app_keys(&ctx, self.view, &mut commands);
        self.format_shortcuts(&ctx, &mut commands);
        // Ctrl+C (and Ctrl+X) in the 3D and assembly views copies the view, as Edit > Copy
        // does (the drawing's canvas takes its own).
        if !self.view.is_drawing()
            && !self.docs.is_empty()
            && crate::ole::take_view_copy_shortcut(&ctx)
        {
            commands.push(Command::Copy);
        }
        ctx.input(|i| {
            for file in &i.raw.dropped_files {
                commands.push(Command::OpenPath(file.path().to_owned()));
            }
        });
        if ctx.input(|i| i.viewport().close_requested()) {
            // Embedded objects are written back into their documents rather than asked about.
            self.close_all_embedded();
        }
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quit_confirmed
            && self.docs.iter().any(Document::has_unsaved_work)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending_close = Some(PendingClose::Quit);
        }

        self.poll_3d(&ctx);
        ui::scan::poll(&ctx, &mut self.docs);
        ui::conformer::poll(&ctx, &mut self.docs);
        ui::dimer::poll(&ctx, &mut self.docs);
        self.poll_softcore(&ctx);
        self.poll_push(&ctx);
        // A gesture on the assembly (dragging a value) is one undo step, closed on release.
        if !ctx.input(|i| i.pointer.any_down())
            && let Some(doc) = self.docs.get_mut(self.active)
        {
            doc.assembly.settle();
        }
        // The assembly takes in the changes of the 3D model it was made from when it is shown.
        if self.view.is_assembly() {
            self.follow_3d_model(&ctx);
        }
        // Escape gives up picking a colour from the canvas before a popover or the drawing
        // sees it.
        self.appearance.begin_frame(&ctx);
        // Whether a popup (a menu, a toolbar list) had the keyboard as the frame began.
        let popup_was_open = egui::Popup::is_any_open(&ctx);
        // The menu bar and the toolbar edit the 書式 colours and the text format controls while
        // `state` holds on to the app.
        let mut appearance = std::mem::take(&mut self.appearance);
        let mut text_format = std::mem::take(&mut self.text_format);
        let state = self.menu_state();
        let visuals = ui.visuals().clone();
        let dark = visuals.dark_mode;
        // Bars as in the design: the menu and status bars on the lightest surface, the toolbar
        // and side panels on the panel colour, each separated by a hairline.
        let bar = |fill: egui::Color32, x: i8, y: i8| {
            egui::Frame::new()
                .fill(fill)
                .inner_margin(egui::Margin::symmetric(x, y))
                .stroke(visuals.widgets.noninteractive.bg_stroke)
        };
        let surface = if dark {
            visuals.panel_fill
        } else {
            egui::Color32::WHITE
        };
        egui::Panel::top("menu_bar")
            .frame(bar(surface, 8, 2))
            .show(ui, |ui| {
                ui::menu::menu_bar(ui, &state, &mut appearance, &mut commands)
            });
        let format = egui::Panel::top("toolbar")
            .frame(bar(visuals.panel_fill, 10, 6))
            .show(ui, |ui| {
                ui::menu::toolbar(ui, &state, &mut text_format, &mut appearance, &mut commands)
            })
            .inner;
        self.appearance = appearance;
        self.text_format = text_format;
        after_bars(
            &ctx,
            self.docs.get_mut(self.active).map(|d| &mut d.editor),
            format,
            popup_was_open,
        );
        egui::Panel::bottom("status_bar")
            .frame(bar(surface, 12, 4))
            .show(ui, |ui| {
                ui::status::status_bar(ui, self.docs.get(self.active), &self.status)
            });

        let view = self.view;
        if let Some(doc) = self.docs.get_mut(self.active) {
            // The drawing tools only act on the canvas, which the other views replace.
            if view.is_drawing() {
                egui::Panel::left("palette")
                    .frame(bar(visuals.panel_fill, 0, 0).inner_margin(ui::palette::PALETTE_MARGIN))
                    .resizable(false)
                    .exact_size(ui::palette::PALETTE_WIDTH)
                    .show(ui, |ui| {
                        ui::palette::palette(
                            ui,
                            &mut doc.editor,
                            &mut doc.canvas_tools,
                            &mut self.custom_element,
                            &mut commands,
                        )
                    });
            }
        }
        if self.docs.get(self.active).is_some() {
            // The right panel follows the view: the drawing's, 3D 編集 of the model, or the
            // 集合体 panel, each laid out alike (see `ui::panel`).
            let title = ui::panel::title(view);
            if self.show_properties {
                // A search's plots and lists need more room than the other tabs.
                let sizes = if self.wide_panel() {
                    ui::panel::WIDE_SIZES
                } else {
                    ui::panel::SIZES
                };
                egui::Panel::right("properties")
                    .frame(bar(visuals.panel_fill, 14, 12))
                    .resizable(true)
                    .default_size(280.0)
                    .size_range(sizes)
                    .show(ui, |ui| {
                        if self.right_panel(ui, &mut commands) {
                            commands.push(Command::ToggleProperties);
                        }
                    });
            } else {
                // Collapsed: a narrow strip that expands the panel back to its last width.
                egui::Panel::right("properties_collapsed")
                    .frame(bar(visuals.panel_fill, 4, 10))
                    .resizable(false)
                    .exact_size(ui::panel::COLLAPSED_WIDTH)
                    .show(ui, |ui| {
                        if ui::panel::collapsed(ui, title) {
                            commands.push(Command::ToggleProperties);
                        }
                    });
            }
        }
        if !self.docs.is_empty() {
            egui::Panel::top("tabs")
                .frame(
                    bar(theme::canvas_back(dark), 10, 0).inner_margin(egui::Margin {
                        left: 10,
                        right: 10,
                        top: 6,
                        bottom: 0,
                    }),
                )
                .show(ui, |ui| {
                    ui::tabs::tab_strip(ui, &self.docs, self.active, &mut commands)
                });
        }
        escape_for_popups(&ctx, popup_was_open);
        let title = self.active_doc().map(Document::title).unwrap_or_default();
        let render_state = frame.wgpu_render_state();
        if view.is_3d() {
            self.prefer_document_camera();
        }
        // The central area shows one view: the drawing, or the 3D model or the assembly (on
        // its look's background or the one the user picked for it, in both themes).
        let central = if !view.is_drawing() && !self.docs.is_empty() {
            egui::Frame::new().fill(ui::background::color(self.viewer_background()))
        } else {
            egui::Frame::new()
                .fill(theme::canvas_back(dark))
                .inner_margin(egui::Margin::same(18))
        };
        egui::CentralPanel::default().frame(central).show(ui, |ui| {
            match self.docs.get_mut(self.active) {
                Some(doc) if view.is_3d() => ui::view3d::viewer_area(
                    ui,
                    &title,
                    Some(doc),
                    &mut self.view3d,
                    render_state,
                    &mut commands,
                ),
                Some(doc) if view.is_assembly() => ui::assembly::viewer_area(
                    ui,
                    &title,
                    Some(doc),
                    &mut self.assembly_view,
                    &self.view3d.display(),
                    render_state,
                ),
                Some(doc) => {
                    doc.suggest_mechanism = self.suggest_mechanism;
                    doc.editor.straighten = self.straighten;
                    doc.editor.arrow_gap = self.arrow_gap;
                    editor_canvas(
                        ui,
                        doc,
                        &mut self.context_atom,
                        &mut self.appearance,
                        &mut commands,
                    )
                }
                None => welcome(ui, &mut commands),
            }
        });
        self.track_3d_look();

        // `x` leaves a label that stands for no structure, or not with its bonds or charge; say so.
        if let Some(doc) = self.docs.get_mut(self.active) {
            doc.editor.unexpanded_label = None;
            let left = std::mem::take(&mut doc.editor.unexpanded_labels);
            if let Some(message) = fragments::unexpanded_message(&left) {
                self.tell_of_labels(message);
            }
        }
        for command in commands {
            self.run(&ctx, command);
        }
        // What became of a label, or why it was left as it is.
        if let Some(doc) = self.docs.get_mut(self.active)
            && !doc.editor.compound_notices.is_empty()
        {
            let notices = std::mem::take(&mut doc.editor.compound_notices);
            let mut told: Vec<String> = notices.iter().map(crate::compound::message).collect();
            told.dedup();
            self.tell_of_labels(told.join(" "));
        } else if let Some((active, mark, told)) = &self.told_of_labels {
            // It is over with the next thing that is done, be that an undo.
            let same = |doc: &Document| doc.editor.change_mark() == *mark;
            if *active != self.active || !self.docs.get(self.active).is_some_and(same) {
                if self.status == *told {
                    self.status.clear();
                }
                self.told_of_labels = None;
            }
        }
        // After the commands: one may have just switched to the 3D view, or opened a document
        // in it.
        self.regenerate_shown_3d(&ctx);
        // The active document remembers the view it is shown in, for when it is saved later
        // as a package (from another tab, or on quitting).
        self.note_view(self.active);
        // After the commands: one may have just asked for the picture of the view drawn above.
        let shown = (!view.is_drawing() && self.docs.get(self.active).is_some()).then_some(view);
        self.write_view_image(shown, frame.wgpu_render_state());
        match &self.pending_image {
            // Its view is switched to, and drawn in the next frame.
            Some((view, _)) if *view == self.view && self.view_has_content() => {
                ctx.request_repaint();
            }
            _ => self.pending_image = None,
        }
        self.unsaved_changes_dialog(&ctx);
        self.about_window(&ctx);
        self.recovery_dialog(&ctx);
        self.fragment_window(&ctx);
        // The work lost last time comes first: the update's prompt waits for that answer.
        if !self.show_recovery {
            self.update_update(&ctx);
        }
        self.update_window_title(&ctx);
        ui_zoom_keys(&ctx);
    }
}
