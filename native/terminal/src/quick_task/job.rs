//! A press on Start or Send. The host can need long for it, so its requests
//! run beside the window. The box rests and keeps the words until their end.
use super::{
    Call, Choice, Destination, GroupPicker, QuickTask, eligible, launch_terminal, refresh::Course,
};
use std::{path::PathBuf, time::Instant};
use togle_native_host::Client;
use togle_session::{Action, AgentStart, AgentStarted, Provider, Reply, Session};

/// The agent that starts, for the next task too.
pub(super) struct Agent {
    provider: Provider,
    profile: String,
    folder: PathBuf,
}

pub(super) struct Message {
    id: u64,
    pid: u32,
    /// This box just started it, so it opens with the keyboard.
    launched: bool,
    /// The words make a task of their own for it.
    new: bool,
    text: String,
    image: Option<PathBuf>,
    /// The open task that they belong to.
    task: Option<u64>,
}

pub(super) enum Job {
    /// The host keeps the words until the agent takes them.
    Start(Option<GroupPicker>, Agent, Box<AgentStart>),
    /// A host that can't keep them starts the agent alone.
    Launch(Option<GroupPicker>, Agent),
    Send(Message),
}

pub(super) enum End {
    /// The group changed, so nothing started.
    Group(GroupPicker, String),
    /// `placed` says whether the agent got into its group.
    Started {
        agent: Agent,
        done: Box<AgentStarted>,
        placed: Result<(), String>,
    },
    Launched {
        agent: Agent,
        id: u64,
        pid: u32,
        placed: Result<(), String>,
    },
    /// The words are out. A problem is only about their task.
    Sent(Destination, Option<String>),
    /// The host said no.
    Refused(String),
    /// Nobody knows whether it happened, or where the words would go. The next
    /// press needs a choice of its own.
    Unconfirmed(&'static str),
}

const START: &str = "The start is unconfirmed. Check Sessions before trying again.";

impl Job {
    pub(super) fn run(self, call: &mut Call<'_>) -> End {
        let (group, agent, start) = match self {
            Self::Send(message) => return message.send(call),
            Self::Start(group, agent, start) => (group, agent, Some(start)),
            Self::Launch(group, agent) => (group, agent, None),
        };
        let group = match group.map(|group| group.confirmed(call)).transpose() {
            Ok(group) => group,
            Err((group, problem)) => return End::Group(group, problem),
        };
        let Some(start) = start else {
            let launch = launch_terminal(agent.provider, &agent.profile, agent.folder.clone());
            return match call(launch) {
                Ok(Reply::Started(session)) => End::Launched {
                    placed: place(group, &session, call),
                    id: session.id,
                    pid: session.pid,
                    agent,
                },
                Ok(Reply::Error(error)) => End::Refused(error),
                _ => End::Unconfirmed(START),
            };
        };
        match call(Action::StartAgentTask { start }) {
            Ok(Reply::AgentStarted(done)) => End::Started {
                placed: place(group, &done.session, call),
                done,
                agent,
            },
            Ok(Reply::Error(error)) => End::Refused(error),
            _ => End::Unconfirmed(START),
        }
    }
}

fn place(group: Option<GroupPicker>, session: &Session, call: &mut Call<'_>) -> Result<(), String> {
    group.map_or(Ok(()), |group| group.place(session, call))
}

impl Message {
    fn send(self, call: &mut Call<'_>) -> End {
        let Self {
            id,
            pid,
            launched,
            new,
            text,
            image,
            task,
        } = self;
        // The host can have started again since the list on the page. Resolve
        // both the ID and the process against a fresh one.
        let confirmed = matches!(
            call(Action::List),
            Ok(Reply::Sessions(sessions)) if sessions
                .iter()
                .any(|row| row.id == id && row.pid == pid && eligible(row))
        );
        if !confirmed {
            return End::Unconfirmed(CHANGED);
        }
        let action = match image {
            image if new => Action::QueueAgentTask {
                session: id,
                pid,
                text,
                image,
            },
            Some(source) => Action::SendChatImage {
                session: id,
                text,
                source,
            },
            None => Action::CodexSend {
                session: id,
                text,
                quote: None,
                draft_version: None,
            },
        };
        let created = |task| End::Sent(Destination::Created { id, pid, task }, None);
        match call(action) {
            Ok(Reply::Task(task)) if new && task.sessions == [id] => created(Some(task.id)),
            Ok(Reply::Queued) if new => created(None),
            Ok(Reply::Queued) => {
                let link = task.map(|task| link_task(call, task, id));
                let problem = link.and_then(Result::err);
                End::Sent(Destination::Local { id, pid, launched }, problem)
            }
            Ok(Reply::Error(error)) => End::Refused(error),
            _ => {
                End::Unconfirmed("Delivery is unconfirmed. Check the session before sending again.")
            }
        }
    }
}

const CHANGED: &str = "The session changed. Choose its current destination before sending.";

/// Puts the agent on the task it now works on.
fn link_task(call: &mut Call<'_>, id: u64, session: u64) -> Result<(), String> {
    let tasks = match call(Action::Tasks) {
        Ok(Reply::Tasks(tasks)) => tasks,
        Ok(Reply::Error(error)) => return Err(error),
        _ => return Err("Check the task in Tasks.".into()),
    };
    let task = tasks.into_iter().find(|task| task.id == id);
    let task = task.ok_or("The task is gone.")?;
    if task.sessions.contains(&session) {
        return Ok(());
    }
    let link = Action::LinkTaskSession {
        task: id,
        version: task.version,
        links_version: task.links_version,
        session,
        linked: true,
    };
    match call(link) {
        Ok(Reply::Error(error)) => Err(error),
        Ok(_) => Ok(()),
        Err(_) => Err("Check the task in Tasks.".into()),
    }
}

impl QuickTask {
    /// Starts with a press. A quick host answers in the same frame.
    pub(super) fn run_job(&mut self, client: &mut Client, job: Job) -> Option<Destination> {
        self.work = Some(Course::start(client, move |host| {
            job.run(&mut |action| host.call(action))
        }));
        self.worked(client)
    }

