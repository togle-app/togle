//! A conversation that Togle does not run: where it is open now, and the way
//! to go on with it here.
use eframe::egui::Ui;
use togle_native_terminal::ui::{BannerButton, banner, foot_problem, page::SmallStyle};
use togle_session::{Outside, Session};

pub(crate) fn can_return(session: &Session, has_screen: bool) -> bool {
    !session.scheduled_run() && (!session.elsewhere() || has_screen)
}

/// What a person wants done with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Go {
    /// Opens it here.
    Here,
    /// Shows what a takeover does, or hides that again.
    Ask(bool),
    TakeOver,
    /// Shows what was said, without the agent.
    Read,
}

/// What stands where the terminal of an agent goes while it has none.
pub(crate) struct Vacancy {
    pub text: String,
    pub problem: Option<String>,
    /// It is on its way.
    pub busy: bool,
    pub buttons: Vec<BannerButton<'static, Go>>,
}

pub(super) struct Banner<'a> {
    pub session: &'a Session,
    pub continues: bool,
    /// The host can move it here from its terminal.
    pub moves: bool,
    /// Someone wants that, and reads what it does.
    pub asked: bool,
    /// It is on its way.
    pub opening: bool,
    pub problem: Option<&'a str>,
}

const GONE: &str = "The folder of this conversation is gone, so it can’t continue here.";
const WINDOW: &str = "Read-only history. No terminal is verified for this conversation.";
const TERMINAL: &str =
    "It runs in a terminal. Take over ends it there and opens the same conversation here.";

impl Banner<'_> {
    fn agent(&self) -> &'static str {
        super::provider(self.session).label()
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

    fn asks(&self) -> String {
        let agent = self.agent();
        format!(
            "This ends the {agent} running in its terminal and opens the same conversation here."
        )
    }

    fn content(&self) -> Option<(String, Vec<BannerButton<'static, Go>>)> {
        let outside = self.session.outside?;
        let agent = self.agent();
        let here = |label| {
            let label = if self.opening { "Opening…" } else { label };
            vec![self.button(label, SmallStyle::Main, Go::Here)]
        };
        Some(match outside {
            Outside::Saved if !self.continues => (GONE.into(), Vec::new()),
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
                    self.asks(),
                    vec![
                        self.button(take, SmallStyle::Main, Go::TakeOver),
                        self.button("Cancel", SmallStyle::Quiet, Go::Ask(false)),
                    ],
                )
            }
            Outside::Terminal if self.moves => (
                TERMINAL.into(),
                vec![self.button("Take over", SmallStyle::Plain, Go::Ask(true))],
            ),
            Outside::Terminal | Outside::Window => (WINDOW.into(), Vec::new()),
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
        let pressed = banner(ui, "outside", &text, buttons);
        if let Some(problem) = self.problem {
            foot_problem(ui, problem);
        }
        ui.add_space(9.);
        pressed
    }

    /// The same in the pane of the terminal. The agent opens there by itself
    /// when someone selects it, so the words are about what keeps it away.
    pub fn vacancy(&self) -> Vacancy {
        let agent = self.agent();
        if self.opening {
            return Vacancy {
                text: if self.asked {
                    format!("Taking over {agent}…")
                } else {
                    opening(agent)
                },
                problem: None,
                busy: true,
                buttons: Vec::new(),
            };
        }
        let main = |label, go| self.button(label, SmallStyle::Main, go);
        let read = self.button("Read the conversation", SmallStyle::Plain, Go::Read);
        let (text, first) = match self.session.outside {
            Some(Outside::Terminal) if self.moves && self.asked => {
                let cancel = self.button("Cancel", SmallStyle::Plain, Go::Ask(false));
                return Vacancy {
                    text: self.asks(),
                    problem: self.problem.map(str::to_owned),
                    busy: false,
                    buttons: vec![main("End it and take over", Go::TakeOver), cancel],
                };
            }
            Some(Outside::Terminal) if self.moves => {
                (TERMINAL.into(), Some(main("Take over", Go::Ask(true))))
            }
            Some(Outside::Terminal | Outside::Window) => (WINDOW.into(), None),
            Some(Outside::Saved) if !self.continues => (GONE.into(), None),
            _ if !self.continues => ("This conversation can’t continue here.".into(), None),
            _ if self.problem.is_some() => (
                format!("{agent} did not open."),
                Some(main("Try again", Go::Here)),
            ),
            _ => (
                format!("{agent} is not running."),
                Some(main("Continue", Go::Here)),
            ),
        };
        Vacancy {
            text,
            problem: self.problem.map(str::to_owned),
            busy: false,
            buttons: first.into_iter().chain([read]).collect(),
        }
    }
}

