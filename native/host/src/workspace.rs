use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use togle_session::{JobState, Meeting, ScheduledJob, ServiceReport, Task};

mod meetings;
mod migration;
mod scheduling;
mod services;
pub use scheduling::now;

pub const FORMAT: u16 = 1;
const MAX_TASKS: usize = 160;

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
    #[serde(default)]
    reports: BTreeMap<u64, ServiceReport>,
    #[serde(default)]
    bindings: BTreeMap<u64, String>,
    #[serde(default)]
    next_meeting: u64,
    #[serde(default)]
    meetings: Vec<Meeting>,
    #[serde(default)]
    meeting_evidence: BTreeMap<u64, Vec<String>>,
}

pub struct Workspace {
    path: PathBuf,
    records: Records,
    links: BTreeMap<u64, TaskLinks>,
    links_need_save: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct TaskLinks {
    version: u64,
    sessions: Vec<u64>,
}

impl Workspace {
    #[cfg(test)]
    pub fn open(root: &Path) -> Result<Self> {
        let mut workspace = Self::load(root)?;
        workspace.recover()?;
        Ok(workspace)
    }

    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join("workspace.json");
        let mut records = match File::open(&path) {
            Ok(file) => serde_json::from_reader::<_, Records>(file)
                .context("Could not read the Native Dev workspace")?,
            Err(error) if error.kind() == ErrorKind::NotFound => Records {
                format: FORMAT,
                next_task: 0,
                tasks: Vec::new(),
                checklist_ids: BTreeMap::new(),
                next_job: 0,
                next_run: 0,
                jobs: Vec::new(),
                reports: BTreeMap::new(),
                bindings: BTreeMap::new(),
                next_meeting: 0,
                meetings: Vec::new(),
                meeting_evidence: BTreeMap::new(),
            },
            Err(error) => return Err(error.into()),
        };
        ensure!(
            records.format == FORMAT,
            "Update Native Dev to open this workspace"
        );
        let (mut links, imported_links) = match File::open(root.join("task-links.json")) {
            Ok(file) => (
                serde_json::from_reader::<_, BTreeMap<u64, TaskLinks>>(file)
                    .context("Could not read task links")?,
                false,
            ),
            Err(error) if error.kind() == ErrorKind::NotFound => {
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
                            },
                        )
                    })
                    .collect();
                let imported = !links.is_empty();
                (links, imported)
            }
            Err(error) => return Err(error.into()),
        };
        let original_link_count = links.len();
        links.retain(|id, _| records.tasks.iter().any(|task| task.id == *id));
        for task in &mut records.tasks {
            task.sessions.clear();
            task.links_version = None;
        }
        Ok(Self {
            path,
            records,
            links_need_save: imported_links || links.len() != original_link_count,
            links,
        })
    }

    pub fn recover(&mut self) -> Result<()> {
        self.persist_pending_links()?;
        if self.records.jobs.iter().any(|job| {
            job.enable_on_success
                || job
                    .latest
                    .as_ref()
                    .is_some_and(|run| run.session.is_some() || run.state.active())
        }) || self.records.meetings.iter().any(|meeting| {
            meeting.share_chat || meeting.device_captions || !meeting.geni_private_sources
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
                if meeting.share_chat || meeting.device_captions || !meeting.geni_private_sources {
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

    pub fn tasks(&self) -> Vec<Task> {
        self.records
            .tasks
            .iter()
            .cloned()
            .map(|task| self.with_links(task))
            .collect()
    }

    fn with_links(&self, mut task: Task) -> Task {
        if let Some(links) = self.links.get(&task.id) {
            task.sessions.clone_from(&links.sessions);
            task.links_version = Some(links.version);
        }
        task
    }

    pub fn save_task(
        &mut self,
        id: Option<u64>,
        version: Option<u64>,
        title: String,
        notes: String,
        done: bool,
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
            sessions: Vec::new(),
            links_version: None,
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
            task.version = previous
                .version
                .checked_add(1)
                .context("Task version overflow")?;
            *previous = task.clone();
        } else {
            ensure!(version.is_none(), "A new task has no previous version");
            ensure!(
                records.tasks.len() < MAX_TASKS,
                "This Native Dev workspace has reached its task limit"
            );
            records.next_task = records
                .next_task
                .checked_add(1)
                .context("Task ID overflow")?;
            task.id = records.next_task;
            records.tasks.push(task.clone());
        }
        self.replace(records)?;
        Ok(self.with_links(task))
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
                selected.sessions.len() < 16,
                "A task can link up to 16 sessions"
            );
            selected.sessions.push(session);
        } else {
            selected.sessions.retain(|id| *id != session);
        }
        selected.version = selected
            .version
            .checked_add(1)
            .context("Task version overflow")?;
        self.persist_links(&links)?;
        self.links = links;
        self.links_need_save = false;
        Ok(self.with_links(task))
    }

    fn persist_links(&self, links: &BTreeMap<u64, TaskLinks>) -> Result<()> {
        let root = self
            .path
            .parent()
            .context("Missing Native Dev workspace directory")?;
        let file = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer(file.as_file(), links)?;
        file.as_file().sync_all()?;
        file.persist(root.join("task-links.json"))?;
        Ok(())
    }

    fn replace(&mut self, records: Records) -> Result<()> {
        self.persist_pending_links()?;
        self.persist(&records)?;
        self.records = records;
        Ok(())
    }

    fn persist_pending_links(&mut self) -> Result<()> {
        if self.links_need_save {
            self.persist_links(&self.links)?;
            self.links_need_save = false;
        }
        Ok(())
    }

    fn persist(&self, records: &Records) -> Result<()> {
        let root = self
            .path
            .parent()
            .context("Missing Native Dev workspace directory")?;
        let file = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer(file.as_file(), records)?;
        file.as_file().sync_all()?;
        file.persist(&self.path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        )?;
        let mut records = workspace.records.clone();
        let saved = &mut records.meetings[0];
        saved.share_chat = true;
        saved.device_captions = true;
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
