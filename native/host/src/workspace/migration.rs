use super::{FORMAT, Records, Workspace};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::Path,
};
use togle_session::{ImportedConversation, Provider, Reply, Schedule, ScheduledJob, Task};

mod previous;
mod rollback;
pub(super) use rollback::{checklist_id, lower_hex, new_checklist_id};

/// The size of a checklist file that is read into memory.
pub(super) const LIMIT: u64 = 64 * 1024 * 1024;
// Keep deterministically imported IDs in a range ordinary task creation cannot reach.
pub(super) const IMPORTED: u64 = 1 << 48;
const IMPORTED_JOB: u64 = 1 << 51;
const COPY_LIMIT: u64 = 128 * 1024 * 1024;
pub(super) const CHECKLIST_IDS: &str = "task-checklist-ids.json";
const ORIGINAL_AGENT_SESSION: &str = "Original agent session · ";

#[derive(Deserialize, Serialize)]
struct WorkspaceCopy {
    format: String,
    workspace: Records,
}

#[derive(Serialize)]
pub struct CopyPreview {
    tasks: usize,
    links: usize,
    schedules: usize,
    meetings: usize,
}

#[derive(Deserialize)]
struct LegacySchedules {
    format: String,
    schedules: Vec<LegacySchedule>,
    needs_review: usize,
}

#[derive(Deserialize)]
struct LegacySchedule {
    id: String,
    due: i64,
    schedule: Schedule,
}

#[derive(Serialize)]
pub struct ScheduleImport {
    new: usize,
    existing: usize,
    needs_review: usize,
    applied: bool,
}

impl CopyPreview {
    fn from_records(records: &Records) -> Self {
        Self {
            tasks: records.tasks.len(),
            links: records.tasks.iter().map(|task| task.sessions.len()).sum(),
            schedules: records.jobs.len(),
            meetings: records.meetings.len(),
        }
    }
}

impl Workspace {
    pub fn import_legacy_schedules(
        &mut self,
        source: &Path,
        apply: bool,
    ) -> Result<ScheduleImport> {
        ensure!(
            source.is_absolute(),
            "Use an absolute path to a copied schedule list"
        );
        let file = File::open(source).context("Could not open the copied schedule list")?;
        let limit = 2 * 1024 * 1024;
        let metadata = file.metadata()?;
        ensure!(
            metadata.is_file() && metadata.len() <= limit,
            "The copied schedule list is too large"
        );
        let LegacySchedules {
            format,
            schedules,
            needs_review,
        } = serde_json::from_reader(file.take(limit))
            .context("Could not read the copied schedules")?;
        ensure!(
            format == "togle-legacy-schedules-1" && schedules.len() <= 60 && needs_review <= 60,
            "Choose a compatible legacy schedule export"
        );
        let at = super::now();
        let mut records = self.records.clone();
        let mut result = ScheduleImport {
            new: 0,
            existing: 0,
            needs_review,
            applied: apply,
        };
        for LegacySchedule {
            id,
            due,
            mut schedule,
        } in schedules
        {
            ensure!(
                id.len() == 24
                    && id
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
                "The copy contains an invalid legacy schedule ID"
            );
            let hash = Sha256::digest(id.as_bytes());
            let job_id =
                IMPORTED_JOB | (u64::from_le_bytes(hash[..8].try_into()?) & (IMPORTED_JOB - 1));
            if records.jobs.iter().any(|job| job.id == job_id) {
                result.existing += 1;
                continue;
            }
            if schedule.meeting.is_some()
                || crate::local::profile(Provider::Codex, &schedule.profile).is_err()
                || super::scheduling::validate(&mut schedule).is_err()
                || !matches!(super::scheduling::next(&schedule, at), Ok(Some(_)))
                || chrono::DateTime::from_timestamp(due, 0).is_none()
            {
                result.needs_review += 1;
                continue;
            }
            records.jobs.push(ScheduledJob {
                id: job_id,
                version: 1,
                schedule,
                enabled: false,
                enable_on_success: false,
                next_at: Some(due),
                latest: None,
            });
            result.new += 1;
        }
        if apply && result.new > 0 {
            self.replace(records)?;
        }
        Ok(result)
    }

