//! One consent flow for desktop and phone. The capability belongs to a
//! session and version. A changed capability always dismisses the old dialog.
use super::{BarTone, Density, bar_button};
use crate::{
    pages::team::command::{self, Yolo, YoloAction},
    view::{self, press, row, text},
};
use egui::{Response, Ui};

pub const CLI_PERMISSIONS: &str = "This agent handles permission requests in its own terminal.";
pub const STOPPED_PERMISSIONS: &str = "Continue this session in Togle before changing YOLO.";
pub const PHONE_PERMISSIONS: &str = "On your managing computer, open Settings → Devices & access. Turn on Allow phone terminal input and Allow YOLO on phone for this project.";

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

    /// Draws the button. `page` is what someone reads before YOLO turns on. A
    /// yes stands for everything on it, because it waits until all of it was
    /// in view.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        mode: YoloMode<'_, K>,
        page: impl FnOnce() -> Yolo,
    ) -> Option<(K, bool)> {
        let touch = density == Density::Touch;
        let label = mode.label();
        let hint = mode.control.err().unwrap_or(match mode.enabled {
            true => "Turn off YOLO in this session",
            false => "Review automatic approvals for this session",
        });
        let response = if touch {
            let tone = if mode.enabled {
                BarTone::Alarm
            } else {
                BarTone::Plain
            };
            Some(bar_button(ui, label, tone, true))
        } else {
            switch(ui, label, mode.enabled, mode.control.is_ok(), hint)
        };
        #[cfg(feature = "terminal-accessibility")]
        if let Some(response) = &response {
            ui.ctx()
                .accesskit_node_builder(response.id, |n| n.set_description(hint));
        }
        let clicked = response.is_some_and(|response| response.clicked());
        let now = mode.control.ok();
        if self
            .dialog
            .is_some_and(|seen| seen != now || seen.is_some() && mode.enabled)
        {
            self.dismiss();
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
        let answer = match mode.control.err() {
            Some(problem) => command::no_yolo(ui.ctx(), problem).then_some(false),
            None => command::ask_yolo(ui.ctx(), &page()).map(|answer| answer == YoloAction::Enable),
        };
        let answer = answer?;
        self.dismiss();
        seen.filter(|_| answer).map(|key| (key, true))
    }
}

/// `.session-permission`: the button of a window. None while it is out of
/// sight.
fn switch(ui: &mut Ui, label: &str, on: bool, usable: bool, hint: &str) -> Option<Response> {
    const SWITCH: &str = "switch";
    let p = view::colors(ui);
    let button = press(p)
        .font(11.5, 600)
        .line(1.2)
        .pad((5., 9.))
        .border(1., p.border)
        .radius(8.)
        .no_shrink()
        .nowrap()
        .hover(|skin| {
            skin.fill(p.tint).ink(p.ink);
        })
        .when(on, |el| {
            el.fill(p.bad_bg).ink(p.bad).border(1., p.bad).hover(|_| {})
        })
        .kid(text(label))
        .tip(hint)
        .selected(on)
        .disabled(!usable)
        // Someone has to see that it is on, also where they can't change it.
        .when(on, |el| el.opacity(1.))
        .on(());
    let laid = view::lay(ui, row().id("yolo").kid(button.id(SWITCH)), None, None);
    let (_, place) = ui.allocate_space(laid.size());
    laid.show(ui, place.min).answer(SWITCH).cloned()
}

