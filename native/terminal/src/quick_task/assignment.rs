//! Start task: gives a to-do to an agent, a new one or one that is open.
use super::{
    eligible, launch_terminal, valid_assignment_prompt,
    view::{folder_name, recent_folders},
};
use crate::{
    file_dialog::{Choosing, FileDialog},
    launcher::refresh::{Course, Watch},
};
use eframe::egui;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::{
        computers::Place,
        team::Lead,
        tree::{
            form::{Choices, Took},
            task::{self as page, Master, NewTask, Review, TaskAction, Trouble},
        },
    },
    ui::{AgentMark, SessionNames, title_without_provider},
};
use togle_session::{
    Action, AgentProfile, LocalSetup, Provider, Reply, Session, Task, TaskAccount,
};

#[derive(Clone, Copy)]
enum AssignmentProgress {
    Review,
    Starting { session: u64, since: Instant },
    Retry(u64),
    Unconfirmed,
    Sent,
}

/// What the dialog knows about this computer.
#[derive(Clone, Copy)]
pub(crate) struct Around<'a> {
    pub computer: &'a str,
    pub setup: &'a LocalSetup,
    /// Where new work starts.
    pub folder: &'a str,
    pub sessions: &'a [Session],
    pub names: &'a SessionNames,
    pub leads: &'a [Lead],
    /// The sessions that work on an open task.
    pub busy: &'a BTreeSet<u64>,
    /// The host keeps the account of a task.
    pub accounts: bool,
}

/// What the dialog did in this frame.
#[derive(Default)]
pub(crate) struct Shown {
    pub closes: bool,
    /// The task with its new link.
    pub task: Option<Task>,
    /// Someone wants to add an agent profile first.
    pub add_agent: bool,
}

/// A running agent that can take the task.
struct Group {
    /// Its session and its process, so nobody gets the task in its place.
    at: (u64, u32),
    title: String,
    label: String,
    master: Master,
}

impl Around<'_> {
    /// The agents that run here for the account of the task and work on no
    /// other task.
    fn groups(&self, account: TaskAccount) -> Vec<Group> {
        let mut rows: Vec<_> = self
            .sessions
            .iter()
            .filter(|row| eligible(row) && !self.busy.contains(&row.id))
            .filter_map(|row| Some((row, row.cli.as_ref()?)))
            .filter(|(_, cli)| !self.accounts || account.takes(&cli.name))
            .collect();
        rows.sort_by_key(|(row, _)| std::cmp::Reverse(row.updated_at));
        rows.into_iter()
            .map(|(row, cli)| {
                let mut leads = self.leads.iter();
                let lead = leads.find(|one| one.place == Place::Local(row.id));
                let own = title_without_provider(self.names.session(row), Some(cli.provider));
                let title = lead.map_or(own, |one| one.name.as_str()).to_owned();
                let folder = row.folder.file_name().unwrap_or_default().to_string_lossy();
                let geni = if lead.is_some() { "Geni · " } else { "" };
                let maker = cli.provider.label();
                Group {
                    at: (row.id, row.pid),
                    label: format!("{geni}{title} · {folder} · {maker}"),
                    master: Master::of(cli, lead.is_some()),
                    title,
                }
            })
            .collect()
    }

    /// The profiles of the account, and the one that its new work starts with.
    fn profiles(&self, account: TaskAccount) -> (Vec<&AgentProfile>, Option<usize>) {
        let defaults = self.setup.defaults();
        let mut offered = defaults.offered.clone();
        if !self.accounts {
            let first = defaults.ordered().first().copied();
            let at = offered.iter().position(|one| Some(*one) == first);
            return (offered, at);
        }
        offered.retain(|one| account.takes(&one.name));
        let plain = || offered.first().copied();
        let first = defaults.of(account).or_else(plain);
        let at = offered.iter().position(|one| Some(*one) == first);
        (offered, at)
    }

    /// The folder that the written words name: one of the list, or a path.
    fn folder(&self, written: &str) -> Option<PathBuf> {
        let folders = recent_folders(self.sessions, self.folder.as_ref());
        let mut known = folders.iter();
        let known = known.find(|one| folder_name(one, &folders).eq_ignore_ascii_case(written));
        known.cloned().or_else(|| {
            let path = PathBuf::from(written);
            (path.is_absolute() && path.is_dir()).then_some(path)
        })
    }
}

