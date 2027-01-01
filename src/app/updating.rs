//! The app's side of its update (see [`crate::update`]).

use super::OpenDrawApp;
use crate::ui;
use crate::update;
use crate::update::flow::Event;

/// With the app gone there is no status bar to say this in. Most failures leave the app as it was
/// and the Release page says the rest, but only the user can sort out [`update::Error::Stranded`].
pub(super) fn report_failed_install(error: &update::Error) {
    eprintln!("{error}");
    if matches!(error, update::Error::Stranded(_)) {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(t!("update.stranded_title"))
            .set_description(t!("update.failed", error = error))
            .show();
    }
}

impl OpenDrawApp {
    /// Follow the update: collect what its threads have finished and show its dialogs.
    pub(super) fn update_update(&mut self, ctx: &egui::Context) {
        let polled = self.update.poll(self.work_is_running());
        self.run_update_event(ctx, polled);
        if self.update.is_quitting() && self.pending_close.is_none() && !self.quit_confirmed {
            self.update.quit_called_off();
        }
        let answered = ui::update::show(ctx, &mut self.update);
        self.run_update_event(ctx, answered);
        if self.update.is_busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    pub(super) fn run_update_event(&mut self, ctx: &egui::Context, event: Option<Event>) {
        match event {
            None => {}
            Some(Event::OpenPage(page)) => update::open_page(&page),
            Some(Event::Failed {
                error,
                release_page,
            }) => {
                self.status = t!("update.failed", error = error);
                update::open_page(&release_page);
            }
            // With unsaved documents this asks first; see `quit_called_off` above.
            Some(Event::Quit) => self.request_quit(ctx),
        }
    }
}
