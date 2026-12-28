use crate::archive::Archive;
use crate::save;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use togle_session::{
    JobRun, JobState, Meeting, MeetingCalendar, ScheduledJob, ServiceReport, Task, TaskAccount,
    github::GithubSource,
};

pub(crate) mod account_agents;
mod agent_tasks;
mod broken;
mod checklist;
pub(crate) use checklist::Checklist;
mod follow_ups;
pub(crate) mod inbox;
#[cfg(test)]
mod large;
mod letter_steps;
mod letters;
mod meetings;
#[cfg(feature = "geni-api")]
pub(crate) use meetings::BRIEF_COMES;
mod migration;
mod phone_jobs;
mod phone_todos;
#[cfg_attr(not(feature = "geni-api"), allow(dead_code))]
mod planner;
mod recorded;
mod scheduling;
pub(crate) use phone_jobs::PhoneJob;
#[cfg(feature = "geni-api")]
pub(crate) use phone_jobs::Renewal;
mod services;
mod store;
mod task_list;
#[cfg(feature = "reach-setup")]
pub(crate) use phone_jobs::PHONE_PROFILE;
#[cfg(feature = "geni-api")]
pub(crate) use planner::CHANGED as MEETING_CHANGED;
pub use scheduling::{now, zone};
#[cfg(feature = "geni-api")]
pub(crate) use services::{SERVICE_INSTRUCTIONS, service_time};

pub const FORMAT: u16 = 1;
/// Every list of tasks names the linked sessions.
const MAX_LINKS: usize = 1_000;

#[derive(Clone, Serialize, Deserialize)]
struct Records {
    format: u16,
    next_task: u64,
    tasks: Vec<Task>,
    // Workspace copies carry the recovery IDs even when the live store uses a separate file.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    checklist_ids: BTreeMap<u64, String>,
    #[serde(default)]
    next_job: u64,
    #[serde(default)]
    next_run: u64,
    #[serde(default)]
    jobs: Vec<ScheduledJob>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    job_history: BTreeMap<u64, Vec<JobRun>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    past_jobs: BTreeMap<u64, String>,
    /// Runs that someone started by hand.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    manual_runs: BTreeSet<u64>,
    /// The task that someone made of the report of a run.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    run_tasks: BTreeMap<u64, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    phone_jobs: BTreeMap<u64, PhoneJob>,
    /// Background agents without a schedule. They stay connected.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    ended_checks: BTreeSet<u64>,
    /// The to-dos that a phone added here.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    copied: BTreeMap<u64, phone_todos::Copied>,
    #[serde(default)]
    reports: BTreeMap<u64, ServiceReport>,
    #[serde(default)]
    bindings: BTreeMap<u64, String>,
    /// The checks that read a repository through GitHub CLI instead of an MCP
    /// connection.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    github: BTreeMap<u64, GithubSource>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    inbox_marks: BTreeMap<u64, Vec<services::InboxMark>>,
    #[serde(default)]
    inbox: inbox::Journal,
    #[serde(default)]
    next_meeting: u64,
    #[serde(default)]
    meetings: Vec<Meeting>,
    #[serde(default)]
    meeting_evidence: BTreeMap<u64, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    preparation_reviews: BTreeMap<u64, String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    next_follow_up: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    meeting_follow_ups: BTreeMap<u64, Vec<follow_ups::FollowUp>>,
    /// Which agent accounts may tell something about the meetings of a calendar.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    calendar_access: BTreeMap<String, planner::Access>,
    /// Names the file on the disk when later changes stand beside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    changes: Option<String>,
    /// The terminal and conversations of each account agent.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    account_agents: BTreeMap<String, account_agents::AccountAgent>,
    /// Schedules whose earlier runs go too once this is saved.
    #[serde(skip)]
    forgotten: Vec<u64>,
}

fn is_zero(id: &u64) -> bool {
    *id == 0
}

