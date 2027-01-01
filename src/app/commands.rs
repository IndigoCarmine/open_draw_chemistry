//! Carrying out the commands the panels, the menus and the keys give.

use super::OpenDrawApp;
use super::zoom::set_ui_zoom;
use crate::assembly::Component;
use crate::export::Subject;
use crate::softcore;
use crate::three_d;
use crate::ui::{self, Command, ViewMode};

impl OpenDrawApp {
    pub(super) fn run(&mut self, ctx: &egui::Context, command: Command) {
        // The drawing's own commands do not reach a hidden drawing from the other views (a menu
        // item or a toolbar button of the drawing's that is still on screen).
        if !self.view.applies(&command) {
            return;
        }
        #[cfg(test)]
        super::eguitest_trial::coverage::ran(&command);
        // Anything but formatting ends an open text box the way a click elsewhere on the canvas
        // does, keeping what was typed: saving or closing includes it, and undo takes back
        // exactly that text (redo brings it back) rather than dropping it and an earlier step.
        // A press on the toolbar outside its format section has already committed it.
        let formats = matches!(
            command,
            Command::TextFormat(_)
                | Command::InsertLabel(_)
                | Command::FillRing(_)
                | Command::ClearRingFill
                | Command::LineColor(_)
                | Command::LineWidth(_)
                | Command::TextColor(_)
                | Command::Shadow(_)
                | Command::ApplyDesign(_)
                | Command::ApplyLineStyle(_)
                | Command::ApplyColorStyle(_)
                | Command::Design(_)
                | Command::Live(..)
        );
        if !formats && let Some(doc) = self.docs.get_mut(self.active) {
            doc.editor.commit_text_edit();
        }
        // A push gives way to anything else that changes the 3D model: what it has moved stays
        // as one undoable step, which undo then takes back.
        let replaces_model = matches!(
            command,
            Command::Generate3d
                | Command::Make3d(_)
                | Command::Optimize3d
                | Command::SoftCore3d
                | Command::StopPush
        ) || (self.view.is_3d()
            && matches!(command, Command::Undo | Command::Redo));
        if replaces_model
            && let Some(doc) = self.docs.get_mut(self.active)
            && let Some(message) = doc.finish_push()
        {
            self.status = message;
        }
        match command {
            Command::New => self.new_document(),
            Command::Open => self.open_dialog(),
            Command::OpenPath(path) => self.open_path(&path),
            Command::Save => {
                if !self.docs.is_empty() {
                    self.save_doc(self.active);
                }
            }
            Command::SaveAs => {
                if !self.docs.is_empty() {
                    self.save_doc_as(self.active);
                }
            }
            Command::Export(subject) => self.export(subject),
            Command::ExportShown => self.export(Subject::shown_in(self.view)),
            Command::SaveImage => self.export_picture(),
            Command::CloseTab(index) => self.close_tab(index),
            Command::CloseActive => self.close_tab(self.active),
            Command::SelectTab(index) => {
                if index < self.docs.len() {
                    self.active = index;
                }
            }
            Command::Quit => self.request_quit(ctx),
            Command::ToggleProperties => self.show_properties = !self.show_properties,
            Command::ToggleUpdateCheck => self.check_updates = !self.check_updates,
            Command::ToggleOnlineLookup => {
                self.online_lookup = Some(self.online_lookup != Some(true));
            }
            Command::UiZoom(change) => set_ui_zoom(ctx, change),
            Command::SetView(view) => self.view = view,
            Command::SetLanguage(lang) => {
                self.language = Some(lang);
                self.apply_language(lang);
            }
            Command::About => self.show_about = true,
            Command::Generate3d => {
                if let Some(doc) = self.docs.get_mut(self.active) {
                    doc.three_d.generate(&doc.editor.molecule, &self.config);
                    if let (three_d::JobState::Running(_), Some(note)) = (
                        &doc.three_d.state,
                        three_d::molfile::polymer_note(&doc.editor.molecule),
                    ) {
                        self.status = note.to_owned();
                    }
                    self.view = ViewMode::ThreeD;
                }
            }
            Command::Make3d(scope) => self.make_3d(scope),
            Command::Segments(action) => {
                if let Some(doc) = self.docs.get_mut(self.active)
                    && let Some(message) =
                        doc.three_d
                            .act_on_segments(action, &doc.editor.molecule, &self.config)
                {
                    self.status = message;
                }
            }
            Command::ConformationTo2d => self.conformation_to_2d(),
            Command::Optimize3d => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.three_d.optimize();
                }
            }
            Command::Cancel3d => {
                if let Some(doc) = self.docs.get_mut(self.active)
                    && doc.three_d.cancel(&doc.editor.molecule)
                {
                    self.status = t!("three_d.job.cancelled").to_owned();
                }
            }
            Command::Copy3d => self.copy_3d(ctx),
            // In the 3D and assembly views, Copy (Edit > Copy, Ctrl+C) copies the view shown.
            Command::Copy if self.view.is_3d() => self.copy_3d(ctx),
            Command::Copy if self.view.is_assembly() => self.copy_assembly(ctx),
            Command::SoftCore3d => self.start_softcore(softcore::Target::Model),
            Command::StartPush => self.start_push(),
            // Done above.
            Command::StopPush => {}
            Command::SoftCoreAssembly => self.start_softcore(softcore::Target::Assembly),
            Command::CancelSoftCore => {
                if let Some(run) = self.active_doc_mut().and_then(|d| d.softcore.as_mut()) {
                    run.cancel();
                }
            }
            Command::SetForceField(ff) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.three_d.force_field = ff;
                }
            }
            Command::SetSolvation(solvation) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.three_d.solvation = solvation;
                }
            }
            Command::ManageFragments => {
                // Pick up files added to the folder by hand since the last look.
                self.reload_fragments();
                self.fragment_manager.open = true;
            }
            Command::ArrowTool(kind) => {
                if let Some(doc) = self.active_doc_mut() {
                    crate::ui::palette::select_arrow_tool(&mut doc.editor, kind);
                }
            }
            Command::TextTool => {
                if let Some(doc) = self.active_doc_mut()
                    && !doc.editor.edit_conditions_from_menu()
                {
                    crate::ui::palette::select_text_tool(&mut doc.editor);
                }
            }
            // The palette shows it, beside its 周期表… button, from the next frame on.
            Command::PeriodicTable => {
                egui::Popup::open_id(ctx, crate::ui::palette::periodic_table_popup());
            }
            Command::CurlyTool(kind) => {
                if let Some(doc) = self.active_doc_mut() {
                    crate::ui::palette::select_curly_tool(&mut doc.editor, kind);
                }
            }
            Command::ShapeTool(kind) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.canvas_tools.select(&mut doc.editor, None);
                    doc.editor.set_tool(chembuider_rs::Tool::Shape(kind));
                    self.status = ui::page_objects::drawing_hint(kind).to_owned();
                }
            }
            Command::Objects(change) => {
                if let Some(doc) = self.active_doc_mut() {
                    self.status = ui::page_objects::run(&mut doc.editor, change).to_owned();
                }
            }
            Command::ResetCurlyArrows => {
                let reset = self
                    .active_doc_mut()
                    .is_some_and(|doc| doc.editor.reset_selected_curly_shapes());
                if !reset {
                    self.status = t!("app.status.no_shaped_curly_arrow").to_string();
                }
            }
            Command::FlipCurlyArrows => {
                let flipped = self
                    .active_doc_mut()
                    .is_some_and(|doc| doc.editor.flip_selected_curly_arrows());
                if !flipped {
                    self.status = t!("app.status.no_curly_arrow_selected").to_string();
                }
            }
            Command::Straighten(way) => self.straighten = way,
            Command::ToggleMechanism => self.suggest_mechanism = !self.suggest_mechanism,
            Command::ApplyMechanism => {
                if let Some(doc) = self.active_doc_mut() {
                    self.status = match doc.mechanism.apply(&mut doc.editor) {
                        Ok(n) => tn!("mechanism.applied", n),
                        Err(why) => ui::mechanism_preview::refusal_text(why).to_owned(),
                    };
                }
            }
            Command::Rotate3dTool => {
                if let Some(doc) = self.active_doc_mut() {
                    crate::ui::palette::select_rotate_3d_tool(&mut doc.editor);
                }
            }
            Command::CopyIupacName | Command::InsertIupacName => {
                let config = &self.config;
                let Some(doc) = self.docs.get_mut(self.active) else {
                    return;
                };
                self.status = if command == Command::CopyIupacName {
                    crate::iupac::name(&doc.editor, config).map(|name| {
                        ctx.copy_text(name.clone());
                        t!("app.status.iupac_copied", name = name)
                    })
                } else {
                    crate::iupac::insert_name(&mut doc.editor, config)
                        .map(|name| t!("app.status.iupac_inserted", name = name))
                }
                .unwrap_or_else(|message| message);
            }
            Command::CreateAssembly => self.create_assembly(),
            Command::AssemblyAddFile => self.assembly_add_file(),
            Command::AssemblyOpen => self.import_assembly(),
            Command::Undo | Command::Redo if self.view.is_assembly() => {
                let Some(doc) = self.active_doc_mut() else {
                    return;
                };
                let redo = command == Command::Redo;
                let done = if redo {
                    doc.assembly.redo()
                } else {
                    doc.assembly.undo()
                };
                self.status = match (done, redo) {
                    (true, false) => t!("app.status.assembly_undone"),
                    (true, true) => t!("app.status.assembly_redone"),
                    (false, false) => t!("app.status.nothing_to_undo"),
                    (false, true) => t!("app.status.nothing_to_redo"),
                }
                .to_owned();
            }
            // In the 3D view, undo and redo act on the model's hand edits, as Ctrl+Z there does.
            Command::Undo | Command::Redo if self.view.is_3d() => {
                let Some((model, edit3d)) = self
                    .docs
                    .get_mut(self.active)
                    .and_then(|d| d.three_d.model_and_edit())
                else {
                    return;
                };
                let report = ui::view3d::history(model, edit3d, command == Command::Redo);
                self.status = report;
            }
            // 全体表示 in the 3D and assembly views frames the whole model.
            Command::FitView if !self.view.is_drawing() => match self.view {
                ViewMode::Assembly => self.assembly_view.fit_view(),
                _ => self.view3d.fit_view(),
            },
            // The 3D and the assembly views share these, from either view.
            Command::SetStyle3d(style) => self.view3d.style = style,
            Command::SetLook3d(look) => self.view3d.look = look,
            Command::SetOutline(on) => self.view3d.outlines.set(self.view3d.look.kind, on),
            Command::SetBackground3d(rgb) => self.view3d.background = rgb,
            Command::OpenScan => self.open_search(ui::view3d::Tab3d::Scan),
            Command::OpenConformers => self.open_search(ui::view3d::Tab3d::Conformers),
            Command::ArrangeScheme => {
                if let Some(doc) = self.active_doc_mut() {
                    self.status = match crate::scheme::arrange(&mut doc.editor) {
                        Ok(n) => {
                            // As for the table alone, and all of it in sight.
                            doc.canvas_tools.select(&mut doc.editor, None);
                            doc.editor.set_tool(chembuider_rs::Tool::Select);
                            doc.editor.request_fit();
                            t!("scheme.arranged", n = n)
                        }
                        Err(refused) => refused.message().to_owned(),
                    };
                }
            }
            Command::AlignReactions => {
                if let Some(doc) = self.active_doc_mut() {
                    self.status = match doc.editor.align_reactions() {
                        None => t!("scheme.align_no_reaction").to_owned(),
                        // No turn makes a mirror image the same, so they are not alike.
                        Some(laid) if laid.unlike > 0 && laid.alike == 0 => {
                            t!("scheme.align_unlike", n = laid.unlike)
                        }
                        Some(laid) if laid.unlike > 0 => t!(
                            "scheme.aligned_but_unlike",
                            n = laid.alike,
                            unlike = laid.unlike
                        ),
                        Some(laid) if laid.alike == 0 => t!("scheme.align_too_little").to_owned(),
                        Some(laid) if !laid.changed => t!("scheme.align_already").to_owned(),
                        Some(laid) => t!("scheme.aligned", n = laid.alike),
                    };
                }
            }
            Command::NameStructure(atom) => {
                if let Some(doc) = self.docs.get_mut(self.active) {
                    doc.editor.name_structure(atom);
                }
            }
            Command::PlaceLabel(id, at) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.editor.place_label(id, at);
                }
            }
            Command::InsertLabel(id) => {
                if let Some(doc) = self.docs.get_mut(self.active) {
                    doc.editor.insert_label(id);
                }
            }
            Command::LabelToStructure(atom) => {
                if let Some(doc) = self.active_doc_mut() {
                    let labels = doc.editor.labels_meant(atom);
                    doc.editor.labels_to_structures(&labels);
                }
            }
            Command::PlaceOnArrow(side) => {
                use chembuider_rs::widget::on_arrow::NotPlaced;
                if let Some(doc) = self.docs.get_mut(self.active) {
                    doc.editor.arrow_gap = self.arrow_gap;
                    self.status = match doc.editor.place_on_arrow(side) {
                        Ok(_) => t!("scheme.placed"),
                        Err(NotPlaced::Nothing) => t!("scheme.place_nothing"),
                        Err(NotPlaced::NoArrow) => t!("scheme.place_no_arrow"),
                    }
                    .to_owned();
                }
            }
            Command::TakeOffArrow => {
                if let Some(doc) = self.active_doc_mut()
                    && doc.editor.take_off_arrow()
                {
                    self.status = t!("scheme.taken_off").to_owned();
                }
            }
            Command::ArrowGap(points) => {
                self.arrow_gap = points;
                if let Some(doc) = self.active_doc_mut() {
                    doc.editor.set_arrow_gap(points);
                }
            }
            Command::InsertReactionTable => {
                if let Some(doc) = self.active_doc_mut() {
                    // They leave the Select tool on, to edit what they put in with a double-click.
                    doc.canvas_tools.select(&mut doc.editor, None);
                    self.status = crate::ui::palette::insert_reaction_table(&mut doc.editor);
                }
            }
            Command::RotateSelection => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.editor.open_rotate_input();
                }
            }
            Command::FlipSelection => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.editor.flip_selection();
                }
            }
            Command::AddLayout(kind) => {
                if let Some(doc) = self.active_doc_mut() {
                    let added = doc.editor.add_layout(kind).is_some();
                    self.status = ui::layout_panel::added_message(kind, added);
                    if added {
                        self.properties_tab = ui::properties::Tab::Layout;
                    }
                }
            }
            Command::ReleaseLayout(id) => {
                if let Some(doc) = self.active_doc_mut()
                    && doc.editor.remove_layout(id)
                {
                    self.status = t!("layout_panel.status.released").to_owned();
                }
            }
            Command::LayoutTab => self.properties_tab = ui::properties::Tab::Layout,
            Command::Bracket(usage) => {
                if let Some(doc) = self.active_doc_mut() {
                    // They leave the Select tool on, to edit what they put in with a double-click.
                    doc.canvas_tools.select(&mut doc.editor, None);
                    self.status = crate::ui::palette::bracket_selection(&mut doc.editor, usage);
                }
            }
            Command::BracketShape(shape) => {
                if let Some(doc) = self.active_doc_mut() {
                    self.status = crate::ui::palette::bracket_shape(&mut doc.editor, shape);
                }
            }
            Command::FillRing(_)
            | Command::ClearRingFill
            | Command::LineColor(_)
            | Command::LineWidth(_)
            | Command::TextColor(_)
            | Command::Shadow(_)
            | Command::ApplyDesign(_)
            | Command::ApplyLineStyle(_)
            | Command::ApplyColorStyle(_)
            | Command::Design(_)
            | Command::Layout(..) => {
                if let Some(doc) = self.active_doc_mut()
                    && let Some(message) = ui::appearance::run(&mut doc.editor, &command)
                {
                    self.status = message.to_owned();
                }
            }
            Command::Live(gesture, command) => {
                if let Command::ArrowGap(points) = *command {
                    self.arrow_gap = points;
                }
                if let Some(doc) = self.docs.get_mut(self.active)
                    && let Some(message) =
                        ui::live::run(&mut doc.editor, &mut self.live_step, gesture, &command)
                {
                    self.status = message.to_owned();
                }
            }
            Command::TextFormat(change) => {
                if let Some(doc) = self.docs.get_mut(self.active) {
                    ui::text_format::apply(&mut doc.editor, &mut self.text_format, change);
                }
            }
            Command::Undo
            | Command::Redo
            | Command::Copy
            | Command::Cut
            | Command::Paste
            | Command::FitView
            | Command::ToggleCleanup => {
                let Some(doc) = self.active_doc_mut() else {
                    return;
                };
                if matches!(command, Command::Paste) && doc.paste_into_empty() {
                    self.status = t!("app.status.pasted").to_owned();
                    return;
                }
                let original = matches!(command, Command::Copy)
                    .then(|| doc.original().map(<[u8]>::to_vec))
                    .flatten();
                let pasted_text = matches!(command, Command::Paste)
                    .then(|| doc.take_pasted_text())
                    .flatten();
                let editor = &mut doc.editor;
                // A message of the paste's own: what it read, or why it could not.
                let mut of_paste = None;
                let message = match command {
                    Command::Undo => (!editor.undo()).then_some(t!("app.status.nothing_to_undo")),
                    Command::Redo => (!editor.redo()).then_some(t!("app.status.nothing_to_redo")),
                    Command::Copy => Some(if crate::ole::copy(editor, original.as_deref(), ctx) {
                        crate::ole::copied_message()
                    } else {
                        t!("app.status.nothing_to_copy")
                    }),
                    // The selection copied, then deleted (one undo step); nothing is cut without
                    // a selection.
                    Command::Cut => Some(if crate::canvas::nothing_selected(editor) {
                        t!("app.status.nothing_to_cut")
                    } else if crate::ole::copy(editor, original.as_deref(), ctx) {
                        editor.delete_copied();
                        t!("app.status.cut")
                    } else {
                        t!("app.status.nothing_to_copy")
                    }),
                    Command::Paste => {
                        match crate::ole::paste(editor, pasted_text) {
                            Ok(Some(pasted)) => of_paste = Some(pasted.message()),
                            Ok(None) => {}
                            Err(message) => of_paste = Some(message),
                        }
                        Some(t!("app.status.no_structure_on_clipboard"))
                    }
                    Command::FitView => {
                        editor.request_fit();
                        doc.fit_asked = true;
                        None
                    }
                    Command::ToggleCleanup => {
                        editor.toggle_cleanup();
                        None
                    }
                    _ => unreachable!("handled above"),
                };
                if let Some(message) = of_paste.or(message.map(str::to_owned)) {
                    self.status = message;
                }
            }
        }
    }

    /// 3D化: start generating the model of the molecules holding `scope`'s atoms (the whole
    /// drawing for `None`) and switch to the 3D view, which shows it once it is ready.
    pub(super) fn make_3d(&mut self, scope: Option<Vec<u32>>) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        doc.three_d
            .generate_part(&doc.editor.molecule, scope, &self.config);
        self.status = match &doc.three_d.state {
            three_d::JobState::Failed(message) => message.clone(),
            three_d::JobState::Running(task) => {
                match three_d::molfile::polymer_note(&doc.editor.molecule) {
                    Some(note) => t!(
                        "app.status.running_with_note",
                        label = task.running_label(),
                        note = note
                    ),
                    None => task.running_label().to_owned(),
                }
            }
            _ => String::new(),
        };
        self.view = ViewMode::ThreeD;
    }

    /// 分子集合体を作成: give the active document's assembly its first monomer, the document's
    /// 3D model, and show the assembly view.
    pub(super) fn create_assembly(&mut self) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        self.view = ViewMode::Assembly;
        if !doc.assembly.is_empty() {
            self.status = t!("app.status.assembly_shown").to_owned();
            return;
        }
        let Some(model) = doc.three_d.model() else {
            self.status = t!("app.status.no_model_for_monomer").to_owned();
            return;
        };
        let component = Component::with_segments(
            ui::assembly::model_name(doc),
            model,
            &doc.three_d.edit.segments,
        );
        self.status = tn!(
            "app.status.assembly_created",
            component.atoms.len(),
            name = component.name
        );
        // It follows the model from now on ([`ui::assembly::follow_model`]).
        doc.assembly.edit(|d| d.add_model_component(component));
        doc.follow_3d_model();
    }

    /// 配座を保ったまま2Dへ: the active document's 3D model, as the 3D view shows it, added to
    /// its drawing as a new structure beside the original (one undo step), and the drawing shown
    /// with it selected; or why not, in the status bar.
    pub(super) fn conformation_to_2d(&mut self) {
        let axes = self.view3d.view_axes().unwrap_or_default();
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        match three_d::to_2d::apply(&mut doc.editor, &mut doc.three_d, &axes) {
            Ok(atoms) => {
                self.view = ViewMode::TwoD;
                self.status = t!("three_d.to_2d.done", atoms = atoms);
            }
            Err(why) => self.status = why.to_string(),
        }
    }

    /// Say `what` of the labels in the status bar, until the next thing is done in the drawing.
    pub(super) fn tell_of_labels(&mut self, what: String) {
        if let Some(doc) = self.docs.get(self.active) {
            self.told_of_labels = Some((self.active, doc.editor.change_mark(), what.clone()));
        }
        self.status = what;
    }
}