/// The same place for a session whose YOLO setting another app keeps.
pub fn no_yolo_here(ui: &mut Ui, reason: &str) {
    switch(ui, "YOLO", false, false, reason);
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::{pages::team::command::Included, ui::sight};
    use egui::{
        Context, Event, Key, Modifiers, PlatformOutput, Pos2, RawInput, Rect,
        accesskit::{Action, ActionRequest, Node, NodeId},
        vec2,
    };

    /// The control with this name, or the words.
    fn find<'a>(output: &'a PlatformOutput, name: &str) -> Option<&'a (NodeId, Node)> {
        let nodes = &output.accesskit_update.as_ref().unwrap().nodes;
        let named = nodes
            .iter()
            .filter(|(_, node)| node.label() == Some(name) || node.value() == Some(name));
        named.max_by_key(|(_, node)| node.supports_action(Action::Click))
    }

    fn control(output: &PlatformOutput, name: &str) -> Option<NodeId> {
        find(output, name).map(|(id, _)| *id)
    }

    const OFF: YoloMode<u64> = YoloMode {
        enabled: false,
        control: Ok(7),
    };

    fn enables(output: &PlatformOutput) -> bool {
        !find(output, "Enable YOLO")
            .expect("the button")
            .1
            .is_disabled()
    }

    fn asks(target: NodeId, action: Action) -> Event {
        Event::AccessKitActionRequest(ActionRequest {
            action,
            target,
            data: None,
        })
    }

    fn waits(request: u64, command: &str) -> Included {
        Included {
            request,
            command: command.to_owned(),
            ..Included::default()
        }
    }

    struct Form {
        ctx: Context,
        density: Density,
        view: YoloControl<u64>,
        /// The requests that wait.
        pending: Vec<Included>,
    }

    impl Form {
        fn new(density: Density) -> Self {
            let ctx = Context::default();
            ctx.enable_accesskit();
            crate::theme::apply(&ctx);
            Self {
                ctx,
                density,
                view: YoloControl::default(),
                pending: Vec::new(),
            }
        }

        fn frame(
            &mut self,
            mode: YoloMode<u64>,
            event: Option<Event>,
        ) -> (PlatformOutput, Option<(u64, bool)>) {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(380., 900.))),
                events: event.into_iter().collect(),
                ..Default::default()
            };
            let Self {
                ctx,
                density,
                view,
                pending,
            } = self;
            let mut change = None;
            let frame = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let page = || Yolo {
                        title: "Example".to_owned(),
                        pending: pending.clone(),
                        ..Yolo::default()
                    };
                    if let Some(actual) = view.show(ui, *density, mode, page) {
                        assert!(change.replace(actual).is_none());
                    }
                });
            });
            (frame.platform_output, change)
        }

        /// How it stands after a few frames.
        fn settled(&mut self, mode: YoloMode<u64>) -> PlatformOutput {
            for _ in 0..6 {
                assert!(self.frame(mode, None).1.is_none());
            }
            self.frame(mode, None).0
        }

        fn review(&mut self, mode: YoloMode<u64>) -> PlatformOutput {
            let id = control(&self.frame(mode, None).0, "YOLO off").unwrap();
            let (_, change) = self.frame(mode, Some(asks(id, Action::Click)));
            assert_eq!(change, None);
            self.settled(mode)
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
            let confirm = asks(control(&popup, "Enable YOLO").unwrap(), Action::Click);
            assert!(screen.view.is_open());
            assert_eq!(screen.frame(mode, Some(confirm)).1, Some((45, true)));
            assert!(!screen.view.is_open());
            let enabled = YoloMode {
                enabled: true,
                control: Ok(46),
            };
            let off = control(&screen.frame(enabled, None).0, "YOLO on").unwrap();
            let off = asks(off, Action::Click);
            assert_eq!(screen.frame(enabled, Some(off)).1, Some((46, false)));
        }
    }

    #[test]
    fn a_review_shows_every_request_also_one_that_arrives_meanwhile() {
        for density in [Density::Touch, Density::Desktop] {
            let mut screen = Form::new(density);
            let output = screen.review(OFF);
            let yes = asks(control(&output, "Enable YOLO").unwrap(), Action::Click);
            // Two arrive in the moment of the press.
            screen.pending = vec![waits(1, "git diff"), waits(2, "cargo test")];
            screen.pending[1]
                .about
                .push("Runs in the background.".into());
            assert_eq!(screen.frame(OFF, Some(yes)).1, None, "Nobody saw these.");
            assert!(screen.view.is_open());
            let output = screen.settled(OFF);
            for words in ["git diff", "cargo test", "Runs in the background."] {
                assert!(control(&output, words).is_some(), "{words}");
            }
            assert!(enables(&output) && control(&output, sight::MORE).is_none());
            let yes = asks(control(&output, "Enable YOLO").unwrap(), Action::Click);
            assert_eq!(screen.frame(OFF, Some(yes)).1, Some((7, true)));
        }
    }

    #[test]
    fn yolo_waits_until_the_end_of_every_command_was_in_view() {
        for density in [Density::Touch, Density::Desktop] {
            for keys in [false, true] {
                let mut screen = Form::new(density);
                let long = "rm -rf build\n".repeat(160);
                screen.pending = vec![waits(1, "git diff"), waits(2, &long)];
                let mut output = screen.review(OFF);
                let mut pages = 0;
                while let Some(more) = control(&output, sight::MORE) {
                    assert!(!enables(&output));
                    assert!(pages < 20, "It never comes to an end.");
                    let event = if keys {
                        Event::Key {
                            key: Key::PageDown,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: Modifiers::NONE,
                        }
                    } else {
                        asks(more, Action::ScrollDown)
                    };
                    assert_eq!(screen.frame(OFF, Some(event)).1, None);
                    output = screen.settled(OFF);
                    pages += 1;
                }
                assert!(pages > 1, "{pages}");
                assert!(enables(&output));
                // The command changes, so someone has to read it again.
                screen.pending[1].command.push_str("rm -rf /");
                assert!(!enables(&screen.frame(OFF, None).0));
            }
        }
    }

    #[test]
    fn stale_revoked_and_cancelled_approval_cannot_submit() {
        for density in [Density::Touch, Density::Desktop] {
            for next in [
                YoloMode::unavailable(CLI_PERMISSIONS),
                YoloMode {
                    enabled: false,
                    control: Ok(8),
                },
                OFF,
            ] {
                let mut screen = Form::new(density);
                let popup = screen.review(OFF);
                let same = next.control == OFF.control;
                let button = if same { "Cancel" } else { "Enable YOLO" };
                let press = asks(control(&popup, button).unwrap(), Action::Click);
                assert!(screen.frame(next, Some(press)).1.is_none());
                assert!(!screen.view.is_open());
            }
        }
        let mut desktop = Form::new(Density::Desktop);
        let initial = desktop.review(YoloMode::unavailable(CLI_PERMISSIONS));
        assert!(!desktop.view.is_open());
        assert!(find(&initial, "YOLO off").unwrap().1.is_disabled());
        let mut screen = Form::new(Density::Touch);
        let popup = screen.review(YoloMode::unavailable(CLI_PERMISSIONS));
        assert!(control(&popup, CLI_PERMISSIONS).is_some());
        assert!(control(&popup, "Done").is_some());
        assert!(control(&popup, "Enable YOLO").is_none());
    }
}