impl Records {
    /// The records of a computer that has none. The first new one gets the
    /// number after this one.
    fn begin(first: u64) -> Self {
        Self {
            format: FORMAT,
            next_task: first,
            tasks: Vec::new(),
            checklist_ids: BTreeMap::new(),
            next_job: first,
            next_run: first,
            jobs: Vec::new(),
            job_history: BTreeMap::new(),
            past_jobs: BTreeMap::new(),
            manual_runs: BTreeSet::new(),
            run_tasks: BTreeMap::new(),
            phone_jobs: BTreeMap::new(),
            ended_checks: BTreeSet::new(),
            copied: BTreeMap::new(),
            reports: BTreeMap::new(),
            bindings: BTreeMap::new(),
            github: BTreeMap::new(),
            inbox_marks: BTreeMap::new(),
            inbox: inbox::Journal::default(),
            next_meeting: first,
            meetings: Vec::new(),
            meeting_evidence: BTreeMap::new(),
            preparation_reviews: BTreeMap::new(),
            next_follow_up: first,
            meeting_follow_ups: BTreeMap::new(),
            calendar_access: BTreeMap::new(),
            account_agents: BTreeMap::new(),
            changes: None,
            forgotten: Vec::new(),
        }
    }

    /// The account of the source that this job reads, from its title.
    fn job_account(&self, job: u64) -> TaskAccount {
        let found = self.jobs.iter().find(|row| row.id == job);
        found.map_or_else(TaskAccount::default, |row| {
            TaskAccount::named(&row.schedule.title)
        })
    }

    fn calendar_account(&self, calendar: Option<&MeetingCalendar>) -> TaskAccount {
        calendar.map_or_else(TaskAccount::default, |one| self.job_account(one.job))
    }
}

pub struct Workspace {
    path: PathBuf,
    records: Records,
    links: BTreeMap<u64, TaskLinks>,
    links_need_save: bool,
    broken: broken::Broken,
    store: store::Store,
    archive: Archive,
    list: task_list::Log,
    /// How many earlier runs each schedule has. None until someone asks.
    earlier_runs: std::sync::Mutex<Option<BTreeMap<u64, u64>>>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct TaskLinks {
    version: u64,
    sessions: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    updated_at: Option<i64>,
}

impl Workspace {
    #[cfg(test)]
    pub fn open(root: &Path) -> Result<Self> {
        let mut workspace = Self::load(root)?;
        workspace.recover()?;
        Ok(workspace)
    }

    /// Reads the files and changes none of them.
    pub fn load(root: &Path) -> Result<Self> {
        let workspace = Self::start(root)?;
        if let Some((file, _)) = workspace.broken.files.first() {
            let file = root.join(file);
            anyhow::bail!(
                "Could not read the Native Dev workspace. {} is damaged.",
                file.display()
            );
        }
        Ok(workspace)
    }

    /// The same for a host. It goes on without a damaged file, and `recover`
    /// gives that file another name.
    pub fn start(root: &Path) -> Result<Self> {
        let path = root.join(store::FILE);
        let store::Found {
            store,
            records,
            broken,
        } = store::Store::open(root)?;
        let mut broken = broken::Broken::new(broken, records.is_none());
        let mut records = records.unwrap_or_else(|| Records::begin(broken.first_number()));
        ensure!(
            records.format == FORMAT,
            "Update Native Dev to open this workspace"
        );
        let (mut links, imported_links) = match broken.links(root)? {
            Some(links) => (links, false),
            None => {
                let links: BTreeMap<_, _> = records
                    .tasks
                    .iter()
                    .filter(|task| !task.sessions.is_empty())
                    .map(|task| {
                        (
                            task.id,
                            TaskLinks {
                                version: task.links_version.unwrap_or(1),
                                sessions: task.sessions.clone(),
                                updated_at: None,
                            },
                        )
                    })
                    .collect();
                let imported = !links.is_empty();
                (links, imported)
            }
        };
        let original_link_count = links.len();
        let known: BTreeSet<_> = records.tasks.iter().map(|task| task.id).collect();
        links.retain(|id, _| known.contains(id));
        for task in &mut records.tasks {
            task.sessions.clear();
            task.links_version = None;
        }
        Ok(Self {
            path,
            broken,
            store,
            archive: Archive::new(root),
            list: task_list::Log::new(records.tasks.iter().map(|task| task.id))?,
            earlier_runs: std::sync::Mutex::new(None),
            records,
            links_need_save: imported_links || links.len() != original_link_count,
            links,
        })
    }

