//! A run is a report. Reading it must never allocate a PTY, switch the
//! selected agent, or send input to a process with a recycled title.
use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::ui::{
    Density, entry_text,
    page::{SmallStyle, Words, small_button},
};
use togle_session::{Action, ChatMessage, JobRun, JobState, Reply, Session};

#[derive(Clone, Copy, Debug)]
pub(crate) struct RunSession {
    pub job: u64,
    pub session: u64,
}

impl RunSession {
    pub fn matches(self, row: &Session) -> bool {
        row.id == self.session
            && row.background_job == Some(self.job)
            && row.parent.is_none()
            && !row.sign_in
            && row.has_chat()
    }
}

pub(super) struct Report {
    run: u64,
    source: RunSession,
    fetched: Option<(Instant, JobState)>,
    body: Result<Option<String>, ()>,
}

fn last_answer(messages: Vec<ChatMessage>) -> Option<String> {
    messages
        .into_iter()
        .rev()
        .take_while(|message| !message.user)
        .find(|message| !message.text.trim().is_empty())
        .map(|message| message.text)
}

impl Report {
    pub(super) fn select(job: u64, run: &JobRun) -> Option<Self> {
        Some(Self {
            run: run.id,
            source: RunSession {
                job,
                session: run.session?,
            },
            fetched: None,
            body: Ok(None),
        })
    }

    pub(super) fn matches(&self, job: u64, run: &JobRun) -> bool {
        self.source.job == job && self.run == run.id && Some(self.source.session) == run.session
    }

    /// Draws the answer of the run and the way to its session.
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        run: &JobRun,
        sessions: &[Session],
        client: &mut Client,
    ) -> Option<RunSession> {
        let density = Density::Desktop;
        let row = sessions.iter().find(|row| row.id == self.source.session);
        if row.is_some_and(|row| !self.source.matches(row)) {
            Words::Note.show(ui, density, "This run is no longer available.");
            return None;
        }
        let refresh = self.fetched.is_none_or(|(at, state)| {
            run.state != state || (state.active() && at.elapsed() >= Duration::from_secs(1))
        });
        if refresh {
            // Older reports also have a saved Chat after the live process
            // disappears from List. Read only the original session ID.
            self.body = match client.call(Action::CodexChat {
                session: self.source.session,
            }) {
                Ok(Reply::Chat(chat)) => Ok(last_answer(chat.messages)),
                _ => Err(()),
            };
            self.fetched = Some((Instant::now(), run.state));
        }
        let note = |ui: &mut egui::Ui, text: &str| {
            Words::Note.show(ui, density, text);
        };
        let small = |ui: &mut egui::Ui, label: &str| {
            ui.add_space(8.);
            small_button(ui, density, label, SmallStyle::Plain, true).clicked()
        };
        match &self.body {
            Ok(Some(text)) => entry_text(ui, text),
            Ok(None) if run.state.active() => {
                note(ui, "This page will update when the agent finishes.");
            }
            Ok(None) => note(ui, "No report available."),
            Err(()) => {
                note(ui, "Could not read this result.");
                if small(ui, "Try again") {
                    self.fetched = None;
                }
            }
        }
        (row.is_some() && small(ui, "Open session")).then_some(self.source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reports_follow_the_run_when_a_new_run_takes_its_place() {
        let run = JobRun {
            id: 3,
            at: 0,
            state: JobState::Working,
            session: Some(72),
            notice: None,
        };
        let report = Report::select(6, &run).unwrap();
        assert!(report.matches(
            6,
            &JobRun {
                state: JobState::Finished,
                ..run.clone()
            }
        ));
        assert!(!report.matches(7, &run));
        assert!(!report.matches(
            6,
            &JobRun {
                id: 4,
                ..run.clone()
            }
        ));
        assert!(!report.matches(
            6,
            &JobRun {
                session: Some(73),
                ..run.clone()
            }
        ));
        assert!(
            Report::select(
                6,
                &JobRun {
                    session: None,
                    ..run
                }
            )
            .is_none()
        );
    }

    #[test]
    fn scheduled_runs_never_become_interactive_agent_items() {
        let link = RunSession {
            job: 6,
            session: 72,
        };
        let mut row: Session = serde_json::from_value(json!({
            "id":72, "pid":0, "folder":"repo", "background_job":6, "working":true,
            "cli":{"id":"profile-1","name":"Work","provider":"claude"}
        }))
        .unwrap();
        assert!(link.matches(&row));
        assert!(!row.agent_item() && !row.opens_terminal());
        row.parent = Some(12);
        assert!(!link.matches(&row));
        row.parent = None;
        row.background_job = Some(8);
        assert!(!link.matches(&row));
        row.background_job = None;
        assert!(!link.matches(&row) && row.agent_item() && row.opens_terminal());
    }

    #[test]
    fn a_report_never_uses_the_prompt_or_an_earlier_turn_as_its_answer() {
        let message = |user, text: &str| ChatMessage {
            meta: Default::default(),
            id: "message".into(),
            user,
            text: text.into(),
            images: vec![],
        };
        let mut messages = vec![message(false, "old"), message(true, "run this")];
        assert_eq!(last_answer(messages.clone()), None);
        messages.push(message(false, "result"));
        messages.push(message(false, "  "));
        assert_eq!(last_answer(messages).as_deref(), Some("result"));
    }
}
