use super::{Destination, Errand, Geni};
use eframe::egui;
use std::path::Path;
use togle_native_host::Client;
use togle_native_terminal::ui::{Density, assistant::Leads};
use togle_session::{Action, Reply, checks::CheckCommand};

impl Geni {
    pub(super) fn show_checks(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        folder: &str,
        host: &str,
    ) -> Option<Destination> {
        let place = self.check_folder.as_deref();
        let place = place.unwrap_or_else(|| Path::new(folder));
        match self.checks.show(ui, Density::Desktop, host, Some(place)) {
            Some(Leads::Tasks) => return Some(Destination::Tasks),
            Some(Leads::Folder) => {
                let picker = rfd::FileDialog::new();
                let picker = if place.is_dir() {
                    picker.set_directory(place)
                } else {
                    picker
                };
                if let Some(picked) = picker.pick_folder()
                    && picked != place
                {
                    self.check_folder = Some(picked);
                    self.checks.moved();
                }
            }
            None => {}
        }
        if self.checks_request(client, folder) {
            ui.ctx().request_repaint();
        }
        None
    }

    /// Sends what the page asks for. It stays as it is until the answer comes.
    /// Returns whether it came already.
    fn checks_request(&mut self, client: &mut Client, folder: &str) -> bool {
        self.checks.hurry();
        if !self.checks.waits() {
            self.forget_checks();
        }
        if self.checks_sent.is_some() {
            return false;
        }
        let Some(command) = self.checks.take_request() else {
            return false;
        };
        let context = self.connection.as_ref();
        let Some(context) = context.and_then(|entry| entry.context.clone()) else {
            self.checks.interrupt();
            return true;
        };
        let saves = matches!(command, CheckCommand::Save { .. });
        let request = Action::GeniChecks {
            context,
            folder: Some(self.check_folder.clone().unwrap_or_else(|| folder.into())),
            command,
        };
        let sent = match saves {
            true => Errand::start(client, request),
            false => Errand::read(client, request),
        };
        self.checks_sent = Some((sent, saves));
        self.checks_answer(client);
        self.checks_sent.is_none()
    }

    /// Nobody waits for the list that is on its way. A change still counts.
    pub(super) fn forget_checks(&mut self) {
        self.checks_sent.take_if(|(_, saves)| !*saves);
    }

    /// The page waits until the host has its choices.
    pub(super) fn saves_checks(&self) -> bool {
        self.checks.waits() && matches!(self.checks_sent, Some((_, true)))
    }

    pub(super) fn checks_answer(&mut self, client: &Client) {
        let sent = self.checks_sent.as_ref();
        let Some(reply) = sent.and_then(|(sent, _)| sent.take(client)) else {
            return;
        };
        let saves = self.checks_sent.take().is_some_and(|(_, saves)| saves);
        let problem = match reply {
            Ok(Reply::GeniChecks(view)) => return self.checks.receive(view),
            Ok(Reply::Error(error)) => error,
            _ => "Connection interrupted. Check Tasks before retrying.".into(),
        };
        if self.checks.waits() {
            self.checks.failed(problem);
        } else if saves {
            // Its page is gone, so the panel says what happened.
            self.prompt_error = Some(problem);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up_host::Held;

    #[test]
    fn the_automatic_tasks_are_read_once_and_hold_no_frame() {
        let host = Held::start(|_| Some(Reply::Error("Not now.".into())));
        let (mut client, _window) = host.client();
        let connection = serde_json::json!({
            "available": true, "model": null, "profile": "work", "context": "work",
        });
        let mut geni = Geni {
            connection: serde_json::from_value(connection).unwrap(),
            ..Geni::default()
        };
        geni.checks.open(None);
        for _ in 0..5 {
            assert!(!geni.checks_request(&mut client, "work"));
            assert!(geni.checks.waits() && !geni.saves_checks());
        }
        // Nobody waits for the list of a page that is closed.
        geni.checks.interrupt();
        assert!(!geni.checks_request(&mut client, "work"));
        assert!(geni.checks_sent.is_none());

        geni.checks.open(None);
        assert!(!geni.checks_request(&mut client, "work"));
        host.hold(false);
        Held::until(|| {
            geni.checks_answer(&client);
            geni.checks_sent.is_none().then_some(())
        });
        assert!(!geni.checks.waits() && geni.prompt_error.is_none());
        assert_eq!(host.asked(), ["GeniChecks"; 2]);
    }
}