pub(crate) struct TaskAssignment {
    task: Task,
    /// What the agent should know beside the task.
    words: String,
    profile: Option<(Provider, String)>,
    /// The session and the process that someone chose instead of a new one.
    group: Option<(u64, u32)>,
    /// The folder as someone wrote or chose it.
    folder: Option<String>,
    /// The dialog for it.
    choosing: Choosing,
    progress: AssignmentProgress,
    /// Whether the agent takes words by now.
    ready_read: Watch,
    /// A step that the host works on. It goes on when the dialog closes.
    work: Option<Course<Step>>,
    error: Option<String>,
}

/// Where the task stands after a step, and the task with its new link.
struct Step {
    progress: AssignmentProgress,
    error: Option<String>,
    task: Option<Task>,
}

impl TaskAssignment {
    pub(crate) fn has_unfinished_input(&self) -> bool {
        self.work.is_some()
            || match self.progress {
                AssignmentProgress::Review => {
                    !self.words.trim().is_empty()
                        || self.profile.is_some()
                        || self.group.is_some()
                        || self.folder.is_some()
                }
                AssignmentProgress::Sent => false,
                _ => true,
            }
    }

    pub(crate) fn new(task: Task) -> Self {
        Self {
            task,
            words: String::new(),
            profile: None,
            group: None,
            folder: None,
            choosing: Choosing::default(),
            progress: AssignmentProgress::Review,
            ready_read: Watch::default(),
            work: None,
            error: None,
        }
    }

    /// Takes the next step on a copy, so the dialog goes on. A quick host has
    /// done it in this frame.
    fn take_step(
        &mut self,
        client: &mut Client,
        step: impl FnOnce(&mut Self, &mut Client) -> Option<Task> + Send + 'static,
    ) -> Option<Task> {
        let mut copy = Self {
            words: self.words.clone(),
            group: self.group,
            progress: self.progress,
            ..Self::new(self.task.clone())
        };
        self.error = None;
        self.work = Some(Course::start(client, move |host| Step {
            task: step(&mut copy, host),
            progress: copy.progress,
            error: copy.error,
        }));
        self.settle(client)
    }

    /// Takes what came of the last step, also after the dialog closed.
    pub(crate) fn settle(&mut self, client: &Client) -> Option<Task> {
        let end = self.work.as_ref()?.take(client)?;
        self.work = None;
        match end {
            Ok(step) => {
                self.progress = step.progress;
                self.error = step.error;
                self.ready_read.again();
                step.task
            }
            // Without a connection nothing went out.
            Err(error) => {
                self.error = Some(error.to_string());
                None
            }
        }
    }

