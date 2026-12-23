//! A conversation that Togle does not run: where it is open now, and the way
//! to go on with it here.
use super::DESKTOP;
use eframe::egui::Ui;
use togle_native_terminal::ui::{
    BannerButton, banner,
    page::{SmallStyle, Words},
};
use togle_session::{Outside, Session};

/// The part of the page that shows it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Chat,
    Terminal,
}

/// What a person wants done with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Go {
    /// Opens it here.
    Here,
    /// Shows what a takeover does, or hides that again.
    Ask(bool),
    TakeOver,
}

pub(super) struct Banner<'a> {
    pub session: &'a Session,
    pub place: Place,
    pub continues: bool,
    /// The host can move it here from its terminal.
    pub moves: bool,
    /// Someone wants that, and reads what it does.
    pub asked: bool,
    /// It is on its way.
    pub opening: bool,
    pub problem: Option<&'a str>,
}

impl Banner<'_> {
    fn agent(&self) -> &'static str {
        let cli = self.session.cli.as_ref();
        cli.map_or("the agent", |cli| cli.provider.label())
    }

    fn button(
        &self,
        label: &'static str,
        style: SmallStyle,
        action: Go,
    ) -> BannerButton<'static, Go> {
        BannerButton {
            label,
            style,
            enabled: !self.opening,
            action,
        }
    }

    fn content(&self) -> Option<(String, Vec<BannerButton<'static, Go>>)> {
        let outside = self.session.outside?;
        let agent = self.agent();
        let here = |label| {
            let label = if self.opening { "Opening…" } else { label };
            vec![self.button(label, SmallStyle::Main, Go::Here)]
        };
        Some(match outside {
            Outside::Saved if !self.continues => (
                "The folder of this conversation is gone, so it can’t continue here.".into(),
                Vec::new(),
            ),
            Outside::Saved if self.place == Place::Terminal => {
                let title = self.session.label.as_deref().unwrap_or(agent);
                let folder = self.session.folder.display();
                (
                    format!("Continue {title} in {folder} to open Terminal."),
                    here("Continue here"),
                )
            }
            Outside::Saved => (
                format!(
                    "Togle is not running this task. Continue it here: it opens as {agent}'s own screen, to answer there."
                ),
                here("Continue here"),
            ),
            Outside::Terminal if self.moves && self.asked => {
                let take = if self.opening {
                    "Taking over…"
                } else {
                    "End it and take over"
                };
                (
                    format!(
                        "This ends the {agent} running in its terminal and opens the same conversation here."
                    ),
                    vec![
                        self.button(take, SmallStyle::Main, Go::TakeOver),
                        self.button("Cancel", SmallStyle::Quiet, Go::Ask(false)),
                    ],
                )
            }
            Outside::Terminal if self.moves => (
                "It runs in a terminal. Take over ends it there and opens the same conversation here.".into(),
                vec![self.button("Take over", SmallStyle::Plain, Go::Ask(true))],
            ),
            Outside::Terminal | Outside::Window => (
                "It runs in its own window, where it is answered.".into(),
                Vec::new(),
            ),
            Outside::Background if self.continues => {
                let waits = if self.session.waiting > 0 {
                    ", and waits for you"
                } else {
                    ""
                };
                (
                    format!(
                        "It runs in the background{waits}. Open its screen here to see it and answer it."
                    ),
                    here("Open here"),
                )
            }
            Outside::Background => ("It runs in the background.".into(), Vec::new()),
        })
    }

    pub fn show(&self, ui: &mut Ui) -> Option<Go> {
        let (text, buttons) = self.content()?;
        let pressed = banner(ui, &text, buttons);
        if let Some(problem) = self.problem {
            Words::Problem.show(ui, DESKTOP, problem);
        }
        ui.add_space(9.);
        pressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_place_has_its_own_words() {
        let mut session: Session = serde_json::from_value(serde_json::json!({
            "id": 7, "pid": 0, "folder": "/work/project", "ended": true, "label": "Fix the menu",
            "cli": {"id": "claude", "name": "Default", "provider": "claude"},
        }))
        .unwrap();
        let mut shown = |outside, waiting, set: &dyn Fn(&mut Banner<'_>)| {
            session.outside = Some(outside);
            session.waiting = waiting;
            let mut banner = Banner {
                session: &session,
                place: Place::Chat,
                continues: true,
                moves: true,
                asked: false,
                opening: false,
                problem: None,
            };
            set(&mut banner);
            let (text, buttons) = banner.content().unwrap();
            let buttons: Vec<_> = buttons
                .iter()
                .map(|button| (button.label, button.enabled, button.action))
                .collect();
            (text, buttons)
        };
        let plain = |_: &mut Banner<'_>| {};
        let (text, buttons) = shown(Outside::Saved, 0, &plain);
        assert_eq!(
            text,
            "Togle is not running this task. Continue it here: it opens as Claude Code's own screen, to answer there."
        );
        assert_eq!(buttons, [("Continue here", true, Go::Here)]);
        let (text, _) = shown(Outside::Saved, 0, &|line| line.place = Place::Terminal);
        assert_eq!(
            text,
            "Continue Fix the menu in /work/project to open Terminal."
        );
        let (text, buttons) = shown(Outside::Saved, 0, &|line| line.continues = false);
        assert!(text.contains("is gone") && buttons.is_empty());
        let (_, buttons) = shown(Outside::Saved, 0, &|line| line.opening = true);
        assert_eq!(buttons, [("Opening…", false, Go::Here)]);

        let (text, buttons) = shown(Outside::Terminal, 0, &plain);
        assert!(text.starts_with("It runs in a terminal. Take over ends it"));
        assert_eq!(buttons, [("Take over", true, Go::Ask(true))]);
        let (text, buttons) = shown(Outside::Terminal, 0, &|line| line.asked = true);
        assert!(text.starts_with("This ends the Claude Code running in its terminal"));
        assert_eq!(
            buttons,
            [
                ("End it and take over", true, Go::TakeOver),
                ("Cancel", true, Go::Ask(false))
            ]
        );
        let (_, buttons) = shown(Outside::Terminal, 0, &|line| {
            (line.asked, line.opening) = (true, true);
        });
        assert_eq!(buttons[0], ("Taking over…", false, Go::TakeOver));
        // An editor's own window, or a host that cannot move it.
        for (outside, moves) in [(Outside::Window, true), (Outside::Terminal, false)] {
            let (text, buttons) = shown(outside, 0, &|line| line.moves = moves);
            assert_eq!(text, "It runs in its own window, where it is answered.");
            assert!(buttons.is_empty());
        }

        let (text, buttons) = shown(Outside::Background, 1, &plain);
        assert!(text.contains(", and waits for you. Open its screen here"));
        assert_eq!(buttons, [("Open here", true, Go::Here)]);
        let (text, buttons) = shown(Outside::Background, 0, &|line| line.continues = false);
        assert_eq!(text, "It runs in the background.");
        assert!(buttons.is_empty());
    }
}
