//! The first pages of the phone: signing in, and pairing it with a computer.
use eframe::egui;
use togle_native_terminal::{
    pages::welcome::{Choice, Field, Welcome, welcome},
    ui::{Symbol, take_back},
    view,
};
use togle_session::Elsewhere;
use zeroize::Zeroizing;

const DEV_GUIDE: &str =
    "https://github.com/togle-app/togle/blob/build/docs/development.md#first-run";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Request {
    Restore,
    EmailCode,
    VerifyCode,
    Pair,
}

pub(super) enum Action {
    SendCode(String),
    VerifyCode(String, Zeroizing<String>),
    Pair(Zeroizing<String>, String),
    CancelPair,
    #[cfg(target_os = "android")]
    Scan,
    Paste(ClipboardField),
    /// Back to where someone came from.
    Home,
    SignOut,
    RetryAccount,
}

/// What someone presses on these pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    Retry,
    Guide,
    SendCode,
    SignIn,
    OtherAddress,
    Paste(ClipboardField),
    #[cfg(target_os = "android")]
    Scan,
    TypeInvitation,
    UseInvitation,
    Back,
    Cancel,
    Home,
    SignOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClipboardField {
    Code,
    Invitation,
}

/// The account service of this build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Service {
    Missing,
    /// With `mailbox` the codes go to the one on the computer of a developer.
    Ready {
        mailbox: bool,
    },
}

/// Where the page for pairing leads back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Home {
    Nowhere,
    Devices,
    /// The tasks that only this phone has.
    Tasks,
}

pub(super) enum Screen {
    SignIn {
        service: Service,
        development: bool,
    },
    Pair {
        replacement: bool,
        home: Home,
        /// Why the account can't connect a phone now, below its own title.
        note: Option<(&'static str, &'static str)>,
        signing_out: bool,
    },
}

pub(super) struct Forms {
    email: String,
    code: Zeroizing<String>,
    invitation: Zeroizing<String>,
    name: String,
    pub(super) pending: Option<Request>,
    canceling: bool,
    sent: bool,
    show_invitation: bool,
    focus_code: bool,
    focus_invitation: bool,
    resent: bool,
    restore_failed: bool,
    /// What another Togle service has on this phone.
    pub(super) elsewhere: Option<Elsewhere>,
}

impl Forms {
    #[cfg(target_os = "android")]
    pub(super) fn has_input(&self) -> bool {
        !self.email.is_empty() || !self.code.is_empty() || !self.invitation.is_empty() || self.sent
    }

    pub(super) fn new(name: &str) -> Self {
        Self {
            email: String::new(),
            code: Default::default(),
            invitation: Default::default(),
            name: name.into(),
            pending: None,
            canceling: false,
            sent: false,
            show_invitation: false,
            focus_code: false,
            focus_invitation: false,
            resent: false,
            restore_failed: false,
            elsewhere: None,
        }
    }

    pub(super) fn started(&mut self, request: Request) {
        self.pending = Some(request);
        self.resent = false;
        self.restore_failed = false;
    }

    pub(super) fn finished(&mut self, failed: bool) {
        self.restore_failed = failed && self.pending == Some(Request::Restore);
        self.pending = None;
        self.canceling = false;
    }

    pub(super) fn canceling(&mut self) {
        self.canceling = true;
        self.paired();
    }

    pub(super) fn code_sent(&mut self) {
        self.resent = self.sent;
        self.sent = true;
        self.focus_code = true;
    }

    pub(super) fn signed_in(&mut self) {
        self.email.clear();
        self.code = Default::default();
        self.sent = false;
        self.resent = false;
        self.focus_code = false;
    }

    #[cfg(target_os = "android")]
    pub(super) fn device_name(&self) -> String {
        self.name.trim().to_owned()
    }

    pub(super) fn open_paste(&mut self) {
        self.show_invitation = true;
        self.focus_invitation = true;
    }

    pub(super) fn paired(&mut self) {
        self.show_invitation = false;
        self.invitation = Default::default();
    }