    /// What the button says while the host works on a step.
    fn working(&self) -> Option<&'static str> {
        self.work.as_ref()?;
        Some(match (self.progress, self.group) {
            (AssignmentProgress::Review, None) => "Starting the agent…",
            _ => "Sending the task…",
        })
    }

    pub(crate) fn refresh_review(&mut self, task: Task) {
        let can_review = match self.progress {
            _ if self.work.is_some() => false,
            AssignmentProgress::Review => true,
            AssignmentProgress::Retry(session) => {
                task.sessions.is_empty() || task.sessions == [session]
            }
            _ => false,
        };
        if can_review && !task.done {
            self.task = task;
            self.error = None;
        }
    }

    /// Someone already wrote what the agent should do.
    pub(crate) fn ask(&mut self, words: &str) {
        if matches!(self.progress, AssignmentProgress::Review) && self.work.is_none() {
            self.words = words.to_owned();
        }
    }

    pub(crate) fn finished(&self) -> bool {
        matches!(self.progress, AssignmentProgress::Sent)
    }

    /// The task and the words, which is all that the agent gets.
    fn prompt(&self) -> String {
        let task = self.task.agent_prompt();
        match self.words.trim() {
            "" => task,
            words => format!("{task}\n\n{words}"),
        }
    }

    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        around: Around<'_>,
    ) -> Shown {
        let mut shown = Shown {
            task: self.poll(ctx, client),
            ..Shown::default()
        };
        if self.finished() {
            shown.closes = true;
            return shown;
        }
        self.take_folder();
        let review = matches!(self.progress, AssignmentProgress::Review);
        let account = self.task.account;
        let groups = match review {
            true => around.groups(account),
            false => Vec::new(),
        };
        let group = self.group.filter(|_| review);
        let at = group.and_then(|chosen| groups.iter().position(|one| one.at == chosen));
        let gone = group.is_some() && at.is_none();
        let (profiles, usual) = around.profiles(account);
        let own = self.profile.as_ref().map(|(provider, id)| {
            let mut all = profiles.iter();
            all.position(|one| one.provider == *provider && one.id == *id)
        });
        let picked = own.unwrap_or(usual).map(|at| (at, profiles[at]));
        let folders = recent_folders(around.sessions, around.folder.as_ref());
        let names: Vec<_> = folders
            .iter()
            .map(|one| folder_name(one, &folders))
            .collect();
        let mut folder = self
            .folder
            .clone()
            .unwrap_or_else(|| names.first().cloned().unwrap_or_default());
        let before = folder.clone();
        let place = around.folder(folder.trim());
        let written = folder.trim();
        let listed = names.iter().position(|name| name == written);
        let prompt = self.prompt();
        let valid = valid_assignment_prompt(&prompt);
        let starts = match group {
            Some(_) => at.is_some(),
            None => picked.is_some() && place.is_some(),
        };
        let working = self.working();
        let trouble = match () {
            // The host changes these things right now.
            () if working.is_some() => None,
            () if gone => Some(
                "This task or group is no longer available. Reopen the task to check its link.",
            ),
            () if !valid => Some("Enter a task message up to 4,000 characters."),
            () if review && group.is_none() && !written.is_empty() && place.is_none() => {
                Some("There is no folder at that path.")
            }
            () => self.error.as_deref(),
        };
        let (verb, ready) = match self.progress {
            _ if working.is_some() => (working.unwrap_or_default(), false),
            AssignmentProgress::Review => ("Start task", valid && starts),
            AssignmentProgress::Retry(_) => ("Retry with this session", valid),
            AssignmentProgress::Starting { .. } => ("Connecting to the agent…", false),
            AssignmentProgress::Unconfirmed | AssignmentProgress::Sent => ("Start task", false),
        };
        let place_of = match around.accounts {
            true => format!("{} · {}", around.computer, account.label()),
            false => around.computer.to_owned(),
        };
        let options = std::iter::once("New group").chain(groups.iter().map(|one| &*one.label));
        let mut words = self.words.clone();
        let mut fields = NewTask {
            title: "Start task",
            review: Some(Review {
                place: place_of,
                title: self.task.title.clone(),
                words: self.task.notes.clone(),
            }),
            name: &mut String::new(),
            details: &mut words,
            asks: true,
            attach: false,
            files: Vec::new(),
            sources: Vec::new(),
            devices: Choices::default(),
            accounts: Choices::default(),
            any_account: false,
            home: String::new(),
            runs: None,
            kept: None,
            agent: review,
            later: false,
            fixed: None,
            groups: match groups.is_empty() && !gone {
                true => Choices::default(),
                false => Choices::new(options, Some(at.map_or(0, |at| at + 1))),
            },
            group: at.map(|at| groups[at].title.clone()),
            master: at.map(|at| groups[at].master.clone()),
            folder: &mut folder,
            settled: false,
            path: place
                .as_ref()
                .map_or_else(String::new, |path| path.display().to_string()),
            folders: Choices {
                options: names.clone(),
                at: listed,
                more: vec!["Choose folder…".to_owned()],
            },
            shelves: Choices::default(),
            agents: Choices::new(
                profiles
                    .iter()
                    .map(|one| format!("{} · {}", one.provider.label(), one.name)),
                picked.map(|(at, _)| at),
            ),
            mark: picked.map(|(_, one)| AgentMark::from(one.provider)),
            notes: Vec::new(),
            trouble: trouble.map(|words| Trouble {
                words: words.to_owned(),
                offer: None,
            }),
            clear: false,
            ready,
            waits: working.is_some(),
            verb: verb.to_owned(),
        };
        let actions = page::show(ctx, &mut fields);
        // The words that are on their way stay as they went.
        if working.is_none() {
            self.words = words;
            if folder != before {
                self.folder = Some(folder);
            }
        }
        for action in actions {
            if working.is_some() && action != TaskAction::Close {
                continue;
            }
            match action {
                TaskAction::Group(Took::One(at)) => {
                    let chosen = at.checked_sub(1).and_then(|at| groups.get(at));
                    self.group = chosen.map(|one| one.at);
                    self.error = None;
                }
                TaskAction::Profile(Took::One(at)) => {
                    let chosen = profiles.get(at);
                    self.profile = chosen.map(|one| (one.provider, one.id.clone()));
                    self.error = None;
                }
                TaskAction::Folder(Took::One(at)) => {
                    self.folder = names.get(at).cloned();
                    self.error = None;
                }
                TaskAction::Folder(Took::More(_)) => {
                    let mut dialog = FileDialog::folder();
                    if let Some(path) = &place {
                        dialog = dialog.starts_in(path);
                    }
                    self.choosing.open(ctx, dialog, ());
                }
                TaskAction::AddAgent => shown.add_agent = true,
                TaskAction::Start if ready => {
                    let task = match self.progress {
                        // A second press starts nothing while the first one runs.
                        _ if self.work.is_some() => None,
                        AssignmentProgress::Retry(session) => {
                            self.wait_for(session);
                            None
                        }
                        _ => match (group, picked, &place) {
                            (Some((session, _)), ..) => self.take_step(client, move |own, host| {
                                own.hand_over(session, &mut |action| host.call(action))
                            }),
                            (None, Some((_, profile)), Some(folder)) => {
                                let (profile, folder) = (profile.clone(), folder.clone());
                                self.take_step(client, move |own, host| {
                                    own.start(&profile, &folder, &mut |action| host.call(action));
                                    None
                                })
                            }
                            _ => None,
                        },
                    };
                    shown.task = shown.task.take().or(task);
                }
                TaskAction::Close => shown.closes = true,
                _ => {}
            }
            ctx.request_repaint();
        }
        shown.closes |= self.finished() || shown.add_agent;
        if shown.closes
            && self.work.is_none()
            && let AssignmentProgress::Starting { session, .. } = self.progress
        {
            self.progress = AssignmentProgress::Retry(session);
        }
        shown
    }

    /// Takes the folder that someone chose. An agent that starts now has its
    /// folder already.
    fn take_folder(&mut self) {
        if self.work.is_none()
            && let Some(((), path)) = self.choosing.take_path()
        {
            self.folder = Some(path.display().to_string());
        }
    }

    /// Gives the task to an agent that is open, as the session list does.
    /// When its host refuses, someone can choose another one.
    fn hand_over(
        &mut self,
        session: u64,
        call: &mut impl FnMut(Action) -> std::io::Result<Reply>,
    ) -> Option<Task> {
        if !matches!(self.progress, AssignmentProgress::Review)
            || !valid_assignment_prompt(&self.prompt())
        {
            return None;
        }
        if let Err(error) = self.current_task(call, None) {
            self.error = Some(error);
            return None;
        }
        self.link_and_send(session, call)
    }

    fn start(
        &mut self,
        profile: &AgentProfile,
        folder: &std::path::Path,
        call: &mut impl FnMut(Action) -> std::io::Result<Reply>,
    ) {
        if !matches!(self.progress, AssignmentProgress::Review)
            || !valid_assignment_prompt(&self.prompt())
        {
            return;
        }
        if let Err(error) = self.current_task(call, None) {
            self.error = Some(error);
            return;
        }
        match call(launch_terminal(profile.provider, &profile.id, folder)) {
            Ok(Reply::Started(session)) => self.wait_for(session.id),
            Ok(Reply::Error(error)) => self.error = Some(error),
            _ => {
                self.progress = AssignmentProgress::Unconfirmed;
                self.error = Some("Togle can’t tell whether the agent started. Check Sessions before starting it again.".into());
            }
        }
    }

    fn wait_for(&mut self, session: u64) {
        self.progress = AssignmentProgress::Starting {
            session,
            since: Instant::now(),
        };
        self.ready_read.again();
        self.error = None;
    }

    fn poll(&mut self, ctx: &egui::Context, client: &mut Client) -> Option<Task> {
        if self.work.is_some() {
            return self.settle(client);
        }
        let AssignmentProgress::Starting { session, .. } = self.progress else {
            return None;
        };
        let interval = Duration::from_millis(250);
        ctx.request_repaint_after(interval);
        let ask = || Action::CodexChat { session };
        let reply = self.ready_read.look(client, interval, ask);
        if !self.takes_words(reply) {
            return None;
        }
        self.take_step(client, move |own, host| {
            own.link_and_send(session, &mut |action| host.call(action))
        })
    }

    /// Whether the agent that starts takes its words now.
    fn takes_words(&mut self, reply: Option<std::io::Result<Reply>>) -> bool {
        let AssignmentProgress::Starting { session, since } = self.progress else {
            return false;
        };
        match reply {
            Some(Ok(Reply::Chat(chat))) if chat.ready => return true,
            Some(Ok(Reply::Chat(chat))) if chat.disconnected => {
                self.progress = AssignmentProgress::Retry(session);
                self.error = Some(chat.notice.unwrap_or_else(|| {
                    "The session disconnected. Open Sessions to check it.".into()
                }));
            }
            _ if since.elapsed() >= Duration::from_secs(25) => {
                self.progress = AssignmentProgress::Retry(session);
                self.error = Some(
                    "The session is still starting. Your message is ready to retry here.".into(),
                );
            }
            _ => {}
        }
        false
    }

    fn current_task(
        &self,
        call: &mut impl FnMut(Action) -> std::io::Result<Reply>,
        session: Option<u64>,
    ) -> Result<Task, String> {
        let tasks = match call(Action::Tasks) {
            Ok(Reply::Tasks(tasks)) => tasks,
            Ok(Reply::Error(error)) => return Err(error),
            _ => {
                return Err(
                    "Could not verify this task. Check the connection and try again.".into(),
                );
            }
        };
        let current = tasks
            .into_iter()
            .find(|task| task.id == self.task.id)
            .ok_or_else(|| "This task was removed.".to_owned())?;
        let has_expected_link = session.is_some_and(|id| current.sessions.as_slice() == [id]);
        let links_unchanged =
            current.sessions.is_empty() && current.links_version == self.task.links_version;
        if current.done
            || current.version != self.task.version
            || !(has_expected_link || links_unchanged)
        {
            return Err("This task changed in another window. Review the changes in Tasks.".into());
        }
        Ok(current)
    }

    fn link_and_send(
        &mut self,
        session: u64,
        call: &mut impl FnMut(Action) -> std::io::Result<Reply>,
    ) -> Option<Task> {
        self.progress = AssignmentProgress::Retry(session);
        let current = match self.current_task(call, Some(session)) {
            Ok(task) => task,
            Err(error) => {
                self.error = Some(error);
                return None;
            }
        };
        let linked = if current.sessions.contains(&session) {
            current
        } else {
            match call(Action::LinkTaskSession {
                task: current.id,
                version: current.version,
                links_version: current.links_version,
                session,
                linked: true,
            }) {
                Ok(Reply::Task(task)) => task,
                Ok(Reply::Error(error)) => {
                    // Nothing went out, so another agent can still take it.
                    if self.group.is_some() {
                        self.progress = AssignmentProgress::Review;
                    }
                    self.error = Some(error);
                    return None;
                }
                _ => {
                    self.error = Some("The task link is unconfirmed. Retry to check this session's link before sending.".into());
                    return None;
                }
            }
        };
        self.error = match call(Action::CodexSend {
            session,
            text: self.prompt(),
            quote: None,
            draft_version: None,
        }) {
            Ok(Reply::Queued) => {
                self.progress = AssignmentProgress::Sent;
                None
            }
            Ok(Reply::Error(error)) => Some(error),
            _ => {
                self.progress = AssignmentProgress::Unconfirmed;
                Some(
                    "Delivery is unconfirmed. Check the linked conversation before sending again."
                        .into(),
                )
            }
        };
        Some(linked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, path::Path};

    fn task() -> Task {
        Task {
            id: 14,
            version: 2,
            title: "Check release".into(),
            notes: "Collect the logs\r\nCheck the output".into(),
            done: false,
            updated_at: None,
            sessions: Vec::new(),
            links_version: None,
            account: Default::default(),
        }
    }

    fn ready_chat() -> Reply {
        serde_json::from_value(serde_json::json!({
            "result": "chat",
            "data": {
                "ready": true, "working": false, "disconnected": false,
                "messages": [], "pending": [], "notice": null, "queued": [],
                "draft": togle_session::Draft::default(),
            },
        }))
        .expect("fixture chat")
    }

    fn profile(provider: Provider, id: &str, name: &str) -> AgentProfile {
        AgentProfile {
            provider,
            id: id.into(),
            name: name.into(),
        }
    }

    #[test]
    fn a_folder_counts_once_someone_chose_it() {
        let ctx = egui::Context::default();
        let dialog = crate::file_dialog::MadeUp::over(&ctx);
        let mut assignment = TaskAssignment::new(task());
        for (chosen, folder) in [(None, None), (Some("project"), Some("project"))] {
            assignment.choosing.open(&ctx, FileDialog::folder(), ());
            assignment.take_folder();
            assert_eq!(assignment.folder, None);
            dialog.choose(chosen);
            assignment.take_folder();
            assert_eq!(assignment.folder.as_deref(), folder);
            assert!(!assignment.choosing.waits());
        }
    }

    #[test]
    fn retries_a_lost_link_receipt_with_the_same_session_and_sends_once() {
        let task = task();
        let mut assignment = TaskAssignment::new(task.clone());
        let agent = profile(Provider::Claude, "personal", "Personal");
        let linked = Cell::new(false);
        let launches = Cell::new(0);
        let sends = Cell::new(0);
        let mut host = |action| match action {
            Action::Tasks => {
                let mut current = task.clone();
                if linked.get() {
                    current.sessions.push(71);
                    current.links_version = Some(1);
                }
                Ok(Reply::Tasks(vec![current]))
            }
            Action::LaunchProfile { provider, id, .. } => {
                assert_eq!(provider, Provider::Claude);
                assert_eq!(id, "personal");
                launches.set(launches.get() + 1);
                let session = serde_json::from_value(serde_json::json!({
                    "id": 71,
                    "pid": 713,
                    "folder": "fixture",
                    "cli": {"provider":"claude","id":"personal","name":"Personal"}
                }))
                .expect("fixture session");
                Ok(Reply::Started(session))
            }
            Action::LinkTaskSession {
                task: 14,
                version: 2,
                links_version: None,
                session: 71,
                linked: true,
            } => {
                assert!(!linked.replace(true));
                Err(std::io::Error::other("link receipt lost"))
            }
            Action::CodexSend {
                session: 71,
                text,
                quote: None,
                draft_version: None,
            } => {
                assert!(linked.get());
                assert_eq!(text, "Check release\n\nCollect the logs\nCheck the output");
                sends.set(sends.get() + 1);
                Ok(Reply::Queued)
            }
            _ => panic!("unexpected assignment request"),
        };
        assignment.start(&agent, Path::new("fixture"), &mut host);
        assert!(matches!(
            assignment.progress,
            AssignmentProgress::Starting { session: 71, .. }
        ));
        assert!(assignment.link_and_send(71, &mut host).is_none());
        assert_eq!(sends.get(), 0);
        assert!(matches!(assignment.progress, AssignmentProgress::Retry(71)));

        assignment.start(&agent, Path::new("fixture"), &mut host);
        let updated = assignment
            .link_and_send(71, &mut host)
            .expect("linked task");
        assert_eq!(updated.title, task.title);
        assert_eq!(updated.notes, task.notes);
        assert_eq!(updated.sessions, vec![71]);
        assert!(assignment.finished());
        assert_eq!(launches.get(), 1);
        assert_eq!(sends.get(), 1);
    }

    #[test]
    fn stops_when_launch_cannot_be_confirmed() {
        let task = task();
        let mut assignment = TaskAssignment::new(task.clone());
        let agent = profile(Provider::Codex, "personal", "Personal");
        let launches = Cell::new(0);
        let mut host = |action| match action {
            Action::Tasks => Ok(Reply::Tasks(vec![task.clone()])),
            Action::LaunchProfile { .. } => {
                launches.set(launches.get() + 1);
                Err(std::io::Error::other("launch receipt lost"))
            }
            _ => panic!("unexpected assignment request"),
        };
        assignment.start(&agent, Path::new("fixture"), &mut host);
        assignment.start(&agent, Path::new("fixture"), &mut host);
        assert!(matches!(
            assignment.progress,
            AssignmentProgress::Unconfirmed
        ));
        assert_eq!(launches.get(), 1);
    }

    #[test]
    fn stops_when_delivery_cannot_be_confirmed_and_keeps_the_link() {
        let mut task = task();
        let mut assignment = TaskAssignment::new(task.clone());
        assignment.wait_for(71);
        task.sessions.push(71);
        task.links_version = Some(1);
        let sends = Cell::new(0);
        let mut host = |action| match action {
            Action::Tasks => Ok(Reply::Tasks(vec![task.clone()])),
            Action::CodexSend { session: 71, .. } => {
                sends.set(sends.get() + 1);
                Err(std::io::Error::other("send receipt lost"))
            }
            _ => panic!("unexpected assignment request"),
        };

        let linked = assignment
            .link_and_send(71, &mut host)
            .expect("linked task");
        assert_eq!(linked.sessions, vec![71]);
        assert!(matches!(
            assignment.progress,
            AssignmentProgress::Unconfirmed
        ));
        // It waits for no agent any more, so nothing goes out again.
        assert!(!assignment.takes_words(Some(Ok(ready_chat()))));
        assert_eq!(sends.get(), 1);
    }

    fn session(id: u64, provider: &str, name: &str) -> Session {
        serde_json::from_value(serde_json::json!({
            "id": id, "pid": id + 1000, "folder": format!("C:/work/place-{id}"),
            "updated_at": id, "label": format!("Session {id}"),
            "cli": {"provider": provider, "id": name.to_lowercase(), "name": name},
        }))
        .expect("fixture session")
    }

    /// TSK-04. The agents that can take the task are open, belong to its
    /// account and work on no other one.
    #[test]
    fn offers_only_the_sessions_that_can_take_the_task() {
        let mut sessions = vec![
            session(1, "codex", "Work"),
            session(2, "claude", "Personal"),
            session(3, "codex", "Work"),
            session(4, "claude", "Work 2"),
            session(5, "codex", "Work"),
            session(6, "codex", "Studio"),
        ];
        sessions[4].ended = true;
        let names = SessionNames::local(&sessions, &Default::default());
        let (setup, busy) = (LocalSetup::default(), BTreeSet::from([3]));
        let mut around = Around {
            computer: "This computer",
            setup: &setup,
            folder: "C:/work",
            sessions: &sessions,
            names: &names,
            leads: &[],
            busy: &busy,
            accounts: true,
        };
        let offered = |around: &Around<'_>, account| -> Vec<u64> {
            let groups = around.groups(account);
            groups.iter().map(|one| one.at.0).collect()
        };
        assert_eq!(offered(&around, TaskAccount::Work), [6, 4, 1]);
        assert_eq!(offered(&around, TaskAccount::Personal), [6, 2]);
        let first = &around.groups(TaskAccount::Personal)[1];
        assert_eq!(first.at, (2, 1002));
        assert!(
            first.label.ends_with(" · place-2 · Claude Code"),
            "{}",
            first.label
        );
        // A host that keeps no accounts can't tell them apart.
        around.accounts = false;
        assert_eq!(offered(&around, TaskAccount::Work), [6, 4, 2, 1]);
    }

    /// The list has the agents of the account, and starts with its default.
    #[test]
    fn a_new_group_starts_with_the_default_of_the_account() {
        let all = [
            profile(Provider::Codex, "work", "Work"),
            profile(Provider::Claude, "work", "Work"),
            profile(Provider::Codex, "home", "Personal"),
        ];
        let agents = serde_json::json!([
            {"provider": "codex", "executable": "codex"},
            {"provider": "claude", "executable": "claude"},
        ]);
        let mut setup = LocalSetup {
            agents: serde_json::from_value(agents).expect("fixture agents"),
            profiles: all.to_vec(),
            defaults: Some(vec![all[1].schedule_key()]),
            ..LocalSetup::default()
        };
        let chosen = |setup: &LocalSetup, account, accounts| {
            let names = SessionNames::default();
            let around = Around {
                computer: "This computer",
                setup,
                folder: "C:/work",
                sessions: &[],
                names: &names,
                leads: &[],
                busy: &BTreeSet::new(),
                accounts,
            };
            let (profiles, at) = around.profiles(account);
            (profiles.len(), at.map(|at| profiles[at].clone()))
        };
        assert_eq!(
            chosen(&setup, TaskAccount::Work, true),
            (2, Some(all[1].clone()))
        );
        assert_eq!(
            chosen(&setup, TaskAccount::Personal, true),
            (1, Some(all[2].clone()))
        );
        assert_eq!(
            chosen(&setup, TaskAccount::Personal, false),
            (3, Some(all[1].clone()))
        );
        setup.profiles.pop();
        assert_eq!(chosen(&setup, TaskAccount::Personal, true), (0, None));
    }

    /// The dialog goes on while the host works, and a second press or a close
    /// starts nothing again.
    #[test]
    fn a_slow_start_holds_no_frame_and_goes_on_after_the_dialog_closed() {
        use crate::made_up_host::Held;
        let kept = task();
        let host = Held::start(move |action| {
            Some(match action {
                Action::Tasks => Reply::Tasks(vec![kept.clone()]),
                Action::LaunchProfile { .. } => Reply::Started(session(71, "claude", "Personal")),
                _ => panic!("unexpected assignment request"),
            })
        });
        let (mut client, _window) = host.client();
        let mut assignment = TaskAssignment::new(task());
        let agent = profile(Provider::Claude, "personal", "Personal");
        let start = move |own: &mut TaskAssignment, host: &mut Client| {
            own.start(&agent, Path::new("fixture"), &mut |action| {
                host.call(action)
            });
            None
        };
        assert!(assignment.take_step(&mut client, start).is_none());
        assert_eq!(assignment.working(), Some("Starting the agent…"));
        assert!(assignment.has_unfinished_input());
        // Words and changes that come now are for a task that is on its way.
        assignment.ask("Something else");
        assignment.refresh_review(Task {
            title: "Another".into(),
            ..task()
        });
        assert_eq!(assignment.prompt(), task().agent_prompt());
        host.hold(false);
        Held::until(|| {
            assert!(assignment.settle(&client).is_none());
            assignment.working().is_none().then_some(())
        });
        assert!(matches!(
            assignment.progress,
            AssignmentProgress::Starting { session: 71, .. }
        ));
        assert_eq!(host.asked(), ["Tasks", "LaunchProfile"]);
    }

    /// The task goes to the session that someone chose and to no new one.
    #[test]
    fn an_open_agent_takes_the_task_without_a_new_session() {
        let task = task();
        let mut assignment = TaskAssignment::new(task.clone());
        assignment.ask("Check it on a small screen");
        assignment.group = Some((71, 713));
        let refuses = Cell::new(true);
        let sent = Cell::new(0);
        let mut host = |action| match action {
            Action::Tasks => Ok(Reply::Tasks(vec![task.clone()])),
            Action::LinkTaskSession { .. } if refuses.get() => Ok(Reply::Error(
                "Wait until this conversation has been saved".into(),
            )),
            Action::LinkTaskSession {
                task: 14,
                session,
                linked: true,
                ..
            } => {
                let mut linked = task.clone();
                linked.sessions.push(session);
                Ok(Reply::Task(linked))
            }
            Action::CodexSend { session, text, .. } => {
                assert_eq!(session, 72);
                assert!(text.ends_with("Check the output\n\nCheck it on a small screen"));
                sent.set(sent.get() + 1);
                Ok(Reply::Queued)
            }
            _ => panic!("unexpected assignment request"),
        };
        assert!(assignment.hand_over(71, &mut host).is_none());
        // Nothing went out, so someone can choose another agent.
        assert!(matches!(assignment.progress, AssignmentProgress::Review));
        assert!(assignment.error.is_some());
        assert_eq!(sent.get(), 0);

        refuses.set(false);
        assignment.group = Some((72, 723));
        let linked = assignment.hand_over(72, &mut host).expect("linked task");
        assert_eq!(linked.sessions, [72]);
        assert!(assignment.finished());
        assert_eq!(sent.get(), 1);
    }
}
