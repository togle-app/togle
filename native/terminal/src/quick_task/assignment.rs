use super::{launch_terminal, project_picker, valid_assignment_prompt};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::ui::{
    Answer, Answers, Density, Dialog,
    page::{ButtonStyle, Field, Select, Words},
};
use togle_session::{Action, AgentProfile, Provider, Reply, Task};

enum AssignmentProgress {
    Review,
    Starting { session: u64, since: Instant },
    Retry(u64),
    Unconfirmed,
    Sent,
}

pub(crate) struct TaskAssignment {
    task: Task,
    prompt: String,
    profile: Option<(Provider, String)>,
    project: Option<PathBuf>,
    progress: AssignmentProgress,
    checked: Option<Instant>,
    error: Option<String>,
}

impl TaskAssignment {
    pub(crate) fn has_unfinished_input(&self) -> bool {
        match self.progress {
            AssignmentProgress::Review => {
                self.prompt != self.task.agent_prompt()
                    || self.profile.is_some()
                    || self.project.is_some()
            }
            AssignmentProgress::Sent => false,
            _ => true,
        }
    }

    pub(crate) fn new(task: Task) -> Self {
        Self {
            prompt: task.agent_prompt(),
            task,
            profile: None,
            project: None,
            progress: AssignmentProgress::Review,
            checked: None,
            error: None,
        }
    }

    pub(crate) fn refresh_review(&mut self, task: Task) {
        let can_review = match self.progress {
            AssignmentProgress::Review => true,
            AssignmentProgress::Retry(session) => {
                task.sessions.is_empty() || task.sessions == [session]
            }
            _ => false,
        };
        if can_review && !task.done {
            if self.prompt == self.task.agent_prompt() {
                self.prompt = task.agent_prompt();
            }
            self.task = task;
            self.error = None;
        }
    }

