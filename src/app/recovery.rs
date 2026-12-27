//! The app's side of autosave and crash recovery (see [`crate::recovery`]): the documents are
//! copied as they change, their copies go as they are saved or closed, and a start after the
//! app ended unexpectedly says so and offers back the work it had not saved.

use std::path::PathBuf;
use std::time::Instant;

use super::OpenDrawApp;
use crate::document::Document;
use crate::recovery::{self, Autosave, Entry, crash};
use crate::ui::ViewMode;
use crate::ui::button::Button;

impl OpenDrawApp {
    /// Autosave this app's documents, and take what an app that ended unexpectedly left: its
    /// crash reports and its unsaved work, which the start-up dialog offers (see
    /// [`Self::recovery_dialog`]). Only a normal start does this: the OLE server writes its
    /// embedded objects back into their documents, and must not take over the work of the
    /// app that may be running beside it.
    pub fn with_recovery(mut self) -> Self {
        if let Some(dir) = crate::user_dir() {
            crate::compute::gpu::note_in(&dir);
        }
        if let Some(dir) = crash::default_dir() {
            self.crash_reports = crash::take_unseen(&dir);
        }
        match recovery::default_dir().map(|dir| Autosave::start(&dir)) {
            Some(Ok(autosave)) => self.autosave = Some(autosave),
            Some(Err(e)) => eprintln!("warn: autosave is off: {e}"),
            None => eprintln!("warn: autosave is off: the OS reports no configuration directory"),
        }
        self.show_recovery = !self.crash_reports.is_empty() || !self.offered().is_empty();
        self
    }

    /// The copies waiting for the user's answer.
    fn offered(&self) -> &[Entry] {
        self.autosave.as_ref().map_or(&[], |a| &a.offered)
    }

    /// Copy the documents when they are due, and wake up for the next time even if nothing
    /// else happens.
    pub(super) fn autosave_tick(&mut self, ctx: &egui::Context) {
        let Some(autosave) = &mut self.autosave else {
            return;
        };
        let now = Instant::now();
        autosave.tick(&mut self.docs, now);
        ctx.request_repaint_after(autosave.wait(now));
    }

    /// Remove the copy of the document at `index`: it has been saved, or is being closed.
    pub(super) fn forget_recovery(&mut self, index: usize) {
        if let (Some(autosave), Some(doc)) = (&mut self.autosave, self.docs.get_mut(index)) {
            autosave.forget(doc);
        }
    }

    /// Remove the copy of the document at `index`, just saved, unless it still has work its
    /// file cannot hold (see [`Document::unheld_work`]): the copy keeps that until it is saved
    /// as a package or closed.
    pub(super) fn forget_saved_recovery(&mut self, index: usize) {
        if self
            .docs
            .get(index)
            .is_some_and(|doc| !doc.has_unsaved_work())
        {
            self.forget_recovery(index);
        }
    }

    /// End autosave as the app quits (see [`Autosave::finish`]): the copies go when the user
    /// chose to quit, and are kept for the next start when the app was closed without asking.
    pub(super) fn finish_recovery(&mut self) {
        if let Some(autosave) = self.autosave.take() {
            autosave.finish(&mut self.docs, self.quit_confirmed);
        }
    }