    pub fn recover(&mut self) -> Result<()> {
        self.leave_damage()?;
        self.persist_pending_links()?;
        self.bring_back_recorded()?;
        self.settle()?;
        let needs_review = |meeting: &Meeting| {
            meeting.device_preparation
                && !self.records.preparation_reviews.contains_key(&meeting.id)
        };
        if self.records.jobs.iter().any(|job| {
            job.enable_on_success
                || job
                    .latest
                    .as_ref()
                    .is_some_and(|run| run.session.is_some() || run.state.active())
        }) || self.records.meetings.iter().any(|meeting| {
            meeting.share_chat
                || meeting.device_captions
                || !meeting.geni_private_sources
                || needs_review(meeting)
        }) {
            let mut recovered = self.records.clone();
            for job in &mut recovered.jobs {
                job.enable_on_success = false;
                if let Some(run) = &mut job.latest {
                    if run.state.active() {
                        run.state = JobState::Interrupted;
                        run.notice =
                            Some("The host stopped before the result was confirmed.".into());
                    }
                    run.session = None;
                }
            }
            // Keep older builds from reopening live meeting access after rollback.
            for meeting in &mut recovered.meetings {
                let expired = needs_review(meeting);
                if meeting.share_chat
                    || meeting.device_captions
                    || !meeting.geni_private_sources
                    || expired
                {
                    if expired {
                        // Legacy consent did not identify a CLI setup. Preserve the
                        // meeting and brief and ask the host to approve again.
                        meeting.device_preparation = false;
                    }
                    meeting.share_chat = false;
                    meeting.device_captions = false;
                    meeting.geni_private_sources = true;
                    meeting.version += 1;
                }
            }
            self.replace(recovered)?;
        }
        Ok(())
    }

    /// Leaves files that an earlier version reads as well.
    pub fn settle(&mut self) -> Result<()> {
        self.store.settle(&self.records)
    }

    pub fn tasks(&self) -> Vec<Task> {
        self.records
            .tasks
            .iter()
            .cloned()
            .map(|task| self.with_links(task))
            .collect()
    }

    pub fn task(&self, id: u64) -> Option<Task> {
        let task = self.records.tasks.iter().find(|task| task.id == id)?;
        Some(self.with_links(task.clone()))
    }

    fn with_links(&self, mut task: Task) -> Task {
        if let Some(links) = self.links.get(&task.id) {
            task.sessions.clone_from(&links.sessions);
            task.updated_at = task.updated_at.max(links.updated_at);
            task.links_version = Some(links.version);
        }
        task
    }

    /// A new task is for work, and a saved one keeps its account.
    pub fn save_task(
        &mut self,
        id: Option<u64>,
        version: Option<u64>,
        title: String,
        notes: String,
        done: bool,
    ) -> Result<Task> {
        self.save_task_for(id, version, title, notes, done, None)
    }

    pub fn save_task_for(
        &mut self,
        id: Option<u64>,
        version: Option<u64>,
        title: String,
        notes: String,
        done: bool,
        account: Option<TaskAccount>,
    ) -> Result<Task> {
        let title = title.trim();
        ensure!(
            !title.is_empty() && title.len() <= 2_000 && !title.chars().any(char::is_control),
            "Enter a task title up to 2 KB"
        );
        ensure!(notes.len() <= 2_000, "Enter task notes up to 2 KB");
        let mut records = self.records.clone();
        let mut task = Task {
            id: 0,
            version: 1,
            title: title.to_owned(),
            notes,
            done,
            updated_at: None,
            sessions: Vec::new(),
            links_version: None,
            account: account.unwrap_or_default(),
        };
        if let Some(id) = id {
            let previous = records
                .tasks
                .iter_mut()
                .find(|task| task.id == id)
                .context("This task is no longer available")?;
            ensure!(
                Some(previous.version) == version,
                "This task changed in another window"
            );
            task.id = id;
            task.account = account.unwrap_or(previous.account);
            task.updated_at = if previous.done != task.done {
                Some(now())
            } else {
                previous.updated_at
            };
            task.version = previous
                .version
                .checked_add(1)
                .context("Task version overflow")?;
            *previous = task.clone();
        } else {
            ensure!(version.is_none(), "A new task has no previous version");
            task = Self::insert_task(&mut records, task)?;
        }
        self.replace(records)?;
        Ok(self.with_links(task))
    }

