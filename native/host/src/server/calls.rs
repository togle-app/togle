//! Saved calls, as this computer's own window asks for them. Paired devices have no way in here.
use super::Host;
use crate::calls::{Desk, export};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, NaiveTime, TimeZone};
use togle_session::calls::{
    AgentState, CallCommand, CallGiven, CallList, CallPage, CallQuestion, CallReply, CallResult,
    GiveCall, NewAgent, WORDS_LIMIT, answers,
};
use togle_session::{Reply, Session};

/// A page asks about the last three questions to at most twelve agents.
const MOST_QUESTIONS: usize = 36;

impl Host {
    pub(super) fn saved_calls(&mut self, command: CallCommand) -> Result<Reply> {
        let desk = &mut self.calls;
        let mut done = CallResult::Done;
        match command {
            CallCommand::List => {
                let calls = desk.list()?;
                let automatic_notes = desk.store.automatic_notes();
                let connection = self.geni.connection()?;
                done = CallResult::List(CallList {
                    calls,
                    automatic_notes,
                    writer: match (connection.profile, connection.model) {
                        (Some(_), _) => Some("plan".into()),
                        (None, Some(_)) => Some("key".into()),
                        (None, None) => None,
                    },
                });
            }
            CallCommand::Open { id, from, known } => {
                desk.list()?;
                let call = desk.store.get(id)?;
                done = if known == Some(call.version) {
                    CallResult::Unchanged
                } else {
                    let agents = desk.store.agents(id)?;
                    CallResult::Page(Box::new(CallPage::of(&call, from, agents)))
                };
            }
            CallCommand::Find { query } => done = CallResult::Found(desk.find(&query)?),
            CallCommand::Rename { id, title } => {
                desk.store.rename(id, &title)?;
            }
            CallCommand::Remove { id } => desk.remove(id)?,
            CallCommand::Write {
                id,
                template,
                revision,
            } => {
                let (geni, profiles) = (&self.geni, &mut self.profiles);
                desk.write(id, Some(template), Some(revision), || geni.writer(profiles))?;
            }
            CallCommand::StopWriting { id } => desk.stop(id)?,
            CallCommand::SaveNotes { id, revision, text } => desk.save_notes(id, revision, text)?,
            CallCommand::SaveOwnNotes { id, before, text } => {
                desk.save_own_notes(id, &before, text)?;
            }
            CallCommand::Name { id, voice, name } => desk.name(id, &voice, &name)?,
            CallCommand::Export { id, path } => desk.export(id, &path)?,
            CallCommand::Offers => {
                let tasks = self.workspace.tasks();
                let mut offers = desk.offers(midnight(crate::calls::now()))?;
                // A to-do that is on the list already is not offered again.
                offers.retain(|offer| {
                    !tasks
                        .iter()
                        .any(|task| togle_session::calls::todos::same(&task.title, &offer.text))
                });
                offers.truncate(12);
                done = CallResult::Offers(offers);
            }
            CallCommand::Todo { id, text, add } => {
                let call = desk.check_todo(id, &text)?;
                if add {
                    self.workspace.save_task(
                        None,
                        None,
                        text.trim_end_matches('.').to_owned(),
                        format!("From the call: {}", call.title),
                        false,
                    )?;
                }
                desk.handle_todo(id, &text)?;
            }
            CallCommand::Connect { id, sessions } => desk.store.set_agents(id, &sessions)?,
            CallCommand::Give(give) => done = CallResult::Given(self.give_call(give)?),
            CallCommand::Answers { questions } => {
                ensure!(
                    questions.len() <= MOST_QUESTIONS,
                    "Ask fewer agents at once."
                );
                let answers = questions.iter().map(|asked| self.agent_answer(asked));
                done = CallResult::Answers(answers.collect());
            }
            CallCommand::AutomaticNotes { on } => desk.store.set_automatic_notes(on)?,
        }
        Ok(Reply::Calls(done))
    }

    pub(super) fn tick_calls(&mut self) {
        let (geni, profiles) = (&self.geni, &mut self.profiles);
        self.calls.tick(&mut || geni.writer(profiles));
    }

