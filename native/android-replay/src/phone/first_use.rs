//! Drive sign-in, clipboard and camera requests from the onboarding forms.
use super::{
    ACCOUNT, Operation, PUBLIC, Phone, RELAY, clipboard, device_channel, onboarding, pairing,
};
#[cfg(target_os = "android")]
use super::{navigation, scanner};
use eframe::egui;
#[cfg(target_os = "android")]
use std::time::Duration;
use togle_native_reach::Invitation;
#[cfg(target_os = "android")]
use togle_native_terminal::view;
use zeroize::Zeroizing;

/// Stands here until the camera covers the app, and again after it closes.
#[cfg(target_os = "android")]
fn opening(ui: &mut egui::Ui) {
    let p = view::colors(ui);
    let page = view::col()
        .center()
        .gap(14.)
        .kid(view::state_mark(p, view::State::Working, 28., 0.))
        .kid(view::small(p, "Opening the camera…"));
    let room = ui.available_rect_before_wrap();
    view::show::<()>(ui, room, page);
}

impl Phone {
    pub(super) fn show_onboarding(&mut self, ui: &mut egui::Ui) {
        #[cfg(target_os = "android")]
        let bottom = navigation::android_bottom_inset(&self.android) / ui.ctx().pixels_per_point();
        #[cfg(target_os = "ios")]
        let bottom = 0.0;
        #[cfg(target_os = "android")]
        if let Some(scanner) = &self.scanner {
            let Some(result) = scanner.take() else {
                opening(ui);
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
            let configured = ACCOUNT.is_some() && PUBLIC.is_some() && RELAY.is_some();
            let mailbox = ACCOUNT == Some("http://127.0.0.1:55431");
            onboarding::Screen::SignIn {
                service: if configured {
                    onboarding::Service::Ready { mailbox }
                } else {
                    onboarding::Service::Missing
                },
                development: device_channel() == "dev",
            }
        } else {
            let email = self.account.as_deref().unwrap_or_default();
            let plan = self.plan.follow(ui.ctx(), &self.store, email);
            onboarding::Screen::Pair {
                note: super::plan::pairing_note(plan),
                replacement: self.membership_saved,
                home: match (self.devices.is_empty(), &self.personal_tasks) {
                    (false, _) => onboarding::Home::Devices,
                    (true, Some(_)) => onboarding::Home::Tasks,
                    (true, None) => onboarding::Home::Nowhere,
                },
                signing_out: self.signing_out,
            }
        };
        match self.onboarding.show(ui, screen, bottom, &mut self.error) {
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
            Some(onboarding::Action::Home) => {
                self.replacing_group = false;
                self.error = None;
                if self.devices.is_empty() {
                    self.open_page(super::ProjectPage::Tasks);
                }
            }
            Some(onboarding::Action::SignOut) => self.run(Operation::SignOut),
            Some(onboarding::Action::RetryAccount) => self.run(Operation::Status),
            None => {}
        }
    }
}