    pub fn export_copy(&self, path: &Path) -> Result<CopyPreview> {
        ensure!(
            path.is_absolute(),
            "Use an absolute path for the workspace copy"
        );
        let folder = path
            .parent()
            .context("Choose a new file for the workspace copy")?;
        let mut workspace = self.records.clone();
        workspace.tasks = self.tasks();
        workspace.checklist_ids = self.checklist_ids()?;
        let preview = CopyPreview::from_records(&workspace);
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        serde_json::to_writer(
            file.as_file_mut(),
            &WorkspaceCopy {
                format: "togle-native-workspace-1".into(),
                workspace,
            },
        )?;
        ensure!(
            file.as_file().metadata()?.len() <= COPY_LIMIT,
            "The workspace copy is too large"
        );
        file.as_file().sync_all()?;
        file.persist_noclobber(path)
            .context("Choose a new file for the workspace copy")?;
        Ok(preview)
    }

    pub fn preview_copy(source: &Path) -> Result<CopyPreview> {
        Ok(CopyPreview::from_records(&read_copy(source)?))
    }

    pub fn restore_copy(&self, source: &Path) -> Result<CopyPreview> {
        let mut workspace = read_copy(source)?;
        let preview = CopyPreview::from_records(&workspace);
        let folder = self
            .path
            .parent()
            .context("Missing Native Dev workspace directory")?;
        ensure!(
            !self.path.try_exists()? && !folder.join("task-links.json").try_exists()?,
            "Restore the copy into an empty Native Dev workspace"
        );
        self.prepare_restored_checklist_ids(&workspace.checklist_ids)?;
        for job in &mut workspace.jobs {
            job.enabled = false;
            job.enable_on_success = false;
        }
        for meeting in &mut workspace.meetings {
            meeting.stop_sharing();
            meeting.share_chat = false;
            meeting.device_preparation = false;
            meeting.device_captions = false;
        }
        let file = tempfile::NamedTempFile::new_in(folder)?;
        serde_json::to_writer(file.as_file(), &workspace)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(&self.path)
            .context("The Native Dev workspace changed during restore")?;
        Ok(preview)
    }
}

fn read_copy(source: &Path) -> Result<Records> {
    ensure!(
        source.is_absolute(),
        "Use an absolute path for the workspace copy"
    );
    let file = File::open(source).context("Could not open the workspace copy")?;
    let info = file.metadata()?;
    ensure!(
        info.is_file() && info.len() <= COPY_LIMIT,
        "The workspace copy is invalid or too large"
    );
    let WorkspaceCopy { format, workspace } = serde_json::from_reader(file.take(COPY_LIMIT))
        .context("Could not read the Native Dev workspace copy")?;
    ensure!(
        format == "togle-native-workspace-1" && workspace.format == FORMAT,
        "This workspace copy needs a compatible Native Dev host"
    );
    Ok(workspace)
}

impl Workspace {
    fn read_markdown(path: &Path) -> Result<String> {
        ensure!(
            path.is_absolute(),
            "Choose an absolute path to a copied task list"
        );
        let file = File::open(path).context("Could not open the copied task list")?;
        ensure!(file.metadata()?.is_file(), "Choose a Markdown file");
        let mut data = String::new();
        file.take(LIMIT + 1).read_to_string(&mut data)?;
        ensure!(
            data.len() as u64 <= LIMIT,
            "The copied task list is too large"
        );
        Ok(data)
    }

    fn plan_markdown(&self, data: &str) -> Result<(Records, usize, usize)> {
        let mut next = self.records.clone();
        let ids = self.checklist_ids()?;
        let existing_work: BTreeSet<_> = next
            .tasks
            .iter()
            .filter_map(|task| ids.get(&task.id).map(String::as_str))
            .collect();
        let mut known: BTreeSet<_> = next.tasks.iter().map(|task| task.id).collect();
        let mut occurrences = BTreeMap::<_, u32>::new();
        let mut existing = 0;
        let mut added = 0;
        for item in data.trim_start_matches('\u{feff}').lines().filter_map(item) {
            if item.work.is_some_and(|id| existing_work.contains(id)) {
                existing += 1;
                continue;
            }
            let key = if let Some(work) = item.work {
                format!("id:{work}")
            } else {
                let base = (item.title, item.reference);
                let entry = occurrences.entry(base).or_default();
                *entry += 1;
                format!(
                    "row:{}\n{}\n{entry}",
                    item.title,
                    item.reference.unwrap_or("")
                )
            };
            let id = imported_task_id(&key);
            if !known.insert(id) {
                existing += 1;
                continue;
            }
            ensure!(item.title.len() <= 2_000, "A copied task title is too long");
            let notes = item
                .reference
                .map(|reference| format!("{ORIGINAL_AGENT_SESSION}{reference}"))
                .unwrap_or_default();
            ensure!(
                notes.len() <= 2000,
                "A copied task has a link that is too long"
            );
            next.tasks.push(Task {
                id,
                version: 1,
                title: item.title.to_owned(),
                notes,
                done: item.done,
                updated_at: None,
                sessions: Vec::new(),
                links_version: None,
                account: Default::default(),
            });
            added += 1;
        }
        Ok((next, added, existing))
    }