    pub(super) fn paste(
        &mut self,
        field: ClipboardField,
        text: Option<Zeroizing<String>>,
        valid_invitation: impl FnOnce(&str) -> bool,
        error: &mut Option<String>,
    ) {
        if self.pending.is_some() {
            return;
        }
        match field {
            ClipboardField::Code if self.sent => {
                if let Some(code) = text.as_ref().and_then(|value| clipboard_code(value)) {
                    self.code = code;
                    self.resent = false;
                    *error = None;
                } else {
                    *error = Some(
                        "Copy the sign-in code from your email, then try pasting it again.".into(),
                    );
                }
            }
            ClipboardField::Invitation if self.show_invitation => {
                let value = text.as_ref().map(|value| value.trim());
                if let Some(invitation) =
                    value.filter(|value| value.len() <= 1200 && valid_invitation(value))
                {
                    self.invitation = Zeroizing::new(invitation.to_owned());
                    *error = None;
                } else {
                    *error = Some("Copy the pairing invitation from Togle on your computer, then try pasting it again.".into());
                }
            }
            _ => {}
        }
    }

    /// Shows the page and returns what has to happen next. The keyboard or
    /// the system covers `bottom` of it.
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        screen: Screen,
        bottom: f32,
        error: &mut Option<String>,
    ) -> Option<Action> {
        let ctx = ui.ctx().clone();
        let p = view::colors(ui);
        let mut place = ui.available_rect_before_wrap();
        place.max.y -= bottom;
        #[cfg(target_os = "android")]
        Entry::prepare(&ctx);
        self.settle_focus(&ctx, &screen);
        let typed = (self.email.clone(), self.code.clone());
        let written = (self.name.clone(), self.invitation.clone());
        let focused = ctx.memory(|memory| memory.focused());
        let back = self.back(&screen).filter(|_| take_back(&ctx));
        let page = self.page(&screen, error.as_deref(), focused);
        let enter = ctx.input(|input| input.key_pressed(egui::Key::Enter))
            && page
                .fields
                .last()
                .is_some_and(|field| focused == Some(field.id));
        let main = page.buttons.first().filter(|button| enter && button.ready);
        let mut press = main.map(|button| button.action);
        let seen = view::show(ui, place, welcome(p, page, place.size()));
        if (typed.0.as_str(), written.0.as_str()) != (&self.email, &self.name)
            || typed.1 != self.code
            || written.1 != self.invitation
        {
            self.code.retain(|letter| letter.is_ascii_digit());
            self.resent = false;
            *error = None;
        }
        press = seen.actions.into_iter().next_back().or(press).or(back);
        self.follow(&ctx, press?, error)
    }

    /// The next step puts the cursor where someone goes on.
    fn settle_focus(&mut self, ctx: &egui::Context, screen: &Screen) {
        let busy = self.pending.is_some();
        let field = match screen {
            Screen::SignIn { .. } if self.sent && !busy && std::mem::take(&mut self.focus_code) => {
                Entry::Code
            }
            Screen::Pair { .. }
                if self.show_invitation && !busy && std::mem::take(&mut self.focus_invitation) =>
            {
                Entry::Invitation
            }
            _ => return,
        };
        ctx.memory_mut(|memory| memory.request_focus(field.id()));
        ctx.request_repaint();
    }

    /// What the system's Back does here. Without it the app closes.
    fn back(&self, screen: &Screen) -> Option<Press> {
        let busy = self.pending.is_some();
        match screen {
            Screen::SignIn { .. } => (self.sent && !busy).then_some(Press::OtherAddress),
            Screen::Pair { .. } if self.pending == Some(Request::Pair) => {
                (!self.canceling).then_some(Press::Cancel)
            }
            Screen::Pair { .. } if self.show_invitation => Some(Press::Back),
            Screen::Pair { home, .. } => (*home == Home::Devices).then_some(Press::Home),
        }
    }

    fn page(
        &mut self,
        screen: &Screen,
        error: Option<&str>,
        focused: Option<egui::Id>,
    ) -> Welcome<'_, Press> {
        let error = error.map(str::to_owned);
        let (typing, waits) = (self.show_invitation, self.pending == Some(Request::Pair));
        let page = match *screen {
            Screen::SignIn {
                service: Service::Ready { mailbox },
                development,
            } if !self.restores() => {
                if self.sent || self.pending == Some(Request::EmailCode) {
                    self.code_page(mailbox, focused)
                } else {
                    self.email_page(mailbox, development, focused)
                }
            }
            Screen::SignIn {
                service,
                development,
            } => self.closed_page(service, development),
            // It can be paired already, and only this page does not know it.
            Screen::Pair { home, .. } if home != Home::Devices && self.restores() => {
                self.restore_page()
            }
            Screen::Pair {
                replacement,
                home,
                note,
                signing_out,
            } => {
                let mut page = self.pair_page(replacement, home, note, focused);
                // A phone without devices has no settings with this button.
                if home != Home::Devices && !typing && !waits {
                    let words = if signing_out {
                        "Signing out…"
                    } else {
                        "Sign out"
                    };
                    let leave = Choice::new(words, Press::SignOut).ready(!signing_out);
                    page.links.push(leave);
                }
                page
            }
        };
        Welcome {
            problem: page.problem.or(error),
            ..page
        }
    }

    /// Nobody knows yet what this phone has on its disk.
    fn restores(&self) -> bool {
        self.pending == Some(Request::Restore) || self.restore_failed
    }

    fn restore_page(&self) -> Welcome<'static, Press> {
        if !self.restore_failed {
            return plain(
                "Opening your account",
                "This phone checks who is signed in.",
            );
        }
        let words = "The account on this phone did not open.";
        let mut page = plain("Could not open your account", words);
        page.buttons = vec![Choice::new("Try again", Press::Retry)];
        page
    }

    /// Nobody can type anything here.
    fn closed_page(&self, service: Service, development: bool) -> Welcome<'static, Press> {
        if self.restores() {
            return self.restore_page();
        }
        if service == Service::Missing && development {
            let words = "To sign in, configure a local or team Dev account service on your computer, then rebuild this app.";
            let mut page = plain("Set up Togle Dev", words);
            page.buttons = vec![Choice::new("Open setup guide", Press::Guide)];
            return page;
        }
        plain(
            "Signed out",
            "Togle account sign-in is unavailable in this build.",
        )
    }

    fn email_page(
        &mut self,
        mailbox: bool,
        development: bool,
        focused: Option<egui::Id>,
    ) -> Welcome<'_, Press> {
        let words = if mailbox {
            "Use the same test email on all Dev devices. Your code goes to the Dev mailbox on your computer."
        } else if development {
            "Use the same test email on all Dev devices. After signing in, pair this phone."
        } else {
            "Sign in with your computer’s Togle account to use the shared workspace. Remote access comes with Pro, an active trial or an invitation."
        };
        let ready = self.pending.is_none() && !self.email.trim().is_empty();
        let kept = self.elsewhere.map(|kept| kept.words("phone"));
        Welcome {
            note: kept.map(|words| format!("{words} Sign in to use this one too.")),
            fields: vec![Entry::Email.field(&mut self.email, focused)],
            buttons: vec![Choice::new("Email me a code", Press::SendCode).ready(ready)],
            ..plain("Signed out", words)
        }
    }

    fn code_page(&mut self, mailbox: bool, focused: Option<egui::Id>) -> Welcome<'_, Press> {
        let sending = self.pending == Some(Request::EmailCode);
        let busy = self.pending.is_some();
        let address = self.email.trim();
        let words = if sending {
            format!("Requesting a code for {address}…")
        } else if mailbox {
            "Find your code at http://127.0.0.1:55434 on your computer. After signing in, pair this phone.".into()
        } else {
            format!("Enter the sign-in code sent to {address}.")
        };
        let title = if mailbox {
            "Check your Dev mailbox"
        } else {
            "Check your email"
        };
        let verifies = self.pending == Some(Request::VerifyCode);
        let main = if verifies { "Signing in…" } else { "Sign in" };
        let again = if sending {
            "Sending code…"
        } else {
            "Resend code"
        };
        let link = |words, press| Choice::new(words, press).ready(!busy);
        Welcome {
            note: self.resent.then(|| "A new code is on its way.".into()),
            buttons: vec![Choice::new(main, Press::SignIn).ready(!busy && !self.code.is_empty())],
            links: vec![
                link("Paste code", Press::Paste(ClipboardField::Code)),
                link(again, Press::SendCode),
                link("Use another address", Press::OtherAddress),
            ],
            fields: vec![Entry::Code.field(&mut self.code, focused)],
            ..plain(title, words)
        }
    }

    fn pair_page(
        &mut self,
        replacement: bool,
        home: Home,
        note: Option<(&'static str, &'static str)>,
        focused: Option<egui::Id>,
    ) -> Welcome<'_, Press> {
        if self.pending == Some(Request::Pair) {
            let name = self.name.trim();
            let words = format!("Check that “{name}” matches the request on your computer.");
            let words = if self.canceling {
                "Canceling…".to_owned()
            } else {
                words
            };
            let cancel = Choice::new("Cancel", Press::Cancel);
            return Welcome {
                links: vec![cancel.ready(!self.canceling)],
                ..plain("Waiting for approval", words)
            };
        }
        let title = if replacement {
            "Pair this phone again"
        } else {
            "Pair this phone"
        };
        let named = !self.name.trim().is_empty();
        if self.show_invitation {
            let ready = named && !self.invitation.trim().is_empty();
            let words = "Keep the suggested name or choose your own. On your computer, choose Copy invitation and paste it here.";
            return Welcome {
                fields: vec![
                    Entry::Name.field(&mut self.name, focused),
                    Entry::Invitation.field(&mut self.invitation, focused),
                ],
                buttons: vec![Choice::new("Use invitation", Press::UseInvitation).ready(ready)],
                links: vec![
                    Choice::new(
                        "Paste from clipboard",
                        Press::Paste(ClipboardField::Invitation),
                    ),
                    Choice::new("Back", Press::Back),
                ],
                ..plain(title, words)
            };
        }
        let words = if replacement {
            "On the managing computer, open Devices & access in Settings. Remove this phone if it’s still listed, then choose Add device to review it."
        } else {
            "On your computer, choose Devices → Add device → Phone → Review pairing. Keep the suggested name here or choose your own."
        };
        let (title, words) = note.unwrap_or((title, words));
        let mut page = plain(title, words);
        page.note = self.elsewhere.map(|kept| kept.words("phone"));
        page.fields = vec![Entry::Name.field(&mut self.name, focused)];
        #[cfg(target_os = "android")]
        {
            page.buttons = vec![Choice::new("Scan QR code", Press::Scan).ready(named)];
        }
        page.buttons
            .push(Choice::new("Paste invitation", Press::TypeInvitation));
        page.links = match home {
            Home::Nowhere => Vec::new(),
            Home::Devices => vec![Choice::new("Back to devices", Press::Home)],
            Home::Tasks => vec![Choice::new("Tasks on this phone", Press::Home)],
        };
        page
    }

    fn follow(
        &mut self,
        ctx: &egui::Context,
        press: Press,
        error: &mut Option<String>,
    ) -> Option<Action> {
        ctx.request_repaint();
        match press {
            Press::Retry => return Some(Action::RetryAccount),
            Press::Guide => ctx.open_url(egui::OpenUrl::new_tab(DEV_GUIDE)),
            Press::SendCode => return self.send_code(error),
            Press::SignIn if self.code.len() < 6 => {
                *error = Some("Enter the full code from your email.".into());
            }
            Press::SignIn => {
                let code = std::mem::take(&mut self.code);
                return Some(Action::VerifyCode(self.email.trim().into(), code));
            }
            Press::OtherAddress => {
                self.sent = false;
                self.focus_code = false;
                self.code = Default::default();
                self.resent = false;
                *error = None;
            }
            Press::Paste(field) => return Some(Action::Paste(field)),
            #[cfg(target_os = "android")]
            Press::Scan => {
                *error = None;
                return Some(Action::Scan);
            }
            Press::TypeInvitation => {
                self.open_paste();
                *error = None;
            }
            Press::UseInvitation => {
                let invitation = std::mem::take(&mut self.invitation);
                return Some(Action::Pair(invitation, self.name.clone()));
            }
            Press::Back => {
                self.paired();
                *error = None;
            }
            Press::Cancel => return Some(Action::CancelPair),
            Press::Home => {
                self.paired();
                return Some(Action::Home);
            }
            Press::SignOut => return Some(Action::SignOut),
        }
        None
    }

    fn send_code(&self, error: &mut Option<String>) -> Option<Action> {
        let address = self.email.trim();
        if !valid_address(address) {
            *error = Some("Enter an email address, like you@example.com.".into());
            return None;
        }
        Some(Action::SendCode(address.to_owned()))
    }
}

