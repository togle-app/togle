use eframe::egui;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::ui::{Density, ProjectTaskEditor};
use togle_session::{
    Action, PairedHost, PairedProjectTask, ProjectTaskChange, ProjectTaskEdit, Reply,
};

mod conversation;
pub(super) use conversation::Conversation;

const ROSTER_REFRESH: Duration = Duration::from_secs(3);
const REPORT_REFRESH: Duration = Duration::from_secs(5);
const REPORT_LIFETIME: Duration = Duration::from_secs(15);
const UNDO_LIFETIME: Duration = Duration::from_secs(20);
const MAX_PENDING: usize = 4;

#[derive(Default)]
pub struct PairedTasks {
    sources: BTreeMap<String, Source>,
    roster_checked: Option<Instant>,
    generation: u64,
}

struct Source {
    name: String,
    server: bool,
    scope: String,
    requested: Option<Instant>,
    ticket: Option<u64>,
    report: Option<(Instant, Vec<PairedProjectTask>)>,
    /// The last report ran out, and the device has not answered since.
    lapsed: bool,
    editors: BTreeMap<u64, ProjectTaskEditor>,
    saving: Option<(u64, ProjectTaskChange)>,
    /// A task that someone wants back as it was, whether it is done now, and
    /// when someone asked.
    undo: Option<(u64, bool, Instant)>,
    /// The change in progress takes back the one before, so nobody needs a
    /// message about it.
    quiet: bool,
    news: Option<News>,
}

/// How a change on another computer ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum News {
    Marked { task: u64, done: bool },
    Failed(String),
}

/// Reference only. An open review is rebuilt from a new report by the
/// original pairing, even when another device uses the same task number.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct TaskReference {
    device: String,
    scope: String,
    id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expected_agent: Option<String>,
}

impl PairedTasks {
    pub(crate) fn reference(&self, (device, id): &(String, u64)) -> Option<TaskReference> {
        let source = self.sources.get(device)?;
        source
            .fresh(Instant::now())?
            .iter()
            .find(|row| row.id == *id)?;
        Some(TaskReference {
            device: device.clone(),
            scope: source.scope.clone(),
            id: *id,
            expected_agent: None,
        })
    }

    pub(crate) fn created(
        &mut self,
        device: String,
        scope: String,
        id: u64,
        agent: String,
    ) -> TaskReference {
        // Never satisfy a new task shortcut using a report from before Send.
        self.roster_checked = None;
        if let Some(source) = self
            .sources
            .get_mut(&device)
            .filter(|source| source.scope == scope)
        {
            source.requested = None;
        }
        TaskReference {
            device,
            scope,
            id,
            expected_agent: Some(agent),
        }
    }

    pub(crate) fn resolve_review(
        &self,
        pending: &mut Option<TaskReference>,
    ) -> Option<(String, u64)> {
        let review = pending.take()?;
        let source = self.sources.get(&review.device)?;
        if source.scope != review.scope {
            return None;
        }
        if let Some(tasks) = source.fresh(Instant::now())
            && (review.expected_agent.is_none()
                || source.report.as_ref().map(|(at, _)| *at) == source.requested)
        {
            return tasks
                .iter()
                .any(|task| {
                    task.id == review.id
                        && review.expected_agent.as_ref().is_none_or(|agent| {
                            !task.done && task.agents.as_slice() == std::slice::from_ref(agent)
                        })
                })
                .then_some((review.device, review.id));
        }
        if source.ticket.is_some() || source.requested.is_none() {
            *pending = Some(review);
        }
        None
    }

    pub(crate) fn pending_edit(&self) -> Option<(String, u64)> {
        self.sources.iter().find_map(|(device, source)| {
            let id = source
                .saving
                .as_ref()
                .map(|(_, change)| change.id)
                .or_else(|| {
                    source
                        .editors
                        .iter()
                        .find(|(_, edit)| edit.editing())
                        .map(|(id, _)| *id)
                })?;
            Some((device.clone(), id))
        })
    }

