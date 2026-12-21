use eframe::egui;
use togle_native_terminal::theme::palette;
use zeroize::Zeroizing;

const DEV_GUIDE: &str =
    "https://github.com/togle-app/togle/blob/build/docs/development.md#first-run";
const BODY: &str = "Togle onboarding body";
const SEMIBOLD: &str = "Togle onboarding semibold";
const BOLD: &str = "Togle onboarding bold";
const DISPLAY: &str = "Togle onboarding display";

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
    BackToDevices,
    OpenTasks,
    RetryAccount,
}

pub(super) enum Screen {
    SignIn {
        configured: bool,
        development: bool,
        local_mailbox: bool,
    },
    Pair {
        replacement: bool,
        back_to_devices: bool,
        local_tasks: bool,
    },
}

pub(super) struct Forms {
    email: String,
    code: Zeroizing<String>,
    invitation: Zeroizing<String>,
    name: String,
    pending: Option<Request>,
    sent: bool,
    show_invitation: bool,
    focus_code: bool,
    focus_invitation: bool,
    resent: bool,
    restore_failed: bool,
    logo: Option<egui::TextureHandle>,
}

impl Forms {
    pub(super) fn new(name: &str) -> Self {
        Self {
            email: String::new(),
            code: Default::default(),
            invitation: Default::default(),
            name: name.into(),
            pending: None,
            sent: false,
            show_invitation: false,
            focus_code: false,
            focus_invitation: false,
            resent: false,
            restore_failed: false,
            logo: None,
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

    pub(super) fn paired(&mut self) {
        self.show_invitation = false;
        self.invitation = Default::default();
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        brand: &str,
        screen: Screen,
        bottom: f32,
        error: &mut Option<String>,
    ) -> Option<Action> {
        if self.logo.is_none() {
            register_fonts(ui.ctx());
            let png = image::load_from_memory_with_format(
                include_bytes!("../../../../mobile/assets/togle.png"),
                image::ImageFormat::Png,
            )
            .expect("bundled Togle logo is a PNG")
            .into_rgba8();
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [png.width() as usize, png.height() as usize],
                png.as_raw(),
            );
            self.logo = Some(ui.ctx().load_texture(
                "onboarding-togle-logo",
                image,
                egui::TextureOptions::LINEAR,
            ));
        }
        let fonts = Fonts(ui.fonts(|fonts| {
            fonts
                .definitions()
                .families
                .contains_key(&egui::FontFamily::Name(DISPLAY.into()))
        }));
        header(
            ui,
            self.logo.as_ref().expect("onboarding logo loaded"),
            brand,
            fonts,
        );
        let colors = palette(ui.visuals());
        let width = ui.available_width();
        let gutter = (width / 23.0).clamp(13.0, 22.0);
        let card_width = (width - 2.0 * gutter).clamp(210.0, 460.0);
        let padding = (width / 20.0).clamp(20.0, 36.0);
        let top = match screen {
            Screen::SignIn { .. } => {
                32.0 + (ui.ctx().content_rect().height() * 0.06).clamp(8.0, 70.0)
            }
            Screen::Pair { .. } => 26.0,
        };
        let mut action = None;
        egui::ScrollArea::vertical()
            .id_salt("phone-first-use")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(top);
                    ui.allocate_ui_with_layout(
                        egui::vec2(card_width, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::Frame::new()
                                .fill(colors.surface)
                                .stroke(egui::Stroke::new(1.0_f32, colors.line))
                                .corner_radius(10)
                                .inner_margin(egui::Margin::same(padding.round() as i8))
                                .show(ui, |ui| {
                                    ui.set_width(card_width - 2.0 * padding.round() - 2.0);
                                    ui.spacing_mut().item_spacing.y = 14.0;
                                    action = match screen {
                                        Screen::SignIn {
                                            configured,
                                            development,
                                            local_mailbox,
                                        } => self.sign_in(
                                            ui,
                                            fonts,
                                            configured,
                                            development,
                                            local_mailbox,
                                            error,
                                        ),
                                        Screen::Pair {
                                            replacement,
                                            back_to_devices,
                                            local_tasks,
                                        } => self.pair(
                                            ui,
                                            fonts,
                                            replacement,
                                            back_to_devices,
                                            local_tasks,
                                            error,
                                        ),
                                    };
                                });
                        },
                    );
                    ui.add_space(26.0 + bottom);
                });
            });
        action
    }

    fn sign_in(
        &mut self,
        ui: &mut egui::Ui,
        fonts: Fonts,
        configured: bool,
        development: bool,
        local_mailbox: bool,
        error: &mut Option<String>,
    ) -> Option<Action> {
        if self.pending == Some(Request::Restore) {
            ui.horizontal(|ui| {
                ui.spinner();
                secondary(ui, fonts, "Opening your account");
            });
            return None;
        }
        if self.restore_failed {
            heading(ui, fonts, "Could not open your account", 24.0);
            show_error(ui, fonts, error.as_deref());
            return button(ui, fonts, "Try again", true, ButtonStyle::Primary)
                .then_some(Action::RetryAccount);
        }
        if !configured {
            if development {
                heading(ui, fonts, "Set up Togle Dev", 30.0);
                secondary(
                    ui,
                    fonts,
                    "To sign in, configure a local or team Dev account service on your computer, then rebuild this app.",
                );
                if button(ui, fonts, "Open setup guide", true, ButtonStyle::Primary) {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(DEV_GUIDE));
                }
            } else {
                heading(ui, fonts, "Sign in to your Togle account", 30.0);
                secondary(
                    ui,
                    fonts,
                    "Togle account sign-in is unavailable in this build.",
                );
            }
            return None;
        }

        let busy = self.pending.is_some();
        let sending = self.pending == Some(Request::EmailCode);
        let code_step = self.sent || sending;
        let title = match (code_step, local_mailbox, development) {
            (true, true, _) => "Check your Dev mailbox",
            (true, false, _) => "Check your email",
            (false, _, true) => "Sign in to Togle Dev",
            _ => "Sign in to your Togle account",
        };
        heading(ui, fonts, title, 30.0);
        let instructions = if code_step && sending {
            format!("Requesting a code for {}…", self.email.trim())
        } else if code_step && local_mailbox {
            "Find your code at http://127.0.0.1:55434 on your computer. After signing in, pair this phone.".into()
        } else if code_step {
            format!("Enter the sign-in code sent to {}.", self.email.trim())
        } else if local_mailbox {
            "Use the same test email on all Dev devices. Your code goes to the Dev mailbox on your computer.".into()
        } else if development {
            "Use the same test email on all Dev devices. After signing in, pair this phone.".into()
        } else {
            "Use your computer’s Togle account. With Togle Pro, you can pair this phone to see your agents.".into()
        };
        secondary(ui, fonts, instructions);
        if code_step {
            let code = input(
                ui,
                fonts,
                "Code",
                "Code from the email",
                "",
                &mut self.code,
                10,
                true,
                !busy,
            );
            if self.focus_code && !busy {
                code.request_focus();
                self.focus_code = false;
            }
            if code.changed() {
                self.code.retain(|character| character.is_ascii_digit());
                *error = None;
                self.resent = false;
            }
            show_error(ui, fonts, error.as_deref());
            if self.resent {
                secondary(ui, fonts, "A new code is on its way.");
            }
            let label = if self.pending == Some(Request::VerifyCode) {
                "Signing in…"
            } else {
                "Sign in"
            };
            let enabled = !busy && !self.code.is_empty();
            if submitted(ui, fonts, label, enabled, &code) {
                if self.code.len() < 6 {
                    *error = Some("Enter the full code from your email.".into());
                } else {
                    return Some(Action::VerifyCode(
                        self.email.trim().into(),
                        std::mem::take(&mut self.code),
                    ));
                }
            }
            let mut action = None;
            ui.horizontal_wrapped(|ui| {
                if button(
                    ui,
                    fonts,
                    if sending {
                        "Sending code…"
                    } else {
                        "Resend code"
                    },
                    !busy,
                    ButtonStyle::Link,
                ) {
                    action = self.send_code(error);
                }
                if button(ui, fonts, "Use another address", !busy, ButtonStyle::Link) {
                    self.sent = false;
                    self.focus_code = false;
                    self.code = Default::default();
                    self.resent = false;
                    *error = None;
                }
            });
            return action;
        }

        let email = input(
            ui,
            fonts,
            "Email",
            "Email address",
            "you@example.com",
            &mut self.email,
            254,
            false,
            !busy,
        );
        if email.changed() {
            *error = None;
        }
        show_error(ui, fonts, error.as_deref());
        if submitted(
            ui,
            fonts,
            "Email me a code",
            !busy && !self.email.trim().is_empty(),
            &email,
        ) {
            return self.send_code(error);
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

    fn pair(
        &mut self,
        ui: &mut egui::Ui,
        fonts: Fonts,
        replacement: bool,
        back_to_devices: bool,
        local_tasks: bool,
        error: &mut Option<String>,
    ) -> Option<Action> {
        let busy = self.pending == Some(Request::Pair);
        heading(
            ui,
            fonts,
            if replacement {
                "Reconnect this phone"
            } else {
                "Connect this phone"
            },
            20.0,
        );
        if busy {
            ui.horizontal(|ui| {
                ui.spinner();
                secondary(ui, fonts, "Connecting…");
            });
            secondary(
                ui,
                fonts,
                "Approve this phone on your computer when prompted.",
            );
            return None;
        }

        if !self.show_invitation {
            secondary(
                ui,
                fonts,
                if replacement {
                    "Open Settings → Devices on the replacement computer to approve this phone."
                } else {
                    "On your paired computer, open Togle and choose Add device."
                },
            );
            show_error(ui, fonts, error.as_deref());
            if button(ui, fonts, "Paste invitation", true, ButtonStyle::Primary) {
                self.show_invitation = true;
                self.focus_invitation = true;
                *error = None;
            }
        } else {
            secondary(
                ui,
                fonts,
                "On your computer, choose Copy invitation below the QR code, then paste it here.",
            );
            let name = input(
                ui,
                fonts,
                "Device name",
                "Device name",
                "",
                &mut self.name,
                60,
                false,
                true,
            );
            let invitation = input(
                ui,
                fonts,
                "Pairing invitation",
                "Pairing invitation",
                "",
                &mut self.invitation,
                1200,
                true,
                true,
            );
            if self.focus_invitation {
                invitation.request_focus();
                self.focus_invitation = false;
            }
            if name.changed() || invitation.changed() {
                *error = None;
            }
            show_error(ui, fonts, error.as_deref());
            let enabled = !self.name.trim().is_empty() && !self.invitation.trim().is_empty();
            if submitted(ui, fonts, "Use invitation", enabled, &invitation) {
                return Some(Action::Pair(
                    std::mem::take(&mut self.invitation),
                    self.name.clone(),
                ));
            }
            if button(ui, fonts, "Back", true, ButtonStyle::Link) {
                self.show_invitation = false;
                self.invitation = Default::default();
                *error = None;
            }
        }
        if back_to_devices && button(ui, fonts, "Back to devices", true, ButtonStyle::Link) {
            self.paired();
            return Some(Action::BackToDevices);
        }
        if local_tasks
            && !self.show_invitation
            && button(ui, fonts, "Tasks on this phone", true, ButtonStyle::Link)
        {
            return Some(Action::OpenTasks);
        }
        None
    }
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

#[derive(Clone, Copy)]
struct Fonts(bool);

impl Fonts {
    fn id(self, family: &'static str, size: f32) -> egui::FontId {
        if self.0 {
            egui::FontId::new(size, egui::FontFamily::Name(family.into()))
        } else {
            egui::FontId::proportional(size)
        }
    }
}

fn register_fonts(ctx: &egui::Context) {
    let mut fonts = ctx.fonts(|fonts| fonts.definitions().clone());
    let fallback = fonts.families[&egui::FontFamily::Proportional].clone();
    for (name, bytes) in [
        (
            BODY,
            include_bytes!(
                "../../../../mobile/android/app/src/main/assets/fonts/Togle-Text-Regular.ttf"
            )
            .as_slice(),
        ),
        (
            SEMIBOLD,
            include_bytes!(
                "../../../../mobile/android/app/src/main/assets/fonts/Togle-Text-Semibold.ttf"
            )
            .as_slice(),
        ),
        (
            BOLD,
            include_bytes!(
                "../../../../mobile/android/app/src/main/assets/fonts/Togle-Text-Bold.ttf"
            )
            .as_slice(),
        ),
        (
            DISPLAY,
            include_bytes!(
                "../../../../mobile/android/app/src/main/assets/fonts/Togle-Display-Bold.ttf"
            )
            .as_slice(),
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), egui::FontData::from_static(bytes).into());
        let mut names = vec![name.to_owned()];
        names.extend(fallback.iter().cloned());
        fonts
            .families
            .insert(egui::FontFamily::Name(name.into()), names);
    }
    ctx.set_fonts(fonts);
}