fn plain(title: &str, words: impl Into<String>) -> Welcome<'static, Press> {
    Welcome {
        mark: Symbol::Both,
        title: title.into(),
        words: words.into(),
        problem: None,
        fields: Vec::new(),
        buttons: Vec::new(),
        links: Vec::new(),
        note: None,
    }
}

fn clipboard_code(value: &str) -> Option<Zeroizing<String>> {
    let value = value.trim();
    if value.len() > 24
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b' ' | b'-'))
    {
        return None;
    }
    let code = Zeroizing::new(
        value
            .chars()
            .filter(|character| character.is_ascii_digit())
            .collect::<String>(),
    );
    (6..=10).contains(&code.len()).then_some(code)
}

fn valid_address(email: &str) -> bool {
    email.len() <= 254
        && !email
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
        && email.split_once('@').is_some_and(|(name, domain)| {
            !name.is_empty()
                && !domain.contains('@')
                && domain
                    .split_once('.')
                    .is_some_and(|(name, suffix)| !name.is_empty() && !suffix.is_empty())
        })
}

/// A line that someone fills in.
#[derive(Clone, Copy)]
enum Entry {
    Email,
    Code,
    Name,
    Invitation,
}

impl Entry {
    fn id(self) -> egui::Id {
        egui::Id::new(("phone-account-input", self as u8))
    }

