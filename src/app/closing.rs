//! Closing tabs and the app, asking first about work that would be lost.

use super::OpenDrawApp;
use crate::document::Document;
use crate::io;
use crate::widgets::button::Button;

/// A request to close something that has unsaved changes, waiting on the user's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PendingClose {
    Tab(usize),
    Quit,
}

impl OpenDrawApp {
    pub(super) fn close_tab(&mut self, index: usize) {
        if index >= self.docs.len() {
            return;
        }
        if self.docs[index].embedded.is_some() {
            return self.close_embedded(index);
        }
        if self.docs[index].has_unsaved_work() {
            self.pending_close = Some(PendingClose::Tab(index));
        } else {
            self.remove_tab(index);
        }
    }

    pub(super) fn remove_tab(&mut self, index: usize) {
        // Saved or given up: its autosaved copy goes with it.
        self.forget_recovery(index);
        self.docs.remove(index);
        if self.active > index || self.active >= self.docs.len() {
            self.active = self.active.saturating_sub(1);
        }
    }

    /// Whether a job is running that quitting would end, however clean its document is.
    pub(super) fn work_is_running(&self) -> bool {
        self.docs.iter().any(Document::has_running_work)
    }

    pub(super) fn request_quit(&mut self, ctx: &egui::Context) {
        self.close_all_embedded();
        if self.docs.iter().any(Document::has_unsaved_work) {
            self.pending_close = Some(PendingClose::Quit);
        } else {
            self.quit_confirmed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Ask about the unsaved changes of [`OpenDrawApp::pending_close`]. A CDX/CDXML document
    /// with work its file cannot hold ([`Document::unheld_work`]) is offered a package to save
    /// it in (and, when the drawing has changes too, saving only the drawing to its file).
    pub(super) fn unsaved_changes_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.pending_close else {
            return;
        };
        enum Choice {
            Save,
            SavePackage,
            SaveDrawing,
            Discard,
            Cancel,
        }
        let mut choice = None;
        let modal = egui::Modal::new(egui::Id::unique("unsaved_changes")).show(ctx, |ui| {
            ui.set_width(400.0);
            // The work a tab's file cannot hold, and whether its file is out of date too.
            let mut tab_work = None;
            match pending {
                PendingClose::Tab(i) => {
                    let doc = &self.docs[i];
                    let work = doc.unheld_work();
                    ui.heading(t!("dialog.unsaved.tab_title"));
                    let name = doc.title();
                    if work.is_empty() {
                        ui.label(t!("dialog.unsaved.tab_message", name = name));
                    } else {
                        let items: Vec<String> =
                            work.iter().map(|part| part.label().to_owned()).collect();
                        let items = io::join_list(&items);
                        ui.label(if doc.is_dirty() {
                            t!(
                                "dialog.unsaved.changes_and_work_message",
                                name = name,
                                items = items
                            )
                        } else {
                            t!("dialog.unsaved.work_message", name = name, items = items)
                        });
                        tab_work = Some(doc.is_dirty());
                    }
                }
                PendingClose::Quit => {
                    let count = self.docs.iter().filter(|d| d.has_unsaved_work()).count();
                    ui.heading(t!("dialog.unsaved.quit_title"));
                    ui.label(tn!("dialog.unsaved.quit_message", count));
                    if self.docs.iter().any(|d| !d.unheld_work().is_empty()) {
                        ui.label(t!("dialog.unsaved.quit_work_note"));
                    }
                }
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                match tab_work {
                    None => {
                        if ui.add(Button::new(t!("dialog.unsaved.save"))).clicked() {
                            choice = Some(Choice::Save);
                        }
                    }
                    Some(drawing_changed) => {
                        if ui
                            .add(Button::new(t!("dialog.unsaved.save_package")))
                            .clicked()
                        {
                            choice = Some(Choice::SavePackage);
                        }
                        if drawing_changed
                            && ui
                                .add(Button::new(t!("dialog.unsaved.save_drawing")))
                                .clicked()
                        {
                            choice = Some(Choice::SaveDrawing);
                        }
                    }
                }
                if ui.add(Button::new(t!("dialog.unsaved.discard"))).clicked() {
                    choice = Some(Choice::Discard);
                }
                if ui.add(Button::new(t!("common.cancel"))).clicked() {
                    choice = Some(Choice::Cancel);
                }
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(Choice::Cancel);
        }
        let Some(choice) = choice else { return };
        self.pending_close = None;
        match (pending, choice) {
            (_, Choice::Cancel) => {}
            // Closed only once nothing is left unsaved: a package dialog answered with another
            // format, say, leaves the work where it was.
            (PendingClose::Tab(i), Choice::Save) => {
                if self.save_doc(i) && !self.docs[i].has_unsaved_work() {
                    self.remove_tab(i);
                }
            }
            (PendingClose::Tab(i), Choice::SavePackage) => {
                if self.save_doc_as_package(i) && !self.docs[i].has_unsaved_work() {
                    self.remove_tab(i);
                }
            }
            // The user gives up what the file cannot hold.
            (PendingClose::Tab(i), Choice::SaveDrawing) => {
                if self.save_doc(i) {
                    self.remove_tab(i);
                }
            }
            (PendingClose::Tab(i), Choice::Discard) => self.remove_tab(i),
            // Quitting offers Save only.
            (PendingClose::Quit, Choice::Save | Choice::SavePackage | Choice::SaveDrawing) => {
                if self.save_all_unsaved() {
                    self.quit_confirmed = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            (PendingClose::Quit, Choice::Discard) => {
                self.quit_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Save every document with unsaved work, for quitting: to its own file, or as a package
    /// when it has work its file cannot hold (see [`Document::unheld_work`]). Stops at the
    /// first one not saved (a cancelled dialog or an error): the user has changed their mind
    /// or needs to see what went wrong. Returns whether every one was saved.
    pub(super) fn save_all_unsaved(&mut self) -> bool {
        let unsaved: Vec<usize> = (0..self.docs.len())
            .filter(|&i| self.docs[i].has_unsaved_work())
            .collect();
        unsaved.into_iter().all(|i| {
            let saved = if self.docs[i].unheld_work().is_empty() {
                self.save_doc(i)
            } else {
                self.save_doc_as_package(i)
            };
            saved && !self.docs[i].has_unsaved_work()
        })
    }
}