fn header(ui: &mut egui::Ui, logo: &egui::TextureHandle, brand: &str, fonts: Fonts) {
    let colors = palette(ui.visuals());
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 60.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0, colors.surface);
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        egui::Stroke::new(1.0_f32, colors.line),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.horizontal(|ui| {
            ui.add_space(13.0);
            ui.allocate_ui_with_layout(
                egui::vec2(rect.width() - 26.0, rect.height()),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.image((logo.id(), egui::vec2(32.0, 32.0)));
                    ui.label(
                        egui::RichText::new(brand)
                            .font(fonts.id(DISPLAY, 23.0))
                            .color(colors.ink),
                    );
                },
            );
        });
    });
}

fn heading(ui: &mut egui::Ui, fonts: Fonts, title: &str, size: f32) {
    let colors = palette(ui.visuals());
    let heading = ui.label(
        egui::RichText::new(title)
            .font(fonts.id(DISPLAY, size))
            .color(colors.ink),
    );
    ui.ctx().accesskit_node_builder(heading.id, |node| {
        node.set_role(egui::accesskit::Role::Heading);
        node.set_label(title);
        node.clear_value();
    });
}

fn secondary(ui: &mut egui::Ui, fonts: Fonts, text: impl Into<String>) {
    let colors = palette(ui.visuals());
    ui.label(
        egui::RichText::new(text.into())
            .font(fonts.id(BODY, 13.0))
            .color(colors.muted)
            .line_height(Some(20.0)),
    );
}