    /// The start-up dialog: the app ended unexpectedly last time (with its crash report), and
    /// the work it had not saved, to restore, discard or decide on at the next start.
    pub(super) fn recovery_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_recovery {
            return;
        }
        enum Choice {
            Restore,
            Discard,
            Later,
        }
        let report = self.crash_reports.last().cloned();
        let offered = self.offered().to_vec();
        let now = recovery::unix_now();
        let mut choice = None;
        let modal = egui::Modal::new(egui::Id::unique("recovery")).show(ctx, |ui| {
            ui.set_width(460.0);
            if let Some(report) = &report {
                ui.heading(t!("recovery.crashed_title"));
                ui.label(t!("recovery.crashed", app = crate::APP_NAME));
                ui.add(
                    egui::Label::new(egui::RichText::new(report.display().to_string()).monospace())
                        .selectable(true),
                );
                if !offered.is_empty() {
                    ui.add_space(8.0);
                    ui.label(t!("recovery.offer_after_crash"));
                }
            } else {
                ui.heading(t!("recovery.title"));
                ui.label(t!("recovery.offer", app = crate::APP_NAME));
            }
            if !offered.is_empty() {
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .show(ui, |ui| {
                        for entry in &offered {
                            entry_row(ui, entry, now);
                        }
                    });
                ui.add_space(4.0);
                ui.label(egui::RichText::new(t!("recovery.restore_hint")).weak());
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if offered.is_empty() {
                    if ui.add(Button::new(t!("recovery.ok"))).clicked() {
                        choice = Some(Choice::Later);
                    }
                    return;
                }
                if ui.add(Button::new(t!("recovery.restore"))).clicked() {
                    choice = Some(Choice::Restore);
                }
                if ui
                    .add(Button::new(t!("recovery.discard")))
                    .on_hover_text(t!("recovery.discard_hint"))
                    .clicked()
                {
                    choice = Some(Choice::Discard);
                }
                if ui
                    .add(Button::new(t!("recovery.later")))
                    .on_hover_text(t!("recovery.later_hint"))
                    .clicked()
                {
                    choice = Some(Choice::Later);
                }
            });
        });
        // Closing the dialog decides nothing: what is on offer is kept for the next start.
        if modal.should_close() && choice.is_none() {
            choice = Some(Choice::Later);
        }
        let Some(choice) = choice else { return };
        self.show_recovery = false;
        self.crash_reports.clear();
        match choice {
            Choice::Restore => self.restore_offered(),
            Choice::Discard => {
                if let Some(autosave) = &mut self.autosave {
                    for entry in &offered {
                        autosave.discard(entry);
                    }
                }
            }
            Choice::Later => {}
        }
    }

    /// Open every copy on offer as the unsaved document it was (see [`Autosave::restore`]).
    /// One that cannot be read is set aside, and the status bar says where.
    pub(super) fn restore_offered(&mut self) {
        let Some(autosave) = &mut self.autosave else {
            return;
        };
        let mut restored = 0;
        let mut failures = String::new();
        for entry in autosave.offered.clone() {
            let untitled = if entry.meta.path.is_none() {
                self.untitled += 1;
                self.untitled
            } else {
                0
            };
            match autosave.restore(&entry, &self.config, untitled) {
                Ok(doc) => {
                    restored += 1;
                    // In place of an untouched untitled document, as opening a file is.
                    if self
                        .docs
                        .get(self.active)
                        .is_some_and(Document::is_pristine)
                    {
                        self.docs[self.active] = doc;
                    } else {
                        self.docs.push(doc);
                        self.active = self.docs.len() - 1;
                    }
                }
                Err(error) => {
                    let kept = autosave
                        .set_aside(&entry)
                        .map_or_else(|_| entry.package.clone(), PathBuf::from);
                    failures += &t!(
                        "recovery.status.restore_failed",
                        name = entry.meta.title,
                        error = error,
                        path = kept.display()
                    );
                }
            }
        }
        if restored > 0 {
            self.view = self.docs[self.active].view;
            if !self.view_has_content() {
                self.view = ViewMode::TwoD;
            }
            self.docs[self.active].view = self.view;
        }
        self.status = tn!("recovery.status.restored", restored) + &failures;
    }
}

/// One copy on offer: its title, the file it belongs to, and how long ago it was written.
fn entry_row(ui: &mut egui::Ui, entry: &Entry, now: u64) {
    ui.label(egui::RichText::new(&entry.meta.title).strong());
    let path = entry.meta.path.as_ref().map_or_else(
        || t!("recovery.never_saved").to_owned(),
        |p| p.display().to_string(),
    );
    ui.label(egui::RichText::new(path).small());
    ui.label(
        egui::RichText::new(age(now.saturating_sub(entry.meta.saved_at)))
            .small()
            .weak(),
    );
    ui.add_space(4.0);
}

/// How long ago a copy `secs` old was written.
fn age(secs: u64) -> String {
    match secs {
        0..60 => t!("recovery.age.now").to_owned(),
        60..3_600 => tn!("recovery.age.minutes", secs / 60),
        3_600..86_400 => tn!("recovery.age.hours", secs / 3_600),
        _ => tn!("recovery.age.days", secs / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::Format;

    #[test]
    fn restoring_opens_each_copy_as_an_unsaved_document_in_place_of_an_untouched_one() {
        let root = std::env::temp_dir().join(format!("odc-app-recovery-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // An app crashes with an unsaved drawing.
        let mut crashed = Autosave::start(&root).unwrap();
        let mut doc = Document::new(&chembuider_rs::Config::default(), 1);
        doc.editor.molecule.add_atom("C".to_owned(), [0.0, 0.0], 0);
        crashed.sync(std::slice::from_mut(&mut doc));
        crashed.flush();
        drop(crashed);

        let mut app = OpenDrawApp::default();
        app.new_document();
        app.autosave = Some(Autosave::start(&root).unwrap());
        assert_eq!(app.offered().len(), 1);
        app.restore_offered();
        assert_eq!(app.docs.len(), 1, "the untouched document is replaced");
        let restored = &app.docs[0];
        assert!(restored.is_dirty());
        assert_eq!(restored.path, None);
        assert_eq!(restored.format, Format::Package);
        assert_eq!(restored.title(), "Untitled 2");
        assert!(restored.recovery.id.is_some());
        assert!(app.offered().is_empty());

        // Closing it with "Don't save" removes its copy; quitting leaves nothing behind.
        let autosave_dir = app.autosave.as_ref().unwrap().dir().to_owned();
        app.forget_recovery(0);
        app.remove_tab(0);
        app.quit_confirmed = true;
        app.finish_recovery();
        assert!(!autosave_dir.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ages_are_rounded_down_to_the_unit_that_fits() {
        crate::i18n::set_language(crate::i18n::Lang::En);
        assert_eq!(age(5), "Autosaved less than a minute ago");
        assert_eq!(age(61), "Autosaved 1 minute ago");
        assert_eq!(age(2 * 3_600 + 5), "Autosaved 2 hours ago");
        assert_eq!(age(3 * 86_400), "Autosaved 3 days ago");
    }
}