    /// What came of the press, once.
    pub(super) fn worked(&mut self, client: &Client) -> Option<Destination> {
        let end = self.work.as_ref()?.take(client)?;
        self.work = None;
        // Without a connection nothing went out.
        self.finish(end.unwrap_or_else(|error| End::Refused(error.to_string())))
    }

    /// The words and everything that goes with them. Another computer gets
    /// them through its own steps.
    pub(super) fn prepare(&mut self, call: &mut Call<'_>, folder: &str) -> Option<Job> {
        if self.busy() || !self.valid() {
            return None;
        }
        let choice = self.choice.clone()?;
        self.error = None;
        self.notice = None;
        if let Some(remote) = &mut self.remote {
            self.error = remote.submit(call, &choice).err();
            if self.error.is_some() && matches!(choice, Choice::Profile(..)) {
                self.choice = None;
            }
            return None;
        }
        match choice {
            Choice::Local(id, _) => self.message(id),
            Choice::Profile(provider, profile) => {
                let folder = self.folder(folder);
                let agent = Agent {
                    provider,
                    profile,
                    folder,
                };
                if self.can_start {
                    self.start(agent)
                } else {
                    Some(Job::Launch(self.group.clone(), agent))
                }
            }
            Choice::Remote(_) => {
                self.error = Some("Select a paired computer.".into());
                None
            }
        }
    }

    /// Starts an agent with its words. The host keeps them until the agent
    /// takes them, also while it asks for a sign-in or about the folder.
    fn start(&mut self, agent: Agent) -> Option<Job> {
        let words = self.words();
        let (text, pictures) = match self.draft.files.split(&words, 4) {
            Ok(parts) => parts,
            Err(error) => {
                self.fail(Some(error));
                return None;
            }
        };
        let start = AgentStart {
            provider: agent.provider,
            profile: Some(agent.profile.clone()),
            folder: agent.folder.clone(),
            text,
            title: self.title.clone(),
            pictures,
            task: self.task.as_ref().map(|(id, _)| *id),
            asks: self.asks || self.call.is_some(),
            account: self.works_for,
        };
        Some(Job::Start(self.group.clone(), agent, Box::new(start)))
    }

