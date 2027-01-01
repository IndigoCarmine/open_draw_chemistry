//! What the menus, the toolbar and the shortcuts need to know of the document shown.

use super::OpenDrawApp;
use super::files;
use crate::document::Document;
use crate::export::Subject;
use crate::softcore;
use crate::three_d;
use crate::ui::{self, Command, ViewMode, menu::MenuState};

impl OpenDrawApp {
    /// Whether the view shows something: the drawing of a document, its 3D model, or its
    /// assembly.
    pub(super) fn view_has_content(&self) -> bool {
        self.active_doc().is_some_and(|doc| match self.view {
            ViewMode::TwoD => true,
            ViewMode::ThreeD => doc.three_d.shown_model().is_some(),
            ViewMode::Assembly => !doc.assembly.is_empty(),
        })
    }

    /// Ctrl+B and Ctrl+I in the drawing: what the bold and italic buttons do, for the same
    /// text and labels ([`ui::text_format::shortcut`]).
    pub(super) fn format_shortcuts(&mut self, ctx: &egui::Context, out: &mut Vec<Command>) {
        if self.view.is_drawing()
            && let Some(doc) = self.active_doc()
            && let Some(change) = ui::text_format::shortcut(ctx, &doc.editor)
        {
            out.push(Command::TextFormat(change));
        }
        // Ctrl+L: the label button.
        let press = self
            .active_doc()
            .filter(|_| self.view.is_drawing())
            .and_then(|doc| ui::text_format::label_shortcut(ctx, &doc.editor));
        match press {
            Some(ui::text_format::LabelPress::Change(change)) => {
                out.push(Command::TextFormat(change))
            }
            Some(ui::text_format::LabelPress::List) => {
                if !ui::text_format::open_label_list(ctx) {
                    self.tell_of_labels(t!("text_format.label_needs").to_owned());
                }
            }
            Some(ui::text_format::LabelPress::Not(why)) => self.tell_of_labels(why.to_owned()),
            None => {}
        }
    }

    pub(super) fn menu_state(&self) -> MenuState<'_> {
        let editor = self.active_doc().map(|d| &d.editor);
        let job = self.active_doc().map(|d| &d.three_d);
        // A push moving the model counts as work on it: nothing else may change it meanwhile.
        let running = job.is_some_and(|j| j.is_running())
            || self.active_doc().is_some_and(Document::is_pushing);
        let has_model = job.is_some_and(|j| j.model().is_some());
        // In the assembly view, undo and redo act on the assembly; in the 3D view, on the
        // model's hand edits (not while it is being worked on).
        let (can_undo, can_redo) = match self.active_doc() {
            Some(doc) if self.view.is_assembly() => {
                (doc.assembly.can_undo(), doc.assembly.can_redo())
            }
            Some(doc) if self.view.is_3d() => {
                let edit = &doc.three_d.edit;
                let editable = doc.three_d.model().is_some();
                (editable && edit.can_undo(), editable && edit.can_redo())
            }
            _ => (
                editor.is_some_and(|e| !e.undo_stack.is_empty()),
                editor.is_some_and(|e| !e.redo_stack.is_empty()),
            ),
        };
        // In the 3D view the toolbar's undo and redo name the hand edit they act on.
        let edit3d = job.filter(|_| self.view.is_3d()).map(|j| &j.edit);
        let undo_tip = edit3d
            .and_then(|e| e.undo_label())
            .filter(|_| can_undo)
            .map(|label| t!("three_d.view.undo_tip", label = label));
        let redo_tip = edit3d
            .and_then(|e| e.redo_label())
            .filter(|_| can_redo)
            .map(|label| t!("three_d.view.redo_tip", label = label));
        MenuState {
            has_document: editor.is_some(),
            can_cut: self.view.is_drawing()
                && editor.is_some_and(|e| !crate::canvas::nothing_selected(e)),
            can_undo,
            can_redo,
            undo_tip,
            redo_tip,
            cleaning: editor.is_some_and(|e| e.is_cleaning()),
            can_rotate: editor.is_some_and(|e| e.can_rotate_selection()),
            can_flip: editor.is_some_and(|e| e.can_flip_selection()),
            editor,
            show_properties: self.show_properties,
            check_updates: self.check_updates,
            online_lookup: self.online_lookup == Some(true),
            suggest_mechanism: self.suggest_mechanism,
            straighten: self.straighten,
            can_place_on_arrow: editor.is_some_and(|e| {
                !e.selected_atoms.is_empty()
                    || !e.selected_bonds.is_empty()
                    || !e.selected_objects.is_empty()
            }),
            on_arrow: editor.is_some_and(|e| e.is_on_arrow()),
            // A drawing with something on its arrows has a gap of its own; what is set is for the others.
            arrow_gap: editor
                .and_then(|e| e.placed_arrow_gap())
                .unwrap_or(self.arrow_gap),
            view: self.view,
            recent: &self.recent,
            running_3d: job.and_then(|j| j.task()),
            can_generate_3d: job.is_some() && !running,
            can_optimize_3d: has_model && !running,
            optimize_constraints: job.map_or(0, |j| {
                j.model()
                    .map_or(0, |m| j.edit.active_constraints(m.atoms.len()).len())
            }),
            can_softcore_3d: !running
                && self.active_doc().is_some_and(|d| {
                    !d.softcore.as_ref().is_some_and(softcore::Run::is_running)
                        && d.three_d.model().is_some_and(|m| {
                            softcore::refusal(softcore::molecule_count(m)).is_none()
                        })
                }),
            has_model_3d: has_model,
            export_refusals: Subject::ALL.map(|s| files::refusal(self.active_doc(), s)),
            no_crystal: self.active_doc().is_some_and(|d| !files::has_crystal(d)),
            // Without a document there is no model, as the right panel says.
            to_2d_refusal: match self.active_doc() {
                Some(d) => three_d::to_2d::availability(&d.three_d, &d.editor.molecule).err(),
                None => Some(three_d::to_2d::Refusal::NoModel),
            },
            can_fit: self.view_has_content(),
            can_save_image: !self.view.is_drawing() && self.view_has_content(),
            style_3d: self.view3d.style,
            look_3d: self.view3d.look,
            outline_3d: self.view3d.display().outline(),
            can_create_assembly: editor.is_some(),
            language: crate::i18n::language(),
            selection: editor.map(ui::appearance::Selection::of),
            format: editor.map(ui::format_bar::FormatState::of),
        }
    }
}
