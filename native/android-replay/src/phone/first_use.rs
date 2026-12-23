//! Drive sign-in, clipboard and camera requests from the onboarding forms.
use super::{
    ACCOUNT, Operation, PUBLIC, Phone, RELAY, clipboard, device_channel, onboarding, pairing,
    workspace_name,
};
#[cfg(target_os = "android")]
use super::{navigation, scanner};
use eframe::egui;
#[cfg(target_os = "android")]
use std::time::Duration;
use togle_native_reach::Invitation;
use zeroize::Zeroizing;

impl Phone {
    pub(super) fn show_onboarding(&mut self, ui: &mut egui::Ui) {
        #[cfg(target_os = "android")]
        let bottom = navigation::android_bottom_inset(&self.android) / ui.ctx().pixels_per_point();
        #[cfg(target_os = "ios")]
        let bottom = 0.0;
        #[cfg(target_os = "android")]
        if let Some(scanner) = &self.scanner {
            let Some(result) = scanner.take() else {
                ui.spinner();
                ui.ctx().request_repaint_after(Duration::from_millis(150));
                return;
            };
            self.scanner = None;
            self.error = None;
            match result {
                scanner::Outcome::Canceled => {}
                scanner::Outcome::Paste => self.onboarding.open_paste(),
                scanner::Outcome::Unavailable => {
                    self.error =
                        Some("The camera is unavailable. Paste the invitation to continue.".into())
                }
                scanner::Outcome::Invitation(invitation) => {
                    self.run(Operation::Pair(pairing::Request {
                        invitation,
                        name: self.onboarding.device_name(),
                        replace: self.membership_saved,
                        attempt: pairing::Attempt::default(),
                    }));
                }
            }
        }
        let screen = if self.account.is_none() {
            onboarding::Screen::SignIn {
                configured: ACCOUNT.is_some() && PUBLIC.is_some() && RELAY.is_some(),
                development: device_channel() == "dev",
                local_mailbox: ACCOUNT == Some("http://127.0.0.1:55431"),
            }
        } else {
            onboarding::Screen::Pair {
                replacement: self.membership_saved,
                back_to_devices: !self.devices.is_empty(),
                local_tasks: self.devices.is_empty() && self.personal_tasks.is_some(),
            }
        };
        match self
            .onboarding
            .show(ui, workspace_name(), screen, bottom, &mut self.error)
        {
            Some(onboarding::Action::SendCode(email)) => self.run(Operation::Code(email)),
            Some(onboarding::Action::VerifyCode(email, code)) => {
                self.run(Operation::SignIn(email, code))
            }
            #[cfg(target_os = "android")]
            Some(onboarding::Action::Scan) => match scanner::Scanner::open(&self.android) {
                Ok(scanner) => self.scanner = Some(scanner),
                Err(_) => {
                    self.error =
                        Some("The camera is unavailable. Paste the invitation to continue.".into())
                }
            },
            Some(onboarding::Action::Pair(invitation, name)) => {
                self.run(Operation::Pair(pairing::Request {
                    invitation,
                    name,
                    replace: self.membership_saved,
                    attempt: pairing::Attempt::default(),
                }));
            }
            Some(onboarding::Action::CancelPair) => {
                if self.pairing.as_ref().is_some_and(pairing::Attempt::cancel) {
                    self.onboarding.canceling();
                }
            }
            Some(onboarding::Action::Paste(field)) => {
                #[cfg(target_os = "android")]
                let clipboard = clipboard::Clipboard(&self.android);
                #[cfg(target_os = "ios")]
                let clipboard = clipboard::Clipboard;
                self.onboarding.paste(
                    field,
                    clipboard.paste().ok().map(Zeroizing::new),
                    |text| Invitation::parse(text).is_ok(),
                    &mut self.error,
                );
            }
            Some(onboarding::Action::BackToDevices) => {
                self.replacing_group = false;
                self.error = None;
            }
            Some(onboarding::Action::RetryAccount) => self.run(Operation::Status),
            Some(onboarding::Action::OpenTasks) => {
                self.replacing_group = false;
                self.open_phone_tasks();
            }
            None => {}
        }
    }
}