    pub fn import_markdown_tasks(&mut self, path: &Path, apply: bool) -> Result<Reply> {
        let (next, added, existing) = self.plan_markdown(&Self::read_markdown(path)?)?;
        if apply {
            if added > 0 {
                self.replace(next)?;
            }
            if added + existing > 0 {
                let root = self
                    .path
                    .parent()
                    .context("Missing Native Dev workspace directory")?;
                let archives = crate::cli::copied_sessions(root)?;
                self.link_copied_chats(archives.iter().filter_map(|session| {
                    session.imported.as_ref().map(|source| (session.id, source))
                }))?;
            }
        }
        Ok(Reply::TaskImport {
            new: added,
            existing,
            applied: apply,
        })
    }

    pub fn link_copied_chats<'a>(
        &mut self,
        archived: impl IntoIterator<Item = (u64, &'a ImportedConversation)>,
    ) -> Result<()> {
        let by_reference: BTreeMap<_, _> = archived
            .into_iter()
            .filter_map(|(id, source)| {
                let provider = source.provider.key();
                (source.profile == provider
                    || source
                        .profile
                        .strip_prefix(provider)
                        .is_some_and(|suffix| suffix.starts_with('-')))
                .then(|| {
                    (
                        format!(
                            "{ORIGINAL_AGENT_SESSION}{}:{}",
                            source.profile, source.thread
                        ),
                        id,
                    )
                })
            })
            .collect();
        let mut links = self.links.clone();
        let mut changed = false;
        for task in &self.records.tasks {
            if (IMPORTED..2 * IMPORTED).contains(&task.id)
                && !links.contains_key(&task.id)
                && let Some(&session) = by_reference.get(&task.notes)
            {
                links.insert(
                    task.id,
                    super::TaskLinks {
                        version: 1,
                        sessions: vec![session],
                        updated_at: None,
                    },
                );
                changed = true;
            }
        }
        if changed {
            self.persist_links(&links)?;
            self.links = links;
            self.links_need_save = false;
            self.list.changed(self.links.keys().copied());
        }
        Ok(())
    }
}

pub(super) fn imported_task_id(key: &str) -> u64 {
    let hash = Sha256::digest(key.as_bytes());
    let mut low = [0; 8];
    low.copy_from_slice(&hash[..8]);
    IMPORTED | (u64::from_le_bytes(low) & (IMPORTED - 1))
}

pub(super) struct Item<'a> {
    pub title: &'a str,
    pub done: bool,
    pub reference: Option<&'a str>,
    pub work: Option<&'a str>,
}

pub(super) fn item(line: &str) -> Option<Item<'_>> {
    let line = line.trim();
    let first = line.as_bytes().first()?;
    if !b"-*+".contains(first) || !line[1..].starts_with(char::is_whitespace) {
        return None;
    }
    let content = line[1..].trim_start();
    if content.len() < 5 || !content.is_char_boundary(4) {
        return None;
    }
    let done = match content.get(..3)? {
        "[ ]" => false,
        "[x]" | "[X]" => true,
        _ => return None,
    };
    if !content[3..].starts_with(char::is_whitespace) {
        return None;
    }
    let (title, work) = suffix(content[3..].trim_start(), "togle:id=");
    let work = work
        .filter(|value| value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let (title, reference) = suffix(title, "togle:task=");
    (!title.is_empty()).then_some(Item {
        title,
        done,
        reference,
        work,
    })
}