    pub(super) fn linked_to(&self, host: &PairedHost, key: &str) -> Vec<(u64, String)> {
        let Some(rows) = self
            .sources
            .get(&host.device)
            .filter(|source| Some(&source.scope) == host.project_task_scope.as_ref())
            .and_then(|source| source.fresh(Instant::now()))
        else {
            return Vec::new();
        };
        let mut linked: Vec<_> = rows
            .iter()
            .filter(|row| row.agents.iter().any(|agent| agent == key))
            .collect();
        linked.sort_by_key(|row| row.done);
        linked
            .into_iter()
            .map(|row| (row.id, row.title.clone()))
            .collect()
    }

    pub fn review(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        device: &str,
        id: u64,
        directory: &super::PairedSessions,
    ) -> Option<super::PairedSelection> {
        let source = self.sources.get_mut(device)?;
        let Some(task) = source
            .fresh(Instant::now())
            .and_then(|tasks| tasks.iter().find(|task| task.id == id))
            .cloned()
        else {
            ui.weak("Refreshing shared tasks…");
            return None;
        };
        let editor = source.editors.entry(id).or_default();
        if let Some(change) = editor.show(
            ui,
            Density::Desktop,
            device,
            &source.name,
            &task,
            source.saving.is_some(),
        ) {
            source.save(device, client, change);
            ui.ctx().request_repaint();
            return None;
        }
        if source.saving.is_some() || directory.setup_in_progress() || directory.finishing_input() {
            return None;
        }
        let entry = directory.catalog.entries.get(device)?;
        if entry.host.project_task_scope.as_ref() != Some(&source.scope) {
            return None;
        }
        let report = entry.current(Instant::now())?;
        let agent = editor.open_agent(ui, Density::Desktop, &task, |key| {
            report
                .rows
                .iter()
                .find(|row| {
                    row.key == key
                        && (row.can_read || row.terminal)
                        && togle_native_terminal::ui::is_agent_report(&row.agent, row.can_read)
                })
                .map(|row| row.title.as_str())
        })?;
        Some(super::PairedSelection::Open(device.into(), agent))
    }

