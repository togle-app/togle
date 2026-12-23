//! One consent flow for desktop and phone. The capability belongs to a
//! session and version. A changed capability always dismisses the old dialog.
use super::{
    Answer, Answers, BarTone, Density, bar_button, dialog,
    page::{ButtonStyle, Words, button},
};
use crate::theme::{palette, semibold};
use egui::{Button, RichText, Ui, vec2};

pub const CLI_PERMISSIONS: &str = "This agent handles permission requests in its own terminal.";
pub const STOPPED_PERMISSIONS: &str = "Continue this session in Togle before changing YOLO.";
pub const PHONE_PERMISSIONS: &str = "On your managing computer, open Devices in Settings. Allow Terminal and session YOLO for this phone and project.";

#[derive(Clone, Copy)]
pub struct YoloMode<'a, K> {
    pub enabled: bool,
    /// What changes it, or why this device can't.
    pub control: Result<K, &'a str>,
}

impl<'a, K> YoloMode<'a, K> {
    /// The words on its button.
    pub fn label(&self) -> &'static str {
        if self.enabled { "YOLO on" } else { "YOLO off" }
    }

    pub fn unavailable(reason: &'a str) -> Self {
        Self {
            enabled: false,
            control: Err(reason),
        }
    }
}

#[derive(Clone, Copy)]
pub struct YoloControl<K> {
    /// The version that someone looks at, or nothing when it can't change.
    dialog: Option<Option<K>>,
}

impl<K> Default for YoloControl<K> {
    fn default() -> Self {
        Self { dialog: None }
    }
}

impl<K: Copy + Eq> YoloControl<K> {
    pub fn is_open(&self) -> bool {
        self.dialog.is_some()
    }
    pub fn dismiss(&mut self) {
        self.dialog = None;
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        mode: YoloMode<'_, K>,
        session: &str,
    ) -> Option<(K, bool)> {
        let touch = density == Density::Touch;
        let colors = palette(ui.visuals());
        let label = mode.label();
        let hint = mode
            .control
            .err()
            .unwrap_or("YOLO approves eligible actions. Sign-ins and questions still need you.");
        let response = if touch {
            let tone = if mode.enabled {
                BarTone::Alarm
            } else {
                BarTone::Plain
            };
            bar_button(ui, label, tone, true)
        } else {
            let mut text = RichText::new(label).font(semibold(11.5));
            if mode.enabled {
                text = text.color(colors.danger);
            }
            let button = Button::new(text).min_size(vec2(72., 26.));
            ui.add_enabled(mode.control.is_ok(), button)
                .on_disabled_hover_text(hint)
        };
        #[cfg(feature = "terminal-accessibility")]
        ui.ctx()
            .accesskit_node_builder(response.id, |n| n.set_description(hint));
        let now = mode.control.ok();
        if self
            .dialog
            .is_some_and(|seen| seen != now || seen.is_some() && mode.enabled)
        {
            self.dismiss();
        }
        let clicked = response.clicked();
        if !touch {
            response.on_hover_text(hint);
        }
        if clicked && (touch || mode.control.is_ok()) {
            if let Ok(key) = mode.control
                && mode.enabled
            {
                self.dismiss();
                return Some((key, false));
            }
            self.dialog = Some(now);
        }
        let seen = self.dialog?;
        let id = ui.make_persistent_id("session-yolo");
        let modal = dialog(ui.ctx(), id, density, |ui| {
            review(ui, density, mode.control.err(), session)
        });
        let closed = modal.should_close();
        if closed || modal.inner.is_some() {
            self.dismiss();
            if !closed
                && modal.inner == Some(true)
                && let Some(key) = seen
            {
                return Some((key, true));
            }
        }
        None
    }
}