fn show_error(ui: &mut egui::Ui, fonts: Fonts, error: Option<&str>) {
    if let Some(error) = error {
        let response = ui.label(
            egui::RichText::new(error)
                .font(fonts.id(BODY, 13.0))
                .color(palette(ui.visuals()).danger)
                .line_height(Some(19.0)),
        );
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_role(egui::accesskit::Role::Alert);
            node.set_label(error);
            node.clear_value();
            node.set_live(egui::accesskit::Live::Assertive);
        });
    }
}

fn input(
    ui: &mut egui::Ui,
    fonts: Fonts,
    label: &str,
    accessibility_label: &str,
    hint: &str,
    value: &mut String,
    max_chars: usize,
    private: bool,
    enabled: bool,
) -> egui::Response {
    let colors = palette(ui.visuals());
    let id = ui.make_persistent_id(("phone-account-input", accessibility_label));
    let focused = ui.memory(|memory| memory.has_focus(id));
    ui.label(
        egui::RichText::new(label)
            .font(fonts.id(SEMIBOLD, 13.0))
            .color(colors.ink),
    );
    ui.spacing_mut().item_spacing.y -= 7.0;
    let response = egui::Frame::new()
        .stroke(egui::Stroke::new(
            1.0_f32,
            if focused { colors.accent } else { colors.line },
        ))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(12, 0))
        .show(ui, |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                ui.add_sized(
                    [ui.available_width(), 46.0],
                    egui::TextEdit::singleline(value)
                        .id(id)
                        .hint_text(egui::RichText::new(hint).color(colors.muted))
                        .font(fonts.id(BODY, 16.0))
                        .text_color(colors.ink)
                        .frame(false)
                        .password(private)
                        .char_limit(max_chars),
                )
            })
            .inner
        })
        .inner;
    ui.spacing_mut().item_spacing.y += 7.0;
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(accessibility_label));
    response
}