    fn give_call(&mut self, give: GiveCall) -> Result<Vec<CallGiven>> {
        let words: String = give
            .words
            .chars()
            .filter(|letter| !letter.is_control() || *letter == '\n')
            .collect();
        let words = words.trim();
        ensure!(
            words.chars().count() <= WORDS_LIMIT,
            "Enter a message up to 3,200 characters"
        );
        ensure!(
            !give.sessions.is_empty() || give.start.is_some(),
            "Pick an agent."
        );
        ensure!(
            give.start.is_none() || !words.is_empty(),
            "Say what the new task is to do with the call."
        );
        let call = self.calls.store.get(give.id)?;
        let said = !call.lines.is_empty() || call.notes_text().is_some();
        let message = if said {
            let file = self.calls.store.share(give.id)?;
            export::message(words, &file.to_string_lossy(), call.is_live())
        } else {
            // Running agents have nothing to be told yet. A new one can start with the person's words.
            ensure!(
                give.sessions.is_empty() && call.is_live(),
                "Nothing has been said in this call yet."
            );
            export::waiting(words)
        };
        let mut given = Vec::new();
        for session in give.sessions {
            let sent = self.tell_agent(session, &message);
            given.push(CallGiven {
                session: Some(session),
                problem: sent.err().map(|error| error.to_string()),
            });
        }
        if let Some(start) = give.start {
            given.push(match self.start_on_call(start, words, &message) {
                Ok(session) => CallGiven {
                    session: Some(session.id),
                    problem: None,
                },
                Err(error) => CallGiven {
                    session: None,
                    problem: Some(error.to_string()),
                },
            });
        }
        let reached: Vec<_> = given
            .iter()
            .filter(|row| row.problem.is_none())
            .filter_map(|row| row.session)
            .collect();
        // The agents have the message by now. A failure to note that must not read as one to send it.
        if !reached.is_empty() {
            let store = &mut self.calls.store;
            if give.connect {
                let mut all: Vec<_> = store
                    .agents(give.id)
                    .unwrap_or_default()
                    .iter()
                    .map(|agent| agent.session)
                    .collect();
                all.extend(&reached);
                let _ = store.set_agents(give.id, &all);
            }
            if said {
                let _ = store.sent_to(give.id, &reached, crate::calls::now());
            }
        }
        Ok(given)
    }

    /// What an agent said to a question. This reads the same conversation as Agents.
    fn agent_answer(&self, asked: &CallQuestion) -> CallReply {
        let Some(agent) = self.cli.get(&asked.session) else {
            let known = self.saved.iter().any(|row| row.id == asked.session);
            let state = if known {
                AgentState::Stopped
            } else {
                AgentState::Gone
            };
            return CallReply::new(asked, state);
        };
        let chat = agent.chat();
        let queued = chat.queued.iter().map(|message| &message.text);
        let taken = chat.queue.taken.iter().map(|message| &message.text);
        let waits = queued
            .chain(taken)
            .any(|text| answers::carries(text, &asked.question));
        let state = if chat.disconnected {
            AgentState::Stopped
        } else if chat.asks.is_some() || !chat.pending.is_empty() {
            AgentState::Waiting
        } else if chat.working || waits {
            AgentState::Working
        } else {
            AgentState::Idle
        };
        CallReply::new(asked, state).with(&chat.messages, &asked.question)
    }

    /// Sends now, or as soon as the agent takes words. A stopped agent is started again first.
    fn tell_agent(&mut self, session: u64, message: &str) -> Result<()> {
        self.ensure_job_idle(session)?;
        if !self.cli.contains_key(&session) {
            let row = self
                .list_sessions()
                .into_iter()
                .find(|row| row.id == session)
                .context("This agent is no longer in the list.")?;
            if let Some(problem) = row.closed_to_messages() {
                anyhow::bail!(problem);
            }
            self.resume_cli(session, Vec::new())?;
        }
        self.journal(session)?
            .send_or_wait(message.to_owned(), None, None, false)
    }

    fn start_on_call(&mut self, start: NewAgent, words: &str, message: &str) -> Result<Session> {
        ensure!(
            start.folder.is_absolute() && start.folder.is_dir(),
            "Choose a project folder."
        );
        let Reply::Started(row) =
            self.launch_profile(start.provider, start.profile, start.folder)?
        else {
            anyhow::bail!("The agent did not start.");
        };
        self.journal(row.id)?
            .send_or_wait(message.to_owned(), None, None, false)?;
        self.name_new_task(row.clone(), words);
        Ok(row)
    }
}

/// When this day began on this computer, in milliseconds.
fn midnight(now: i64) -> i64 {
    let zone = crate::workspace::zone();
    DateTime::from_timestamp_millis(now)
        .and_then(|now| {
            let day = now.with_timezone(&zone).date_naive();
            zone.from_local_datetime(&day.and_time(NaiveTime::MIN))
                .earliest()
        })
        .map_or(now, |day| day.timestamp_millis())
}

pub(super) fn desk(root: &std::path::Path) -> Desk {
    Desk::new(crate::calls::Calls::new(root))
}