/// What YOLO allows, or why it isn't available. Returns the answer.
fn review(ui: &mut Ui, density: Density, problem: Option<&str>, session: &str) -> Option<bool> {
    if let Some(problem) = problem {
        Words::Heading.show(ui, density, "YOLO mode");
        Words::Note.show(ui, density, problem);
        let done = button(ui, density, "Done", ButtonStyle::Link, true);
        return done.clicked().then_some(false);
    }
    let title = "Enable YOLO for this session?";
    if density == Density::Touch {
        Words::Heading.show(ui, density, title);
        Words::Body.show(ui, density, session);
        Words::Note.show(ui, density, "Togle will approve eligible commands, file access and Claude Code connector calls, including requests already waiting. You’ll still handle sign-ins, questions and prompts that require a person.");
    } else {
        Words::Title.show(ui, density, title);
        Words::Note.show(ui, density, "Togle will approve eligible commands, file access, and Claude Code connector calls in this session, including requests already waiting.");
        Words::Note.show(
            ui,
            density,
            "You’ll still handle sign-ins, questions and prompts that require a person.",
        );
    }
    let answer = Answers::new("Enable YOLO", ButtonStyle::Danger).show(ui, density);
    answer.map(|answer| answer == Answer::Confirm)
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use egui::{
        Context, PlatformOutput,
        accesskit::{Action, ActionRequest, NodeId},
    };

    fn control(output: &PlatformOutput, name: &str) -> Option<NodeId> {
        output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(name) || node.value() == Some(name))
            .map(|(id, _)| *id)
    }

    struct Form {
        ctx: Context,
        density: Density,
        view: YoloControl<u64>,
    }

    impl Form {
        fn new(density: Density) -> Self {
            let ctx = Context::default();
            ctx.enable_accesskit();
            crate::theme::register_fonts(&ctx);
            Self {
                ctx,
                density,
                view: YoloControl::default(),
            }
        }

        fn frame(
            &mut self,
            mode: YoloMode<u64>,
            click: Option<NodeId>,
        ) -> (PlatformOutput, Option<(u64, bool)>) {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(380., 622.),
                )),
                ..Default::default()
            };
            if let Some(target) = click {
                input
                    .events
                    .push(egui::Event::AccessKitActionRequest(ActionRequest {
                        target,
                        action: Action::Click,
                        data: None,
                    }));
            }
            let mut change = None;
            let frame = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if let Some(actual) = self.view.show(ui, self.density, mode, "Example") {
                        assert!(change.replace(actual).is_none());
                    }
                });
            });
            (frame.platform_output, change)
        }

        fn review(&mut self, mode: YoloMode<u64>) -> PlatformOutput {
            let id = control(&self.frame(mode, None).0, "YOLO off").unwrap();
            let (_, change) = self.frame(mode, Some(id));
            assert_eq!(change, None);
            self.frame(mode, None).0
        }
    }

    #[test]
    fn a_second_explicit_action_is_required_for_the_exact_current_version() {
        for density in [Density::Desktop, Density::Touch] {
            let mut screen = Form::new(density);
            let mode = YoloMode {
                enabled: false,
                control: Ok(45),
            };
            let popup = screen.review(mode);
            let confirm = control(&popup, "Enable YOLO").unwrap();
            assert!(screen.view.is_open());
            assert_eq!(screen.frame(mode, Some(confirm)).1, Some((45, true)));
            assert!(!screen.view.is_open());
            let enabled = YoloMode {
                enabled: true,
                control: Ok(46),
            };
            let off = control(&screen.frame(enabled, None).0, "YOLO on").unwrap();
            assert_eq!(screen.frame(enabled, Some(off)).1, Some((46, false)));
        }
    }

    #[test]
    fn stale_revoked_and_cancelled_approval_cannot_submit() {
        let mode = YoloMode {
            enabled: false,
            control: Ok(7),
        };
        for density in [Density::Touch, Density::Desktop] {
            for next in [
                YoloMode::unavailable(CLI_PERMISSIONS),
                YoloMode {
                    enabled: false,
                    control: Ok(8),
                },
                mode,
            ] {
                let mut screen = Form::new(density);
                let popup = screen.review(mode);
                let button = control(
                    &popup,
                    if next.control == mode.control {
                        "Cancel"
                    } else {
                        "Enable YOLO"
                    },
                )
                .unwrap();
                assert!(screen.frame(next, Some(button)).1.is_none());
                assert!(!screen.view.is_open());
            }
        }
        let mut desktop = Form::new(Density::Desktop);
        let initial = desktop.review(YoloMode::unavailable(CLI_PERMISSIONS));
        assert!(!desktop.view.is_open());
        assert!(
            initial
                .accesskit_update
                .unwrap()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some("YOLO off") && node.is_disabled())
        );
        let mut screen = Form::new(Density::Touch);
        let popup = screen.review(YoloMode::unavailable(CLI_PERMISSIONS));
        assert!(control(&popup, CLI_PERMISSIONS).is_some());
        assert!(control(&popup, "Done").is_some());
        assert!(control(&popup, "Enable YOLO").is_none());
    }
}