#[derive(Clone, Copy)]
enum ButtonStyle {
    Primary,
    Link,
}

fn button(ui: &mut egui::Ui, fonts: Fonts, title: &str, enabled: bool, style: ButtonStyle) -> bool {
    let colors = palette(ui.visuals());
    let (ink, fill) = match style {
        ButtonStyle::Primary if enabled => (colors.bg, colors.ink),
        ButtonStyle::Primary => (colors.muted, colors.raised),
        ButtonStyle::Link => (
            if enabled { colors.accent } else { colors.muted },
            egui::Color32::TRANSPARENT,
        ),
    };
    let primary = matches!(style, ButtonStyle::Primary);
    let button = egui::Button::new(
        egui::RichText::new(title)
            .font(fonts.id(BOLD, 14.0))
            .color(ink),
    )
    .min_size(egui::vec2(
        if primary { ui.available_width() } else { 0.0 },
        48.0,
    ))
    .frame(primary)
    .fill(fill)
    .corner_radius(10);
    ui.add_enabled(enabled, button).clicked()
}

fn submitted(
    ui: &mut egui::Ui,
    fonts: Fonts,
    title: &str,
    enabled: bool,
    editor: &egui::Response,
) -> bool {
    button(ui, fonts, title, enabled, ButtonStyle::Primary)
        || (enabled && editor.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        context: egui::Context,
        forms: Forms,
        error: Option<String>,
        paired_screen: bool,
    }

    impl Fixture {
        fn new(paired_screen: bool) -> Self {
            let context = egui::Context::default();
            context.enable_accesskit();
            let mut fixture = Self {
                context,
                forms: Forms::new("Fixture phone"),
                error: None,
                paired_screen,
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
                                back_to_devices: false,
                                local_tasks: false,
                            }
                        } else {
                            Screen::SignIn {
                                configured: true,
                                development: true,
                                local_mailbox: false,
                            }
                        };
                        action = self
                            .forms
                            .show(ui, "Togle Dev", screen, 0.0, &mut self.error);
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
            (text.galley.text() == label).then(|| {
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
        assert!(phone.has_text("Togle Dev"));
        assert!(phone.has_text("Sign in to Togle Dev"));
        assert_eq!(
            field(&phone.draw(Vec::new()).0, "Email address").role(),
            egui::accesskit::Role::TextInput
        );
        let context = &phone.context;
        assert!(context.fonts(|fonts| {
            fonts
                .definitions()
                .families
                .contains_key(&egui::FontFamily::Name(DISPLAY.into()))
        }));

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

    #[test]
    fn opens_pairing_fields_and_waits_for_the_existing_computer_approval() {
        let mut phone = Fixture::new(true);
        assert!(phone.has_text("Connect this phone"));
        assert!(phone.tap("Paste invitation").is_none());
        assert!(phone.has_text("Device name"));
        assert!(phone.has_text("Pairing invitation"));
        assert!(phone.tap("Use invitation").is_none());
        phone.forms.invitation = Zeroizing::new("fixture-only invitation".into());
        let frame = phone.draw(Vec::new()).0;
        let invitation = field(&frame, "Pairing invitation");
        assert_eq!(invitation.role(), egui::accesskit::Role::PasswordInput);
        assert_ne!(invitation.value(), Some("fixture-only invitation"));
        assert!(
            matches!(phone.tap("Use invitation"), Some(Action::Pair(invitation, name))
            if invitation.as_str() == "fixture-only invitation" && name == "Fixture phone")
        );
        phone.forms.started(Request::Pair);
        assert!(phone.has_text("Approve this phone on your computer when prompted."));
        assert!(!phone.has_text("Use invitation"));

        phone.forms.finished(true);
        phone.error = Some("The managing computer declined the invitation".into());
        assert!(phone.has_text("The managing computer declined the invitation"));
        assert!(phone.has_text("Use invitation"));
        assert!(phone.forms.invitation.is_empty());
    }
}
