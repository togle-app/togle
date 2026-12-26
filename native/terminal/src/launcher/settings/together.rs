//! Whether agents that start on this computer get the tools to work with other
//! sessions. The host keeps the choice, and what a session may do with
//! another one stays in "Works with".
use crate::launcher::refresh::{self, Errand, Watch};
use std::time::Duration;
use togle_native_host::Client;
use togle_native_terminal::pages::settings::{Block, Line, Row};
use togle_session::{
    Action, Reply,
    collab::{Request, Response},
};

/// Another window can change it as well.
const AGAIN: Duration = Duration::from_secs(5);
const UNCLEAR: &str = "Togle did not confirm this change. Check it and try again.";

fn tools(on: Option<bool>) -> Action {
    Action::SessionPartners {
        request: Request::Tools { on },
    }
}

#[derive(Default)]
pub(super) struct Together {
    on: Option<bool>,
    /// The choices on their way, in their order.
    line: refresh::Line,
    sent: Vec<(bool, Errand)>,
    generation: u64,
    reads: Watch,
    problem: Option<String>,
}

impl Together {
    /// Stays empty with a host that has no such tools.
    pub fn read(&mut self, client: &mut Client) {
        if self.generation != client.generation() {
            *self = Self {
                generation: client.generation(),
                problem: (!self.sent.is_empty()).then(|| UNCLEAR.into()),
                ..Self::default()
            };
        }
        if !client.supports_session_tools() {
            return;
        }
        self.settle(client);
        // What the host says before it took them all is old.
        if self.sent.is_empty()
            && let Some(answer) = self.reads.look(client, AGAIN, || tools(None))
        {
            self.take(answer.ok(), false);
        }
    }

    /// The switch turns at once, and back when the host refuses.
    pub fn turn(&mut self, client: &mut Client, on: bool) {
        self.problem = None;
        self.reads.known();
        let errand = self.line.ask(client, tools(Some(on)));
        self.sent.push((on, errand));
        self.settle(client);
    }

    fn settle(&mut self, client: &Client) {
        while let Some((_, errand)) = self.sent.first() {
            let Some(answer) = errand.take(client) else {
                return;
            };
            self.sent.remove(0);
            match &answer {
                Ok(_) => self.reads.known(),
                Err(_) => self.reads.again(),
            }
            self.take(answer.ok(), true);
        }
    }

    fn take(&mut self, answer: Option<Reply>, changes: bool) {
        match answer {
            Some(Reply::SessionPartners(Response::Tools { on })) => self.on = Some(on),
            Some(Reply::SessionPartners(Response::Refused { text }) | Reply::Error(text))
                if changes =>
            {
                self.problem = Some(text);
            }
            _ if changes => self.problem = Some(UNCLEAR.into()),
            _ => {}
        }
    }

    pub fn block<K>(&self, here: &str, set: impl Fn(bool) -> K) -> Option<Block<'static, K>> {
        let known = self.on?;
        let on = self.sent.last().map_or(known, |(on, _)| *on);
        let words = format!(
            "New Codex and Claude sessions on {here} get tools to read and write to other sessions. They reach only what you allow in Works with. A running session keeps its tools until it restarts."
        );
        let row = Row::new("Let sessions work together").note(words);
        let problem = self.problem.clone().map(Line::Problem);
        let block = Block::new("Sessions")
            .line(row.switch(on, Some(set(!on))))
            .lines(problem);
        Some(block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up_host::Held;

    #[test]
    fn the_switch_turns_while_a_slow_host_works_and_back_after_a_refusal() {
        let host = Held::start(|action| {
            let Action::SessionPartners {
                request: Request::Tools { on: Some(on) },
            } = action
            else {
                panic!("nobody asked for this")
            };
            Some(match on {
                true => Reply::SessionPartners(Response::Tools { on }),
                false => Reply::Error("Not now.".into()),
            })
        });
        let (mut client, _window) = host.client();
        let mut together = Together {
            on: Some(false),
            ..Together::default()
        };
        let shows = |together: &Together| together.sent.last().map(|(on, _)| *on);
        together.turn(&mut client, true);
        assert_eq!((together.on, shows(&together)), (Some(false), Some(true)));
        together.turn(&mut client, false);
        assert_eq!(shows(&together), Some(false));
        host.hold(false);
        Held::until(|| {
            together.settle(&client);
            together.sent.is_empty().then_some(())
        });
        assert_eq!(together.on, Some(true), "the last choice did not count");
        assert_eq!(together.problem.as_deref(), Some("Not now."));
        assert_eq!(host.asked(), ["SessionPartners"; 2]);
    }

    #[test]
    fn the_switch_shows_what_the_host_keeps_and_why_a_change_failed() {
        let mut together = Together::default();
        assert!(together.block("Desktop", |on| on).is_none());
        let keeps = |on| Some(Reply::SessionPartners(Response::Tools { on }));
        together.take(keeps(true), false);
        assert_eq!(together.on, Some(true));
        together.take(keeps(false), true);
        assert_eq!((together.on, &together.problem), (Some(false), &None));
        assert!(together.block("Desktop", |on| on).is_some());
        // A window that an agent opened may look and not change it.
        let words = "Open Togle yourself to make changes.";
        together.take(Some(Reply::Error(words.into())), true);
        assert_eq!(together.on, Some(false));
        assert_eq!(together.problem.as_deref(), Some(words));
        together.take(None, true);
        assert_eq!(together.problem.as_deref(), Some(UNCLEAR));
    }
}