    pub(crate) fn finished(&self) -> bool {
        matches!(self.progress, AssignmentProgress::Sent)
    }

    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        profiles: &[&AgentProfile],
        folder: &str,
    ) -> (bool, Option<Task>) {
        let updated = self.poll(ctx, &mut |action| client.call(action));
        if self.finished() {
            return (false, updated);
        }
        let mut confirm = false;
        let mut retry = None;
        let mut close = false;
        let density = Density::Desktop;
        let id = egui::Id::new(("assign-task", self.task.id));
        let dialog = Dialog::new(id, density).form().show(ctx, |ui| {
            Words::Heading.show(ui, density, "Start with an agent");
            Words::Note.show(ui, density, &self.task.title);
            let can_edit = matches!(
                self.progress,
                AssignmentProgress::Review | AssignmentProgress::Retry(_)
            );
            let mut chosen = None;
            if matches!(self.progress, AssignmentProgress::Review) {
                chosen = profiles.iter().position(|profile| {
                    self.profile.as_ref().is_some_and(|(provider, id)| {
                        *provider == profile.provider && *id == profile.id
                    })
                });
                let names: Vec<_> = profiles.iter().map(|profile| profile.label()).collect();
                let mut choices = Vec::with_capacity(names.len() + 1);
                if chosen.is_none() {
                    choices.push((None, "Choose an agent profile"));
                }
                choices.extend(names.iter().enumerate().map(|(i, name)| (Some(i), &**name)));
                let agent = Select {
                    label: "Agent",
                    choices: &choices,
                };
                if agent.show(ui, density, &mut chosen) {
                    self.profile = chosen.map(|index| {
                        let profile = profiles[index];
                        (profile.provider, profile.id.clone())
                    });
                }
                Words::Title.show(ui, density, "This computer");
                project_picker(ui, &mut self.project, folder);
            }
            ui.add_enabled_ui(can_edit, |ui| {
                Field::text("Message", "What should the agent do?", usize::MAX, 5).show(
                    ui,
                    density,
                    &mut self.prompt,
                );
            });
            let valid = valid_assignment_prompt(&self.prompt);
            if !valid && !self.prompt.is_empty() {
                let limit = "Enter a task message up to 4,000 characters.";
                Words::Note.show(ui, density, limit);
            }
            if let Some(error) = &self.error {
                Words::Problem.show(ui, density, error);
            }
            let (label, ready) = match self.progress {
                AssignmentProgress::Review => ("Start and send", valid && chosen.is_some()),
                AssignmentProgress::Retry(_) => ("Retry with this session", valid),
                AssignmentProgress::Starting { .. } => ("Connecting to the agent…", false),
                AssignmentProgress::Unconfirmed | AssignmentProgress::Sent => {
                    ("Start and send", false)
                }
            };
            let answers = Answers::new(label, ButtonStyle::Primary).cancel("Close");
            match answers.enabled(ready).show(ui, density) {
                Some(Answer::Confirm) => match self.progress {
                    AssignmentProgress::Retry(session) => retry = Some(session),
                    _ => confirm = true,
                },
                Some(_) => close = true,
                None => (),
            }
        });
        if confirm {
            self.start(folder, &mut |action| client.call(action));
            ctx.request_repaint();
        }
        if let Some(session) = retry {
            self.wait_for(session);
            ctx.request_repaint();
        }
        let keep_open = !close && !dialog.should_close();
        if !keep_open && let AssignmentProgress::Starting { session, .. } = self.progress {
            self.progress = AssignmentProgress::Retry(session);
        }
        (keep_open, updated)
    }

    fn start(&mut self, folder: &str, call: &mut impl FnMut(Action) -> std::io::Result<Reply>) {
        let Some((provider, profile)) = self.profile.clone() else {
            return;
        };
        if !matches!(self.progress, AssignmentProgress::Review)
            || !valid_assignment_prompt(&self.prompt)
        {
            return;
        }
        if let Err(error) = self.current_task(call, None) {
            self.error = Some(error);
            return;
        }
        let folder = self.project.as_deref().unwrap_or_else(|| Path::new(folder));
        match call(launch_terminal(provider, &profile, folder)) {
            Ok(Reply::Started(session)) => self.wait_for(session.id),
            Ok(Reply::Error(error)) => self.error = Some(error),
            _ => {
                self.progress = AssignmentProgress::Unconfirmed;
                self.error = Some("The host did not confirm whether the agent started. Check Agents before starting it again.".into());
            }
        }
    }

    fn wait_for(&mut self, session: u64) {
        self.progress = AssignmentProgress::Starting {
            session,
            since: Instant::now(),
        };
        self.checked = None;
        self.error = None;
    }

    fn poll(
        &mut self,
        ctx: &egui::Context,
        call: &mut impl FnMut(Action) -> std::io::Result<Reply>,
    ) -> Option<Task> {
        let AssignmentProgress::Starting { session, since } = self.progress else {
            return None;
        };
        let interval = Duration::from_millis(250);
        ctx.request_repaint_after(interval);
        if self.checked.is_some_and(|last| last.elapsed() < interval) {
            return None;
        }
        self.checked = Some(Instant::now());
        match call(Action::CodexChat { session }) {
            Ok(Reply::Chat(chat)) if chat.ready => return self.link_and_send(session, call),
            Ok(Reply::Chat(chat)) if chat.disconnected => {
                self.progress = AssignmentProgress::Retry(session);
                self.error = Some(chat.notice.unwrap_or_else(|| {
                    "The session disconnected. Open Agents to check it.".into()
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
        None
    }

    fn current_task(
        &self,
        call: &mut impl FnMut(Action) -> std::io::Result<Reply>,
        session: Option<u64>,
    ) -> Result<Task, String> {
        let tasks =
            match call(Action::Tasks) {
                Ok(Reply::Tasks(tasks)) => tasks,
                Ok(Reply::Error(error)) => return Err(error),
                _ => return Err(
                    "Could not verify this task with the host. Check the connection and try again."
                        .into(),
                ),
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
            text: self.prompt.clone(),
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
    use std::cell::Cell;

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
        }
    }

    #[test]
    fn retries_a_lost_link_receipt_with_the_same_session_and_sends_once() {
        let task = task();
        let mut assignment = TaskAssignment::new(task.clone());
        assignment.profile = Some((Provider::Claude, "personal".into()));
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
        assignment.start("fixture", &mut host);
        assert!(matches!(
            assignment.progress,
            AssignmentProgress::Starting { session: 71, .. }
        ));
        assert!(assignment.link_and_send(71, &mut host).is_none());
        assert_eq!(sends.get(), 0);
        assert!(matches!(assignment.progress, AssignmentProgress::Retry(71)));

        assignment.start("fixture", &mut host);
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
        assignment.profile = Some((Provider::Codex, "personal".into()));
        let launches = Cell::new(0);
        let mut host = |action| match action {
            Action::Tasks => Ok(Reply::Tasks(vec![task.clone()])),
            Action::LaunchProfile { .. } => {
                launches.set(launches.get() + 1);
                Err(std::io::Error::other("launch receipt lost"))
            }
            _ => panic!("unexpected assignment request"),
        };
        assignment.start("fixture", &mut host);
        assignment.start("fixture", &mut host);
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
        assert!(
            assignment
                .poll(&egui::Context::default(), &mut host)
                .is_none()
        );
        assert_eq!(sends.get(), 1);
    }
}