fn suffix<'a>(line: &'a str, marker: &str) -> (&'a str, Option<&'a str>) {
    if let Some((before, comment)) = line.rsplit_once("<!--")
        && let Some(value) = comment
            .strip_suffix("-->")
            .and_then(|inner| inner.trim().strip_prefix(marker))
        && !value.is_empty()
        && !value.chars().any(char::is_whitespace)
    {
        (before.trim_end(), Some(value))
    } else {
        (line.trim_end(), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn restores_workspace_links_and_keeps_copied_schedules_paused() -> Result<()> {
        use togle_session::{Repeat, Schedule};
        let original = tempfile::tempdir()?;
        let copy = original.path().join("workspace-copy.json");
        let mut source = Workspace::open(original.path())?;
        let task = source.save_task(None, None, "Read the branch".into(), String::new(), false)?;
        source.link_session(task.id, task.version, task.links_version, 42, true)?;
        let at = 1_797_811_200;
        let schedule = source.save_job(
            None,
            None,
            Schedule {
                title: "Check branch".into(),
                instructions: "Read the fixture branch".into(),
                profile: "company-fixture".into(),
                folder: original.path().to_path_buf(),
                first_day: "2026-12-22".into(),
                time: "09:00".into(),
                timezone: "UTC".into(),
                repeat: Repeat::Weekdays,
                service: None,
                meeting: None,
            },
            at,
        )?;
        source
            .records
            .bindings
            .insert(schedule.id, "fixture-account-binding".into());
        assert!(schedule.enabled);
        let exported = source.export_copy(&copy)?;
        assert_eq!(
            (exported.tasks, exported.links, exported.schedules),
            (1, 1, 1)
        );
        assert!(source.export_copy(&copy).is_err());
        let destination = tempfile::tempdir()?;
        let target = Workspace::load(destination.path())?;
        assert_eq!(Workspace::preview_copy(&copy)?.schedules, 1);
        assert!(!destination.path().join("workspace.json").exists());
        target.restore_copy(&copy)?;
        let restored = Workspace::open(destination.path())?;
        let recovered_task = &restored.tasks()[0];
        assert_eq!(recovered_task.id, task.id);
        assert_eq!(recovered_task.sessions, [42]);
        let recovered_job = &restored.scheduled_jobs(at).jobs[0];
        assert_eq!(recovered_job.id, schedule.id);
        assert_eq!(recovered_job.schedule.profile, schedule.schedule.profile);
        assert_eq!(
            restored.records.bindings[&schedule.id],
            "fixture-account-binding"
        );
        assert!(!recovered_job.enabled);
        assert!(restored.restore_copy(&copy).is_err());
        Ok(())
    }

    #[test]
    fn copied_tasks_import_once_and_keep_their_original_references() -> Result<()> {
        let root = tempfile::tempdir()?;
        let copy = root.path().join("copied-tasks.md");
        let original = concat!(
            "# Team tasks\n",
            "- [ ] Read the report <!-- togle:task=codex-account2:thread --> ",
            "<!-- togle:id=0123456789abcdef0123456789abcdef -->\n",
            "- [x] Ship the draft\n",
        );
        fs::write(&copy, original)?;
        let mut workspace = Workspace::load(root.path())?;
        assert!(matches!(
            workspace.import_markdown_tasks(&copy, false)?,
            Reply::TaskImport {
                new: 2,
                existing: 0,
                applied: false
            }
        ));
        assert!(workspace.records.tasks.is_empty());
        assert!(matches!(
            workspace.import_markdown_tasks(&copy, true)?,
            Reply::TaskImport {
                new: 2,
                existing: 0,
                applied: true
            }
        ));
        let mut reopened = Workspace::load(root.path())?;
        assert_eq!(reopened.records.tasks[0].title, "Read the report");
        assert!(
            reopened.records.tasks[0]
                .notes
                .ends_with("codex-account2:thread")
        );
        assert!(!reopened.records.tasks[0].done);
        assert!(reopened.records.tasks[1].done);
        let source = ImportedConversation {
            provider: Provider::Codex,
            profile: "codex-account2".into(),
            thread: "thread".into(),
        };
        let personal = ImportedConversation {
            profile: "codex".into(),
            ..source.clone()
        };
        reopened.link_copied_chats([(41, &personal), (42, &source)])?;
        let task = reopened
            .tasks()
            .into_iter()
            .find(|task| task.title == "Read the report")
            .unwrap();
        assert_eq!(task.sessions, [42]);
        reopened.link_session(task.id, task.version, task.links_version, 42, false)?;
        reopened.link_copied_chats([(42, &source)])?;
        assert!(reopened.tasks().iter().all(|task| task.sessions.is_empty()));
        assert!(matches!(
            reopened.import_markdown_tasks(&copy, true)?,
            Reply::TaskImport {
                new: 0,
                existing: 2,
                applied: true
            }
        ));
        assert_eq!(fs::read_to_string(copy)?, original);
        Ok(())
    }
}