    fn field(self, value: &mut String, focused: Option<egui::Id>) -> Field<'_> {
        let (title, name, hint, limit, secret) = match self {
            Self::Email => ("Email", "Email address", "you@example.com", 254, false),
            Self::Code => ("Code", "Code from the email", "", 10, true),
            Self::Name => ("Device name", "Device name", "", 60, false),
            Self::Invitation => ("Pairing invitation", "Pairing invitation", "", 1200, true),
        };
        let id = self.id();
        Field {
            id,
            title,
            name,
            hint,
            value,
            secret,
            limit,
            focused: focused == Some(id),
        }
    }

    /// The keyboard that fits it.
    #[cfg(target_os = "android")]
    fn prepare(ctx: &egui::Context) {
        use crate::android_ime::{OnboardingInput, onboarding_input};
        for (entry, keys) in [
            (Self::Email, OnboardingInput::Email),
            (Self::Code, OnboardingInput::Code),
            (Self::Invitation, OnboardingInput::Invitation),
        ] {
            onboarding_input(ctx, entry.id(), keys);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        context: egui::Context,
        forms: Forms,
        error: Option<String>,
        paired_screen: bool,
        note: Option<(&'static str, &'static str)>,
    }

    impl Fixture {
        fn new(paired_screen: bool) -> Self {
            let context = egui::Context::default();
            context.enable_accesskit();
            togle_native_terminal::theme::apply(&context);
            let mut fixture = Self {
                context,
                forms: Forms::new("Fixture phone"),
                error: None,
                paired_screen,
                note: None,
            };
            fixture.draw(Vec::new());
            fixture.draw(Vec::new());
            fixture
        }

        fn draw(&mut self, events: Vec<egui::Event>) -> (egui::FullOutput, Option<Action>) {
            let mut action = None;
            let output = self.context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(390.0, 760.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let screen = if self.paired_screen {
                            Screen::Pair {
                                replacement: false,
                                home: Home::Nowhere,
                                note: self.note,
                                signing_out: false,
                            }
                        } else {
                            Screen::SignIn {
                                service: Service::Ready { mailbox: false },
                                development: true,
                            }
                        };
                        action = self.forms.show(ui, screen, 0.0, &mut self.error);
                    });
                },
            );
            (output, action)
        }

        fn tap(&mut self, label: &str) -> Option<Action> {
            let (output, _) = self.draw(Vec::new());
            let position = find_text(&output, label).expect("visible onboarding control");
            let pointer = |pressed| egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.draw(vec![egui::Event::PointerMoved(position), pointer(true)]);
            self.draw(vec![pointer(false)]).1
        }

        fn has_text(&mut self, label: &str) -> bool {
            find_text(&self.draw(Vec::new()).0, label).is_some()
        }
    }

    fn find_text(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        output.shapes.iter().find_map(|shape| {
            let egui::Shape::Text(text) = &shape.shape else {
                return None;
            };
            // A long text has its line breaks in it.
            (text.galley.text().replace('\n', " ") == label).then(|| {
                let target = text.visual_bounding_rect();
                assert!(shape.clip_rect.contains_rect(target), "{label} is clipped");
                target.center()
            })
        })
    }

    fn field<'a>(output: &'a egui::FullOutput, label: &str) -> &'a egui::accesskit::Node {
        output
            .platform_output
            .accesskit_update
            .as_ref()
            .expect("accessible phone screen")
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| {
                matches!(
                    node.role(),
                    egui::accesskit::Role::TextInput | egui::accesskit::Role::PasswordInput
                ) && node.label() == Some(label)
            })
            .expect("named phone editor")
    }

    #[test]
    fn signs_in_in_two_steps_and_keeps_each_email_request_explicit() {
        let mut phone = Fixture::new(false);
        assert!(phone.has_text("Signed out"));
        assert_eq!(
            field(&phone.draw(Vec::new()).0, "Email address").role(),
            egui::accesskit::Role::TextInput
        );

        phone.forms.email = "wrong address".into();
        assert!(phone.tap("Email me a code").is_none());
        assert!(phone.has_text("Enter an email address, like you@example.com."));

        phone.forms.email = "  fixture@example.test  ".into();
        assert!(
            matches!(phone.tap("Email me a code"), Some(Action::SendCode(address)) if address == "fixture@example.test")
        );
        phone.forms.started(Request::EmailCode);
        assert!(phone.has_text("Check your email"));
        assert!(phone.has_text("Requesting a code for fixture@example.test…"));
        assert!(phone.tap("Sign in").is_none());

        phone.forms.finished(false);
        phone.forms.code_sent();
        assert!(phone.has_text("Enter the sign-in code sent to fixture@example.test."));
        assert!(matches!(
            phone.tap("Paste code"),
            Some(Action::Paste(ClipboardField::Code))
        ));
        phone.forms.paste(
            ClipboardField::Code,
            Some(Zeroizing::new(" 012-345 ".into())),
            |_| false,
            &mut phone.error,
        );
        assert_eq!(phone.forms.code.as_str(), "012345");
        phone.forms.paste(
            ClipboardField::Code,
            Some(Zeroizing::new("Code: 654321".into())),
            |_| false,
            &mut phone.error,
        );
        assert_eq!(phone.forms.code.as_str(), "012345");
        assert!(phone.error.is_some());
        assert!(
            matches!(phone.tap("Resend code"), Some(Action::SendCode(address)) if address == "fixture@example.test")
        );
        phone.forms.started(Request::EmailCode);
        phone.forms.finished(false);
        phone.forms.code_sent();
        assert!(phone.has_text("A new code is on its way."));

        phone.forms.code = Zeroizing::new("123456".into());
        let frame = phone.draw(Vec::new()).0;
        let code = field(&frame, "Code from the email");
        assert_eq!(code.role(), egui::accesskit::Role::PasswordInput);
        assert_ne!(code.value(), Some("123456"));
        assert!(
            matches!(phone.tap("Sign in"), Some(Action::VerifyCode(address, code)) if address == "fixture@example.test" && code.as_str() == "123456")
        );
        phone.forms.started(Request::VerifyCode);
        assert!(phone.has_text("Signing in…"));
        phone.forms.finished(true);
        assert!(phone.tap("Use another address").is_none());
        assert!(phone.has_text("Email me a code"));
        assert!(phone.forms.code.is_empty());
        phone.forms.signed_in();
        assert!(!phone.forms.sent);
    }

    /// The account explains itself in place of the steps, and the person can
    /// still try: the relay decides.
    #[test]
    fn an_account_without_remote_access_says_so_and_keeps_the_buttons() {
        let mut phone = Fixture::new(true);
        assert!(phone.has_text("Pair this phone"));
        phone.note = Some(("Remote access is off", "Check Account & plan."));
        assert!(phone.has_text("Remote access is off") && phone.has_text("Check Account & plan."));
        assert!(!phone.has_text("Pair this phone"));
        assert!(phone.has_text("Paste invitation"));
    }

    #[test]
    fn a_phone_says_that_the_pairing_of_another_service_is_kept() {
        let kept = "This phone is paired through another Togle service. That pairing is kept. After more than a day without it, this phone may have to pair again.";
        let mut phone = Fixture::new(false);
        let signs_in = format!("{kept} Sign in to use this one too.");
        assert!(!phone.has_text(&signs_in));
        phone.forms.elsewhere = Some(Elsewhere::Pairing);
        assert!(phone.has_text(&signs_in) && phone.has_text("Email me a code"));
        phone.paired_screen = true;
        assert!(phone.has_text(kept) && phone.has_text("Paste invitation"));
        phone.forms.elsewhere = None;
        assert!(!phone.has_text(kept));
    }

    /// Pairing it again would be refused, because its disk has a pairing.
    #[test]
    fn a_phone_that_could_not_read_its_pairing_offers_to_try_again() {
        let mut phone = Fixture::new(true);
        phone.forms.started(Request::Restore);
        assert!(phone.has_text("Opening your account"));
        phone.forms.finished(true);
        assert!(phone.has_text("Could not open your account"));
        assert!(!phone.has_text("Paste invitation"));
        assert!(matches!(phone.tap("Try again"), Some(Action::RetryAccount)));
        phone.forms.started(Request::Restore);
        phone.forms.finished(false);
        assert!(phone.has_text("Paste invitation"));
    }

    /// Someone who signed in with the wrong account has no other page yet.
    #[test]
    fn a_phone_without_devices_can_leave_its_account() {
        let mut phone = Fixture::new(true);
        assert!(matches!(phone.tap("Sign out"), Some(Action::SignOut)));
        assert!(phone.tap("Paste invitation").is_none());
        assert!(!phone.has_text("Sign out"));
        phone.forms.started(Request::Pair);
        assert!(phone.has_text("Waiting for approval"));
        assert!(!phone.has_text("Sign out"));
    }

    #[test]
    fn opens_pairing_fields_and_waits_for_the_existing_computer_approval() {
        let mut phone = Fixture::new(true);
        assert!(phone.has_text("Pair this phone"));
        assert!(phone.has_text("Device name"));
        assert_eq!(phone.forms.name, "Fixture phone");
        #[cfg(target_os = "android")]
        assert!(matches!(phone.tap("Scan QR code"), Some(Action::Scan)));
        assert!(phone.tap("Paste invitation").is_none());
        assert!(phone.has_text("Device name"));
        assert!(phone.has_text("Pairing invitation"));
        assert!(!phone.has_text("Scan QR code"));
        assert!(phone.tap("Use invitation").is_none());
        assert!(matches!(
            phone.tap("Paste from clipboard"),
            Some(Action::Paste(ClipboardField::Invitation))
        ));
        phone.forms.paste(
            ClipboardField::Invitation,
            Some(Zeroizing::new("https://example.test".into())),
            |_| false,
            &mut phone.error,
        );
        assert!(phone.forms.invitation.is_empty());
        assert!(phone.error.is_some());
        phone.forms.paste(
            ClipboardField::Invitation,
            Some(Zeroizing::new(" fixture-only invitation ".into())),
            |value| value == "fixture-only invitation",
            &mut phone.error,
        );
        assert!(phone.error.is_none());
        let frame = phone.draw(Vec::new()).0;
        let invitation = field(&frame, "Pairing invitation");
        assert_eq!(invitation.role(), egui::accesskit::Role::PasswordInput);
        assert_ne!(invitation.value(), Some("fixture-only invitation"));
        assert!(
            matches!(phone.tap("Use invitation"), Some(Action::Pair(invitation, name))
            if invitation.as_str() == "fixture-only invitation" && name == "Fixture phone")
        );
        phone.forms.started(Request::Pair);
        phone.forms.paste(
            ClipboardField::Invitation,
            Some(Zeroizing::new("late clipboard text".into())),
            |_| true,
            &mut phone.error,
        );
        assert!(phone.forms.invitation.is_empty());
        assert!(phone.has_text("Waiting for approval"));
        assert!(!phone.has_text("Use invitation"));

        assert!(matches!(phone.tap("Cancel"), Some(Action::CancelPair)));
        phone.forms.canceling();
        assert!(phone.has_text("Canceling…"));
        phone.forms.finished(false);
        assert!(phone.has_text("Paste invitation"));
        phone.tap("Paste invitation");
        phone.forms.started(Request::Pair);
        phone.forms.finished(true);
        phone.error = Some("The managing computer declined the invitation".into());
        assert!(phone.has_text("The managing computer declined the invitation"));
        assert!(phone.has_text("Use invitation"));
        assert!(phone.forms.invitation.is_empty());
    }
}