    fn insert_task(records: &mut Records, mut task: Task) -> Result<Task> {
        records.next_task = records
            .next_task
            .checked_add(1)
            .context("Task ID overflow")?;
        task.id = records.next_task;
        task.updated_at = Some(now());
        records.tasks.push(task.clone());
        Ok(task)
    }

    pub fn remove_task(&mut self, id: u64, version: u64, links_version: Option<u64>) -> Result<()> {
        let mut records = self.records.clone();
        let index = records
            .tasks
            .iter()
            .position(|task| task.id == id)
            .context("This task is no longer available")?;
        ensure!(
            records.tasks[index].version == version,
            "This task changed in another window"
        );
        ensure!(
            self.links.get(&id).map(|links| links.version) == links_version,
            "The task links changed in another window"
        );
        records.tasks.remove(index);
        records.inbox.unlink(id);
        // Commit the removal first. A failed or interrupted link cleanup leaves only
        // an orphan that the next host can discard without changing any existing task.
        self.replace(records)?;
        if self.links.remove(&id).is_some() {
            self.links_need_save = true;
            self.persist_pending_links()
                .context("The task was removed. Its link cleanup will be retried.")?;
        }
        Ok(())
    }

    pub fn link_session(
        &mut self,
        id: u64,
        version: u64,
        links_version: Option<u64>,
        session: u64,
        linked: bool,
    ) -> Result<Task> {
        let task = self
            .records
            .tasks
            .iter()
            .find(|task| task.id == id)
            .context("This task is no longer available")?
            .clone();
        ensure!(
            task.version == version,
            "This task changed in another window"
        );
        let mut links = self.links.clone();
        let selected = links.entry(id).or_default();
        ensure!(
            selected.version == links_version.unwrap_or_default(),
            "The task links changed in another window"
        );
        if selected.sessions.contains(&session) == linked {
            return Ok(self.with_links(task));
        }
        if linked {
            ensure!(
                selected.sessions.len() < MAX_LINKS,
                "This task has too many linked sessions"
            );
            selected.sessions.push(session);
        } else {
            selected.sessions.retain(|id| *id != session);
        }
        selected.version = selected
            .version
            .checked_add(1)
            .context("Task version overflow")?;
        selected.updated_at = Some(now());
        self.persist_links(&links)?;
        self.links = links;
        self.links_need_save = false;
        self.list.changed([id]);
        Ok(self.with_links(task))
    }

    /// The tasks of the same request reach the disk after their links.
    fn persist_links(&self, links: &BTreeMap<u64, TaskLinks>) -> Result<()> {
        let root = self
            .path
            .parent()
            .context("Missing Native Dev workspace directory")?;
        save::first(&root.join(broken::LINKS), serde_json::to_vec(links)?)
    }

    fn replace(&mut self, records: Records) -> Result<()> {
        self.persist_pending_links()?;
        self.commit(records)
    }

    /// Saves new tasks and their links. No task ever stands there without
    /// its links.
    fn replace_with(&mut self, records: Records, links: BTreeMap<u64, TaskLinks>) -> Result<()> {
        self.persist_links(&links)?;
        if let Err(error) = self.commit(records) {
            // A later save must purge the orphan before that ID can be reused.
            self.links_need_save = true;
            self.persist_pending_links()?;
            return Err(error);
        }
        self.links = links;
        self.links_need_save = false;
        Ok(())
    }

    fn commit(&mut self, mut records: Records) -> Result<()> {
        let moved = self.move_earlier_runs(&mut records);
        records.inbox.move_left(&self.archive)?;
        let forgotten = std::mem::take(&mut records.forgotten);
        self.store.save(&self.records, &records)?;
        let before = std::mem::replace(&mut self.records, records);
        self.list.compare(&before.tasks, &self.records.tasks);
        self.forget_earlier_runs(forgotten, moved);
        Ok(())
    }