    pub fn refresh(&mut self, ctx: &egui::Context, client: &mut Client) {
        ctx.request_repaint_after(ROSTER_REFRESH);
        if self.generation != client.generation() || !client.supports_paired_project_tasks() {
            self.sources.clear();
            self.roster_checked = None;
            self.generation = client.generation();
        }
        if !client.supports_paired_project_tasks() {
            return;
        }
        let now = Instant::now();
        if self
            .roster_checked
            .is_none_or(|checked| now.duration_since(checked) >= ROSTER_REFRESH)
        {
            self.roster_checked = Some(now);
            match client.call(Action::DeviceSetup) {
                Ok(Reply::DeviceSetup(setup)) if setup.available && setup.paired => {
                    self.replace_roster(setup.hosts);
                }
                _ => self.sources.clear(),
            }
        }
        for (device, source) in &mut self.sources {
            if source.fresh(now).is_none() {
                source.lapsed |= source.report.take().is_some();
            }
            if let Some(ticket) = source.ticket {
                source.receive(device, client.call(Action::DeviceRead { ticket }).ok(), now);
            }
            if let Some((ticket, _)) = &source.saving {
                let result = client.call(Action::DeviceRead { ticket: *ticket }).ok();
                source.finish(result);
            }
            source.take_back(device, client, now);
            source.editors.retain(|id, editor| {
                source.report.as_ref().is_some_and(|(_, rows)| {
                    rows.iter().find(|task| task.id == *id).is_some_and(|task| {
                        editor.reconcile(device, task);
                        editor.editing()
                    })
                })
            });
        }
        let pending = self
            .sources
            .values()
            .filter(|source| source.ticket.is_some())
            .count();
        for _ in pending..MAX_PENDING {
            let Some((device, source)) = self
                .sources
                .iter_mut()
                .filter(|(_, source)| {
                    source.ticket.is_none()
                        && source.saving.is_none()
                        && source
                            .requested
                            .is_none_or(|at| now.duration_since(at) >= REPORT_REFRESH)
                })
                .min_by_key(|(_, source)| source.requested)
            else {
                break;
            };
            source.requested = Some(now);
            match client.call(Action::StartPairedProjectTasks {
                device: device.clone(),
            }) {
                Ok(Reply::DeviceReadTicket(ticket)) => source.ticket = Some(ticket),
                _ => {
                    source.report = None;
                    source.lapsed = false;
                }
            }
        }
        if self.generation != client.generation() || !client.supports_paired_project_tasks() {
            self.sources.clear();
            self.roster_checked = None;
        }
        if self
            .sources
            .values()
            .any(|source| source.ticket.is_some() || source.saving.is_some())
        {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// The next message about a change, with the device that it is on.
    pub(crate) fn news(&mut self) -> Option<(String, News)> {
        self.sources
            .iter_mut()
            .find_map(|(device, source)| Some((device.clone(), source.news.take()?)))
    }

    /// Makes a task what it was before someone marked it. The device first
    /// has to report the task as it is now.
    pub(crate) fn undo(&mut self, device: &str, task: u64, done: bool) {
        if let Some(source) = self.sources.get_mut(device) {
            source.undo = Some((task, done, Instant::now()));
            source.requested = None;
        }
    }

    /// Whether the last tasks of a device can stay on the screen while it
    /// sends new ones. They are only for reading.
    pub(crate) fn lapsed(&self, device: &str) -> bool {
        self.sources.get(device).is_some_and(|source| source.lapsed)
    }

    /// Each device's ID, name, whether it's a server, and its tasks.
    pub fn reports(&self) -> impl Iterator<Item = (&str, &str, bool, &[PairedProjectTask])> {
        let now = Instant::now();
        self.sources.iter().filter_map(move |(device, source)| {
            source
                .fresh(now)
                .map(|tasks| (device.as_str(), source.name.as_str(), source.server, tasks))
        })
    }

    fn replace_roster(&mut self, hosts: Vec<PairedHost>) {
        let mut previous = std::mem::take(&mut self.sources);
        for host in hosts {
            let Some(scope) = host.project_task_scope else {
                continue;
            };
            let source = previous
                .remove(&host.device)
                .filter(|source| source.scope == scope);
            let mut source = source.unwrap_or(Source {
                name: String::new(),
                server: false,
                scope,
                requested: None,
                ticket: None,
                report: None,
                lapsed: false,
                editors: BTreeMap::new(),
                saving: None,
                undo: None,
                quiet: false,
                news: None,
            });
            source.name = host.name;
            source.server = host.server;
            self.sources.insert(host.device, source);
        }
    }
}

impl Source {
    fn save(&mut self, device: &str, client: &mut Client, change: ProjectTaskChange) {
        if self.saving.is_some() {
            return;
        }
        self.quiet = false;
        self.news = None;
        let action = Action::StartPairedTaskChange {
            device: device.to_owned(),
            scope: self.scope.clone(),
            change: change.clone(),
        };
        match client.call(action) {
            Ok(Reply::DeviceReadTicket(ticket)) => self.saving = Some((ticket, change)),
            Ok(Reply::Error(error)) => self.news = Some(News::Failed(error)),
            _ => self.news = Some(News::Failed("Check Tasks before trying again.".into())),
        }
    }

    fn take_back(&mut self, device: &str, client: &mut Client, now: Instant) {
        let Some((id, done, asked)) = self.undo.filter(|_| self.saving.is_none()) else {
            return;
        };
        // A change long after the press would surprise people.
        if now.duration_since(asked) > UNDO_LIFETIME {
            self.undo = None;
            let error = "The computer did not answer in time. Open the task to change it.";
            self.news = Some(News::Failed(error.into()));
            return;
        }
        let rows = self.fresh(now).unwrap_or_default();
        let task = rows.iter().find(|task| task.id == id);
        if task.is_some_and(|task| task.revision.is_none()) || rows.is_empty() {
            return;
        }
        // Someone else may have changed it since then.
        let change = task
            .filter(|task| task.done == done)
            .and_then(|task| task.change(ProjectTaskEdit::SetDone { done: !done }));
        self.undo = None;
        if let Some(change) = change {
            self.save(device, client, change);
            self.quiet = true;
        }
    }

    fn fresh(&self, now: Instant) -> Option<&[PairedProjectTask]> {
        self.report.as_ref().and_then(|(requested, tasks)| {
            (now.duration_since(*requested) < REPORT_LIFETIME).then_some(tasks.as_slice())
        })
    }

    fn finish(&mut self, reply: Option<Reply>) {
        if matches!(reply, Some(Reply::DeviceReadPending)) {
            return;
        }
        let Some((_, change)) = self.saving.take() else {
            return;
        };
        // A read started before this command may report the previous title.
        self.ticket = None;
        self.requested = None;
        match reply {
            Some(Reply::Ok) => {
                self.editors.remove(&change.id);
                if let ProjectTaskEdit::SetDone { done } = change.edit
                    && !self.quiet
                {
                    let task = change.id;
                    self.news = Some(News::Marked { task, done });
                }
                if let Some((_, rows)) = &mut self.report
                    && let Some(task) = rows.iter_mut().find(|task| task.id == change.id)
                    && task.revision.as_ref() == Some(&change.revision)
                {
                    match change.edit {
                        ProjectTaskEdit::Rename { title } => task.title = title,
                        ProjectTaskEdit::SetDone { done } => task.done = done,
                    }
                    // Only the subsequent host snapshot may authorize another change.
                    task.revision = None;
                }
            }
            Some(Reply::Error(error)) => self.news = Some(News::Failed(error)),
            _ => {
                let error = "The change was not confirmed. Check Tasks before retrying.";
                self.news = Some(News::Failed(error.into()));
            }
        }
    }

    fn receive(&mut self, expected_device: &str, reply: Option<Reply>, now: Instant) {
        if matches!(reply, Some(Reply::DeviceReadPending)) {
            return;
        }
        self.ticket = None;
        self.lapsed = false;
        self.report = match (reply, self.requested) {
            (
                Some(Reply::PairedProjectTasks {
                    device,
                    scope,
                    tasks: Some(tasks),
                }),
                Some(requested),
            ) if device == expected_device
                && scope == self.scope
                && now.duration_since(requested) < REPORT_LIFETIME =>
            {
                Some((requested, tasks))
            }
            _ => None,
        };
    }
}

#[cfg(test)]
impl PairedTasks {
    pub(in crate::devices) fn from_report(
        host: PairedHost,
        now: Instant,
        task: PairedProjectTask,
    ) -> Self {
        let mut tasks = Self::default();
        let device = host.device.clone();
        tasks.replace_roster(vec![host]);
        let source = tasks.sources.get_mut(&device).unwrap();
        source.requested = Some(now);
        source.report = Some((now, vec![task]));
        tasks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(device: &str, scope: &str) -> PairedHost {
        PairedHost {
            device: device.into(),
            name: device.into(),
            server: false,
            can_start_here: false,
            group_changes: None,
            task_creation: None,
            chat_access: None,
            terminal_access: None,
            project_tasks: None,
            services: None,
            task_changes: false,
            agent_usage: Some(false),
            project_task_scope: Some(scope.into()),
        }
    }

    #[test]
    fn reveal_uses_the_original_device_and_task_id_instead_of_the_write_ticket() {
        let mut tasks = PairedTasks::default();
        let devices = || vec![host("home", "one"), host("work", "two")];
        tasks.replace_roster(devices());
        let change = ProjectTaskChange {
            id: 18,
            revision: togle_session::ProjectTaskRevision {
                version: 7,
                links: 2,
                grant: "a".repeat(32),
                can_rename: true,
            },
            edit: ProjectTaskEdit::Rename {
                title: "Draft".into(),
            },
        };
        tasks.sources.get_mut("work").unwrap().saving = Some((71, change.clone()));
        assert_eq!(tasks.pending_edit(), Some(("work".into(), 18)));
        tasks.sources.get_mut("home").unwrap().saving = Some((84, change));
        assert_eq!(tasks.pending_edit(), Some(("home".into(), 18)));
        tasks
            .sources
            .get_mut("home")
            .unwrap()
            .finish(Some(Reply::Ok));
        assert_eq!(tasks.pending_edit(), Some(("work".into(), 18)));
        tasks.replace_roster(vec![host("home", "one"), host("work", "new")]);
        assert_eq!(tasks.pending_edit(), None);
    }

    #[test]
    fn paired_tasks_are_scoped_and_disappear_on_expiry_revocation_or_pairing_change() {
        let now = Instant::now();
        let mut tasks = PairedTasks::default();
        tasks.replace_roster(vec![host("first", "scope-1"), host("other", "scope-2")]);
        let report = |device: &str, scope: &str, title: &str| Reply::PairedProjectTasks {
            device: device.into(),
            scope: scope.into(),
            tasks: Some(vec![PairedProjectTask {
                agents: vec!["7".into()],
                id: 1,
                title: title.into(),
                done: false,
                revision: None,
            }]),
        };
        let first = tasks.sources.get_mut("first").unwrap();
        first.requested = Some(now);
        first.receive("first", Some(report("other", "scope-2", "Wrong host")), now);
        assert!(first.fresh(now).is_none());
        first.receive(
            "first",
            Some(report("first", "scope-2", "Wrong scope")),
            now,
        );
        assert!(first.fresh(now).is_none());
        first.receive(
            "first",
            Some(report("first", "scope-1", "First remote task")),
            now,
        );
        assert_eq!(first.fresh(now).unwrap()[0].title, "First remote task");
        assert!(first.fresh(now + REPORT_LIFETIME).is_none());
        let other = tasks.sources.get_mut("other").unwrap();
        other.requested = Some(now);
        other.receive(
            "other",
            Some(report("other", "scope-2", "Other remote task")),
            now,
        );
        assert_eq!(
            tasks
                .reports()
                .map(|(key, _, _, rows)| (key, rows[0].id))
                .collect::<Vec<_>>(),
            [("first", 1), ("other", 1)]
        );
        assert_eq!(
            tasks.linked_to(&host("first", "scope-1"), "7"),
            [(1, "First remote task".to_string())]
        );
        assert!(tasks.linked_to(&host("first", "scope-2"), "7").is_empty());
        assert!(tasks.linked_to(&host("first", "scope-1"), "8").is_empty());
        let mut pending = Some(tasks.created("first".into(), "scope-1".into(), 1, "7".into()));
        assert!(tasks.resolve_review(&mut pending).is_none() && pending.is_some());
        let first = tasks.sources.get_mut("first").unwrap();
        let later = Instant::now();
        first.requested = Some(later);
        first.receive(
            "first",
            Some(report("first", "scope-1", "Correct task")),
            later,
        );
        let mut different = pending.clone();
        different.as_mut().unwrap().expected_agent = Some("17".into());
        assert!(tasks.resolve_review(&mut different).is_none() && different.is_none());
        assert_eq!(
            tasks.resolve_review(&mut pending),
            Some(("first".into(), 1))
        );
        let mut resume = tasks.reference(&("other".into(), 1));
        let mut replacement = tasks.reference(&("first".into(), 1));
        assert_eq!(tasks.resolve_review(&mut resume), Some(("other".into(), 1)));
        let mut revoked = tasks.reference(&("other".into(), 1));
        let other = tasks.sources.get_mut("other").unwrap();
        other.receive(
            "other",
            Some(Reply::PairedProjectTasks {
                device: "other".into(),
                scope: "scope-2".into(),
                tasks: None,
            }),
            now,
        );
        assert!(other.fresh(now).is_none());
        assert!(tasks.resolve_review(&mut revoked).is_none() && revoked.is_none());
        tasks.replace_roster(vec![host("first", "new-scope")]);
        assert!(tasks.resolve_review(&mut replacement).is_none() && replacement.is_none());
        assert_eq!(tasks.reports().count(), 0);
        assert!(!tasks.sources.contains_key("other"));
    }
}