    /// The words for an agent that is open.
    pub(super) fn message(&mut self, id: u64) -> Option<Job> {
        let launched = self
            .starting
            .take()
            .is_some_and(|(started, _)| started == id);
        let Some(Choice::Local(selected, pid)) = self.choice else {
            return None;
        };
        if selected != id {
            return self.finish_unconfirmed(CHANGED);
        }
        let new = self.new_task == Some((id, pid));
        if new && !self.can_link {
            self.error = Some(
                "Togle can’t link this task any more. Review the session before sending.".into(),
            );
            return None;
        }
        let words = self.words();
        let (text, image) = match self.draft.files.split(&words, 1) {
            Ok((text, pictures)) => (text, pictures.into_iter().next()),
            Err(error) => {
                self.fail(Some(error));
                return None;
            }
        };
        Some(Job::Send(Message {
            id,
            pid,
            launched,
            new,
            text,
            image,
            task: self.task.as_ref().map(|(id, _)| *id),
        }))
    }

    fn finish_unconfirmed<T>(&mut self, problem: &str) -> Option<T> {
        self.choice = None;
        self.error = Some(problem.into());
        None
    }

    /// The words go once they are out, and stay after everything else.
    pub(super) fn finish(&mut self, end: End) -> Option<Destination> {
        match end {
            End::Group(group, problem) => {
                self.group = Some(group);
                self.error = Some(problem);
                None
            }
            End::Refused(problem) => {
                self.error = Some(problem);
                None
            }
            End::Unconfirmed(problem) => self.finish_unconfirmed(problem),
            End::Started {
                agent,
                done,
                placed,
            } => self.finish_start(agent, *done, placed),
            End::Launched {
                agent,
                id,
                pid,
                placed,
            } => {
                self.remember(agent);
                self.group = None;
                self.existing = true;
                self.other = None;
                self.choice = Some(Choice::Local(id, pid));
                self.new_task = self.can_link.then_some((id, pid));
                if let Err(problem) = placed {
                    self.error = Some(problem);
                } else {
                    // The box waits until the agent takes its words.
                    self.starting = Some((id, Instant::now()));
                    self.ready_read.again();
                }
                None
            }
            End::Sent(destination, problem) => {
                self.sent();
                let Some(problem) = problem else {
                    return Some(destination);
                };
                self.notice = Some(format!("Sent. The task link could not be saved. {problem}"));
                self.open = true;
                None
            }
        }
    }

    fn finish_start(
        &mut self,
        agent: Agent,
        done: AgentStarted,
        placed: Result<(), String>,
    ) -> Option<Destination> {
        self.remember(agent);
        self.group = None;
        let AgentStarted {
            session,
            title,
            task,
            problem,
        } = done;
        if let Some(problem) = problem {
            // It is open, so the next try must not start another one.
            self.existing = true;
            self.other = None;
            self.choice = Some(Choice::Local(session.id, session.pid));
            self.error = Some(format!(
                "{title} is open, but it does not have your words. {problem}"
            ));
            return None;
        }
        let page = self.from_page;
        self.sent();
        if let Err(problem) = placed {
            self.notice = Some(problem);
            self.open = !page;
        }
        Some(Destination::Created {
            id: session.id,
            pid: session.pid,
            task: task.map(|task| task.id),
        })
    }

    fn remember(&mut self, agent: Agent) {
        let memory = super::Memory {
            agent: Some((agent.provider, agent.profile)),
            folder: Some(agent.folder),
        };
        if memory != self.memory {
            self.memory = memory;
            if let Some(file) = &self.memory_file {
                // Without the file it lasts until Togle closes.
                let _ = self.memory.save(file);
            }
        }
    }
}

#[cfg(test)]
impl QuickTask {
    /// A press with a host that answers at once.
    pub(super) fn submit(&mut self, call: &mut Call<'_>, folder: &str) -> Option<Destination> {
        let job = self.prepare(call, folder)?;
        self.finish(job.run(call))
    }

    pub(super) fn send_local(&mut self, call: &mut Call<'_>, id: u64) -> Option<Destination> {
        let job = self.message(id)?;
        self.finish(job.run(call))
    }
}