    fn persist_pending_links(&mut self) -> Result<()> {
        if self.links_need_save {
            self.persist_links(&self.links)?;
            self.links_need_save = false;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_meeting_does_not_publish_an_answer_to_an_older_request() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        let meeting = workspace.save_meeting(None, None, "Before".into(), None, None)?;
        let job = workspace.prepare_meeting(
            meeting.id,
            meeting.version,
            "test".into(),
            root.path().into(),
        )?;
        assert!(workspace.check_manual_job(job.id).is_err());
        assert!(
            workspace
                .enable_job(job.id, job.version, true, now())
                .is_err()
        );
        let (_, mut run) = workspace.claim(job.id, job.version, now(), false, None)?;
        let current = workspace.meeting(meeting.id)?;
        workspace.save_meeting(
            Some(meeting.id),
            Some(current.version),
            "After".into(),
            None,
            None,
        )?;
        run.state = togle_session::JobState::Finished;
        workspace.publish_preparation(meeting.id, run, "Obsolete answer")?;
        let reopened = Workspace::open(root.path())?;
        let detail = reopened.meeting(meeting.id)?;
        assert!(!detail.preparation_current && detail.preparation.is_none());
        assert_eq!(
            reopened.scheduled_jobs(now()).jobs[0]
                .latest
                .as_ref()
                .unwrap()
                .state,
            togle_session::JobState::Interrupted
        );
        Ok(())
    }

    #[test]
    fn recovery_revokes_legacy_live_meeting_access_but_keeps_the_brief_and_thread() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        let meeting = workspace.save_meeting(None, None, "Planning".into(), None, None)?;
        workspace.add_meeting_exchange(
            meeting.id,
            "Question".into(),
            "Answer".into(),
            "fixture".into(),
            false,
        )?;
        let mut records = workspace.records.clone();
        let saved = &mut records.meetings[0];
        saved.share_chat = true;
        saved.device_captions = true;
        saved.device_preparation = true;
        saved.geni_private_sources = false;
        saved.share_preparation = true;
        saved.preparation = Some("Meeting brief".into());
        workspace.replace(records)?;
        let mut reopened = Workspace::open(root.path())?;
        reopened.recover()?;
        let recovered = Workspace::open(root.path())?.meeting(meeting.id)?;
        assert!(
            !recovered.share_chat && !recovered.device_captions && recovered.geni_private_sources
        );
        assert!(!recovered.device_preparation);
        assert!(recovered.share_preparation);
        assert_eq!(recovered.preparation.as_deref(), Some("Meeting brief"));
        assert_eq!(recovered.geni_history.last().unwrap().text, "Answer");
        assert_eq!(recovered.version, meeting.version + 1);
        reopened.recover()?;
        assert_eq!(reopened.meeting(meeting.id)?.version, recovered.version);
        Ok(())
    }

    #[test]
    fn tasks_survive_host_reopen_and_reject_stale_edits() {
        let root = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(root.path()).unwrap();
        let saved = workspace
            .save_task(
                None,
                None,
                "Review the release".into(),
                "Check the notes".into(),
                false,
            )
            .unwrap();
        assert!(!saved.done);
        assert!(saved.updated_at.is_some());
        let finished = workspace
            .save_task(
                Some(saved.id),
                Some(saved.version),
                saved.title.clone(),
                saved.notes.clone(),
                true,
            )
            .unwrap();
        assert!(finished.done);
        drop(workspace);
        let mut recovered = Workspace::open(root.path()).unwrap();
        let row = recovered.tasks().pop().unwrap();
        assert_eq!(row.id, saved.id);
        assert_eq!(row.version, finished.version);
        assert_eq!(row.updated_at, finished.updated_at);
        assert!(row.done);
        assert!(
            recovered
                .save_task(
                    Some(saved.id),
                    Some(saved.version),
                    saved.title,
                    saved.notes,
                    false
                )
                .is_err()
        );
    }
}