/// Stands in the pane until the agent draws its screen.
pub(crate) fn opening(agent: &str) -> String {
    format!("Opening {agent}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        serde_json::from_value(serde_json::json!({
            "id": 7, "pid": 0, "folder": "/work/project", "ended": true, "label": "Fix the menu",
            "cli": {"id": "claude", "name": "Default", "provider": "claude"},
        }))
        .unwrap()
    }

    fn banner(session: &Session) -> Banner<'_> {
        Banner {
            session,
            continues: true,
            moves: true,
            asked: false,
            opening: false,
            problem: None,
        }
    }

    #[test]
    fn external_readonly_has_no_terminal_navigation_without_a_screen() {
        let mut row = session();
        for kind in [Outside::Window, Outside::Terminal] {
            row.outside = Some(kind);
            assert!(!can_return(&row, false));
            assert!(can_return(&row, true));
        }
        row.outside = None;
        assert!(can_return(&row, false));
    }

    #[test]
    fn each_place_has_its_own_words() {
        let mut session = session();
        let mut shown = |outside, waiting, set: &dyn Fn(&mut Banner<'_>)| {
            session.outside = Some(outside);
            session.waiting = waiting;
            let mut banner = banner(&session);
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
            assert_eq!(
                text,
                "Read-only history. No terminal is verified for this conversation."
            );
            assert!(buttons.is_empty());
        }

        let (text, buttons) = shown(Outside::Background, 1, &plain);
        assert!(text.contains(", and waits for you. Open its screen here"));
        assert_eq!(buttons, [("Open here", true, Go::Here)]);
        let (text, buttons) = shown(Outside::Background, 0, &|line| line.continues = false);
        assert_eq!(text, "It runs in the background.");
        assert!(buttons.is_empty());
    }

    #[test]
    fn stopped_profiles_get_the_same_continue_action_in_the_terminal() {
        for provider in togle_session::Provider::ALL {
            let mut row = session();
            row.cli.as_mut().unwrap().provider = provider;
            row.can_resume = true;
            let mut line = banner(&row);
            line.continues = row.can_resume;
            let vacancy = line.vacancy();
            let next = vacancy.buttons.first().unwrap();
            assert_eq!((next.label, next.action), ("Continue", Go::Here));
            line.continues = false;
            assert!(!line.vacancy().buttons.iter().any(|b| b.action == Go::Here));
        }
    }

    #[test]
    fn the_terminal_says_what_keeps_its_agent_away() {
        let mut session = session();
        let mut shown = |outside, set: &dyn Fn(&mut Banner<'_>)| {
            session.outside = outside;
            let mut banner = banner(&session);
            set(&mut banner);
            let vacancy = banner.vacancy();
            let buttons: Vec<_> = vacancy.buttons.iter().map(|b| b.action).collect();
            (vacancy.text, vacancy.busy, buttons)
        };
        let plain = |_: &mut Banner<'_>| {};
        for outside in [None, Some(Outside::Saved), Some(Outside::Background)] {
            let opening = shown(outside, &|line| line.opening = true);
            assert_eq!(opening, ("Opening Claude Code…".into(), true, vec![]));
            let (text, _, buttons) = shown(outside, &plain);
            assert_eq!(text, "Claude Code is not running.");
            assert_eq!(buttons, [Go::Here, Go::Read]);
            let (text, _, buttons) = shown(outside, &|line| line.problem = Some("Sign in first."));
            assert_eq!(text, "Claude Code did not open.");
            assert_eq!(buttons, [Go::Here, Go::Read]);
            // Nothing offers what cannot work.
            let (_, _, buttons) = shown(outside, &|line| line.continues = false);
            assert_eq!(buttons, [Go::Read]);
        }
        let (_, _, buttons) = shown(Some(Outside::Terminal), &plain);
        assert_eq!(buttons, [Go::Ask(true), Go::Read]);
        // Nothing ends a program in someone's terminal without this question.
        let (text, _, buttons) = shown(Some(Outside::Terminal), &|line| line.asked = true);
        assert!(text.starts_with("This ends the Claude Code running in its terminal"));
        assert_eq!(buttons, [Go::TakeOver, Go::Ask(false)]);
        let (_, _, buttons) = shown(Some(Outside::Window), &plain);
        assert_eq!(buttons, [Go::Read]);
    }
}
