use super::{Destination, Geni};
use eframe::egui;
use togle_native_host::Client;
use togle_native_terminal::ui::Density;
use togle_session::{Action, Reply};

impl Geni {
    pub(super) fn show_checks(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        folder: &str,
        host: &str,
    ) -> Option<Destination> {
        let project = &mut self.check_folder;
        let mut choose = |ui: &mut egui::Ui| {
            let before = project.clone();
            crate::quick_task::project_picker(ui, project, folder);
            *project != before
        };
        if self
            .checks
            .show(ui, Density::Desktop, host, Some(&mut choose))
        {
            return Some(Destination::Tasks);
        }
        let command = self.checks.take_request()?;
        let Some(context) = self
            .connection
            .as_ref()
            .and_then(|entry| entry.context.clone())
        else {
            self.checks.interrupt();
            return None;
        };
        let request = Action::GeniChecks {
            context,
            folder: Some(self.check_folder.clone().unwrap_or_else(|| folder.into())),
            command,
        };
        match client.call(request) {
            Ok(Reply::GeniChecks(view)) => self.checks.receive(view),
            Ok(Reply::Error(error)) => self.checks.failed(error),
            _ => self
                .checks
                .failed("Connection interrupted. Check Tasks before retrying.".into()),
        }
        ui.ctx().request_repaint();
        None
    }
}
