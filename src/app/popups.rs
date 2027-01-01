//! The windows over the main one: the fragments, About and the licences.

use super::OpenDrawApp;
use crate::fragments;
use crate::ui::fragments::{FragmentAction, ManagerContext};
use crate::widgets::button::Button;

/// The version the About window says. The tests have one of their own: what they see of the
/// window is compared with a record, which a release would otherwise have to change.
const SHOWN_VERSION: &str = if cfg!(test) {
    "of the tests"
} else {
    crate::APP_VERSION
};

impl OpenDrawApp {
    /// Re-read the user's fragments and hand the merged list to the app's config and every open
    /// editor, so a change applies at once.
    pub(super) fn reload_fragments(&mut self) {
        self.fragment_entries = self.fragment_store.entries();
        self.config.fragments = self
            .fragment_entries
            .iter()
            .map(|e| e.def.clone())
            .collect();
        for doc in &mut self.docs {
            doc.editor.config.fragments = self.config.fragments.clone();
        }
        // Formulas and weights read labels with the same names (and the formula-only ligands).
        fragments::install_formula_groups(&self.config.fragments);
    }

    pub(super) fn fragment_window(&mut self, ctx: &egui::Context) {
        if !self.fragment_manager.open {
            return;
        }
        let cx = ManagerContext {
            entries: &self.fragment_entries,
            style: &self.config.style,
            selected: self.active_doc().map(|d| d.editor.selected_atoms.len()),
            dir: self.fragment_store.dir(),
        };
        let Some(action) = self.fragment_manager.show(ctx, &cx) else {
            return;
        };
        let store = &self.fragment_store;
        let result = match &action {
            FragmentAction::AddFromSelection(name) => self
                .active_doc()
                .ok_or_else(|| t!("app.status.no_document").to_owned())
                .and_then(|doc| fragments::selection_fragment(&doc.editor, name))
                .and_then(|def| {
                    store.save(&def)?;
                    Ok(tn!(
                        "app.status.fragment_added",
                        def.atoms.len(),
                        name = def.name
                    ))
                }),
            FragmentAction::Delete(name) => store
                .delete(name)
                .map(|()| t!("app.status.fragment_deleted", name = name)),
            FragmentAction::Rename { from, to } => store
                .rename(from, to)
                .map(|()| t!("app.status.fragment_renamed", from = from, to = to)),
            FragmentAction::SetNext { name, atom } => {
                store.set_next(name, *atom).map(|()| match atom {
                    Some(_) => t!("app.status.fragment_next_set", name = name),
                    None => t!("app.status.fragment_next_cleared", name = name),
                })
            }
            FragmentAction::OpenFolder => match store.dir() {
                Some(dir) => fragments::open_in_file_manager(dir).map(|()| String::new()),
                None => Err(t!("app.status.settings_folder_missing").to_owned()),
            },
        };
        if result.is_ok() && matches!(action, FragmentAction::AddFromSelection(_)) {
            self.fragment_manager.clear_new_name();
        }
        if action != FragmentAction::OpenFolder {
            self.reload_fragments();
        }
        match &result {
            // Opening the folder needs no message.
            Ok(message) if message.is_empty() => return,
            Ok(message) => self.status = message.clone(),
            Err(_) => {}
        }
        self.fragment_manager.set_result(result);
    }

    pub(super) fn about_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_about;
        egui::Window::new(t!("dialog.about.title"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.heading(crate::APP_NAME);
                ui.label(t!("dialog.about.version", version = SHOWN_VERSION));
                ui.separator();
                ui.label(env!("CARGO_PKG_DESCRIPTION"));
                ui.label(t!(
                    "dialog.about.license",
                    license = env!("CARGO_PKG_LICENSE")
                ));
                ui.hyperlink(env!("CARGO_PKG_REPOSITORY"));
                if ui
                    .add(Button::new(t!("dialog.about.third_party")))
                    .clicked()
                {
                    self.show_licenses = true;
                }
            });
        self.show_about = open;
        self.licenses_window(ctx);
    }

    /// The third-party licenses ([`crate::THIRD_PARTY_LICENSES`]), as the text file reads.
    pub(super) fn licenses_window(&mut self, ctx: &egui::Context) {
        if !self.show_licenses {
            return;
        }
        // Some ten thousand lines: only those in view are laid out.
        static LINES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
        let lines = LINES.get_or_init(|| crate::THIRD_PARTY_LICENSES.lines().collect());
        let mut open = true;
        egui::Window::new(t!("dialog.about.third_party"))
            .open(&mut open)
            // About 80 columns, the width the license texts are written to.
            .default_size([720.0, 480.0])
            .show(ctx, |ui| {
                let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
                egui::ScrollArea::both().auto_shrink(false).show_rows(
                    ui,
                    row_height,
                    lines.len(),
                    |ui, range| {
                        for line in &lines[range] {
                            ui.add(
                                egui::Label::new(egui::RichText::new(*line).monospace()).extend(),
                            );
                        }
                    },
                );
            });
        self.show_licenses = open;
    }
}
