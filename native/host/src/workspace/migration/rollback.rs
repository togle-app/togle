use super::{
    CHECKLIST_IDS, IMPORTED, Item, LIMIT, Workspace, imported_task_id, item, read_copy, suffix,
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Read, Write},
    path::Path,
};
use togle_session::Task;

#[derive(Serialize)]
pub struct TaskRollback {
    updated: usize,
    added: usize,
    removed: usize,
    schedule_data_changed: bool,
    meeting_data_changed: bool,
}

#[derive(Serialize)]
pub struct PreparedChecklist {
    assigned_ids: usize,
    existing_ids: usize,
}

impl Workspace {
    pub fn prepare_checklist_copy(source: &Path, output: &Path) -> Result<PreparedChecklist> {
        ensure!(
            output.is_absolute(),
            "Use an absolute path for the new checklist"
        );
        ensure!(!output.try_exists()?, "Choose a new checklist file");
        let original = read_checklist(source)?;
        let mut copy = String::with_capacity(original.len());
        let mut ids = BTreeSet::new();
        let mut assigned_ids = 0;
        for (index, line) in original.split_inclusive('\n').enumerate() {
            let text = line.trim_start_matches('\u{feff}');
            let Some(row) = item(text) else {
                copy.push_str(line);
                continue;
            };
            if let Some(id) = row.work {
                ensure!(
                    id.bytes().all(lower_hex),
                    "Invalid checklist ID on line {}",
                    index + 1
                );
                ensure!(
                    ids.insert(id.to_owned()),
                    "A checklist task ID is duplicated"
                );
                copy.push_str(line);
                continue;
            }
            ensure!(
                suffix(text.trim_end(), "togle:id=").1.is_none(),
                "Invalid checklist ID on line {}",
                index + 1
            );
            let id = new_checklist_id()?;
            ensure!(
                ids.insert(id.clone()),
                "Could not assign a unique recovery ID"
            );
            let body = line.trim_end();
            copy.push_str(body);
            copy.push_str(&format!(" <!-- togle:id={id} -->"));
            copy.push_str(&line[body.len()..]);
            assigned_ids += 1;
        }
        ensure!(
            copy.len() as u64 <= LIMIT,
            "The prepared checklist is too large"
        );
        let folder = output.parent().context("Choose a new checklist file")?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        file.write_all(copy.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist_noclobber(output)
            .context("Choose a new checklist file")?;
        Ok(PreparedChecklist {
            assigned_ids,
            existing_ids: ids.len() - assigned_ids,
        })
    }

    pub(in crate::workspace) fn checklist_ids(&self) -> Result<BTreeMap<u64, String>> {
        let path = self.path.with_file_name(CHECKLIST_IDS);
        let mut ids = self.records.checklist_ids.clone();
        let saved = match crate::save::waiting(&path) {
            Some(bytes) => Ok(bytes?),
            None => fs::read(path),
        };
        match saved {
            Ok(bytes) => {
                ensure!(
                    bytes.len() as u64 <= LIMIT,
                    "The task recovery IDs are too large"
                );
                let saved: BTreeMap<u64, String> = serde_json::from_slice(&bytes)
                    .context("Could not read the task recovery IDs")?;
                for (task, id) in saved {
                    ensure!(
                        ids.get(&task).is_none_or(|stored| *stored == id),
                        "The task recovery IDs disagree with the workspace copy"
                    );
                    ids.insert(task, id);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        validate_checklist_ids(&ids)?;
        Ok(ids)
    }

    pub(super) fn prepare_restored_checklist_ids(&self, ids: &BTreeMap<u64, String>) -> Result<()> {
        validate_checklist_ids(ids)?;
        let path = self.path.with_file_name(CHECKLIST_IDS);
        if path.try_exists()? {
            ensure!(
                self.checklist_ids()? == *ids,
                "The task recovery IDs in this workspace belong to a different copy"
            );
        } else if !ids.is_empty() {
            // If restore stops before publishing the workspace, only this same copy can retry.
            self.write_checklist_ids(ids, false)?;
        }
        Ok(())
    }

    pub(in crate::workspace) fn write_checklist_ids(
        &self,
        ids: &BTreeMap<u64, String>,
        replace: bool,
    ) -> Result<()> {
        let workspace = self
            .path
            .parent()
            .context("Missing Native Dev workspace directory")?;
        let path = workspace.join(CHECKLIST_IDS);
        if replace {
            return crate::save::bytes(&path, serde_json::to_vec(ids)?);
        }
        let mut keys = tempfile::NamedTempFile::new_in(workspace)?;
        keys.write_all(&serde_json::to_vec(ids)?)?;
        keys.as_file().sync_all()?;
        keys.persist_noclobber(path)?;
        #[cfg(unix)]
        File::open(workspace)?.sync_all()?;
        Ok(())
    }

    pub fn prepare_task_rollback(
        &self,
        base_workspace: &Path,
        base_checklist: &Path,
        current_checklist: &Path,
        output: &Path,
    ) -> Result<TaskRollback> {
        ensure!(
            output.is_absolute(),
            "Use an absolute path for the new checklist"
        );
        let previous = read_copy(base_workspace)?;
        let original = read_checklist(base_checklist)?;
        let current = read_checklist(current_checklist)?;
        let mut ids = self.checklist_ids()?;
        for (task, id) in &previous.checklist_ids {
            ensure!(
                ids.get(task) == Some(id),
                "The baseline belongs to a different task recovery history"
            );
        }
        let existing_ids = ids.len();
        let (candidate, updated, added, removed) = reconcile(
            &previous.tasks,
            &self.tasks(),
            &mut ids,
            &original,
            &current,
        )?;
        let schedule_data_changed = previous.next_job != self.records.next_job
            || previous.next_run != self.records.next_run
            || serde_json::to_value((&previous.jobs, &previous.reports, &previous.bindings))?
                != serde_json::to_value((
                    &self.records.jobs,
                    &self.records.reports,
                    &self.records.bindings,
                ))?;
        let meeting_data_changed = previous.next_meeting != self.records.next_meeting
            || previous.preparation_reviews != self.records.preparation_reviews
            || serde_json::to_value((&previous.meetings, &previous.meeting_evidence))?
                != serde_json::to_value((&self.records.meetings, &self.records.meeting_evidence))?;
        ensure!(
            candidate.len() as u64 <= LIMIT,
            "The recovered checklist is too large"
        );
        ensure!(!output.try_exists()?, "Choose a new checklist file");
        let folder = output.parent().context("Choose a new checklist file")?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        file.write_all(candidate.as_bytes())?;
        file.as_file().sync_all()?;
        if ids.len() > existing_ids {
            // Assign the IDs before publishing. A failed publication can retry with the same IDs.
            self.write_checklist_ids(&ids, true)?;
        }
        file.persist_noclobber(output)
            .context("Choose a new checklist file")?;
        Ok(TaskRollback {
            updated,
            added,
            removed,
            schedule_data_changed,
            meeting_data_changed,
        })
    }
}

fn read_checklist(path: &Path) -> Result<String> {
    ensure!(
        path.is_absolute(),
        "Use absolute paths for the copied checklists"
    );
    let file = File::open(path).context("Could not open the copied checklist")?;
    ensure!(file.metadata()?.is_file(), "Choose a copied checklist file");
    let mut text = String::new();
    file.take(LIMIT + 1).read_to_string(&mut text)?;
    ensure!(
        text.len() as u64 <= LIMIT,
        "The copied checklist is too large"
    );
    Ok(text)
}

fn tagged_rows(text: &str) -> Result<BTreeMap<u64, (usize, Item<'_>)>> {
    let mut rows = BTreeMap::new();
    for (index, line) in text.split_inclusive('\n').enumerate() {
        let Some(row) = item(line.trim_start_matches('\u{feff}')) else {
            continue;
        };
        let Some(work) = row
            .work
            .filter(|id| !id.bytes().any(|byte| byte.is_ascii_uppercase()))
        else {
            continue;
        };
        let id = imported_task_id(&format!("id:{work}"));
        ensure!(
            rows.insert(id, (index, row)).is_none(),
            "A checklist task ID is duplicated"
        );
    }
    Ok(rows)
}

fn reconcile(
    base: &[Task],
    updated: &[Task],
    ids: &mut BTreeMap<u64, String>,
    original: &str,
    current: &str,
) -> Result<(String, usize, usize, usize)> {
    let mut baseline = BTreeMap::new();
    for task in base {
        ensure!(
            baseline.insert(task.id, task).is_none(),
            "The workspace copy has a duplicate task ID"
        );
    }
    let original = tagged_rows(original)?;
    let current_rows = tagged_rows(current)?;
    let mut changes = BTreeMap::new();
    let mut additions = Vec::new();
    let mut seen = BTreeSet::new();
    for task in updated {
        ensure!(
            seen.insert(task.id),
            "The Native workspace has a duplicate task ID"
        );
        let Some(old) = baseline.remove(&task.id) else {
            ensure!(
                (1..IMPORTED).contains(&task.id),
                "A checklist task imported after the baseline needs manual recovery"
            );
            ensure!(
                task.notes.is_empty() && task.sessions.is_empty(),
                "New task {} has notes or linked sessions that need manual recovery",
                task.id
            );
            validate_title(task)?;
            let id = checklist_id(ids, task.id)?;
            let key = imported_task_id(&format!("id:{id}"));
            if let Some((_, row)) = current_rows.get(&key) {
                ensure!(
                    row.work == Some(&id)
                        && row.reference.is_none()
                        && row.title == task.title
                        && row.done == task.done,
                    "The checklist already changed recovered task {}",
                    task.id
                );
            } else {
                additions.push((task, id));
            }
            continue;
        };
        ensure!(
            old.notes == task.notes && old.sessions == task.sessions,
            "Task {} has notes or linked sessions that need manual recovery",
            task.id
        );
        if old.title == task.title && old.done == task.done {
            continue;
        }
        let key = checklist_task_key(ids, task.id);
        let (_, before) = original
            .get(&key)
            .context("A changed task has no original checklist ID")?;
        ensure!(
            before.title == old.title && before.done == old.done,
            "The original checklist and workspace copy disagree on task {}",
            task.id
        );
        let (line, row) = current_rows
            .get(&key)
            .context("A changed task was removed from the checklist")?;
        ensure!(
            row.work == before.work && row.reference == before.reference,
            "The checklist link changed for task {}",
            task.id
        );
        let title = merge(before.title, task.title.as_str(), row.title).with_context(|| {
            format!(
                "The checklist and Native Dev both changed the title of task {}",
                task.id
            )
        })?;
        // A checkbox has two values. If both copies changed it, they agree.
        let done = if task.done == before.done {
            row.done
        } else {
            task.done
        };
        if title != row.title || done != row.done {
            if title != row.title {
                validate_title(task)?;
            }
            changes.insert(*line, (row, title, done));
        }
    }
    let mut removals = BTreeSet::new();
    for (&id, old) in &baseline {
        let key = checklist_task_key(ids, id);
        let (_, before) = original
            .get(&key)
            .with_context(|| format!("Removed task {id} has no original checklist ID"))?;
        ensure!(
            before.title == old.title && before.done == old.done,
            "The original checklist and workspace copy disagree on removed task {id}"
        );
        if let Some((line, row)) = current_rows.get(&key) {
            ensure!(
                row.work == before.work
                    && row.reference == before.reference
                    && row.title == before.title
                    && row.done == before.done,
                "The copied checklist changed removed task {id}"
            );
            removals.insert(*line);
        }
    }
    // A later export can include a newly recovered task. Use a baseline containing
    // that task before attempting to remove its row from a subsequent copy.
    for (&id, work) in ids
        .iter()
        .filter(|(id, _)| !seen.contains(id) && !baseline.contains_key(id))
    {
        ensure!(
            !current_rows.contains_key(&imported_task_id(&format!("id:{work}"))),
            "Removed task {id} was missing from the baseline. Review its recovered checklist row"
        );
    }
    let mut result = String::new();
    for (line, text) in current.split_inclusive('\n').enumerate() {
        if removals.contains(&line) {
            if line == 0 && text.starts_with('\u{feff}') {
                result.push('\u{feff}');
            }
        } else if let Some((row, replacement, done)) = changes.get(&line) {
            let state = text
                .find('[')
                .context("Could not locate the checklist checkbox")?
                + 1;
            let tail = text[state + 2..].trim_start();
            let title = text.len() - tail.len();
            result.push_str(&text[..state]);
            result.push(if *done { 'x' } else { ' ' });
            result.push_str(&text[state + 1..title]);
            result.push_str(replacement);
            result.push_str(&text[title + row.title.len()..]);
        } else {
            result.push_str(text);
        }
    }
    let newline = if current
        .split_once('\n')
        .is_some_and(|(first, _)| first.ends_with('\r'))
    {
        "\r\n"
    } else {
        "\n"
    };
    let added = additions.len();
    if added > 0 && !result.is_empty() && !result.ends_with('\n') {
        result.push_str(newline);
    }
    for (task, id) in additions {
        let state = if task.done { 'x' } else { ' ' };
        result.push_str(&format!(
            "- [{state}] {} <!-- togle:id={id} -->{newline}",
            task.title
        ));
    }
    Ok((result, changes.len(), added, removals.len()))
}

fn checklist_task_key(ids: &BTreeMap<u64, String>, task: u64) -> u64 {
    ids.get(&task)
        .map(|work| imported_task_id(&format!("id:{work}")))
        .unwrap_or(task)
}

pub(in crate::workspace) fn lower_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
}

fn validate_checklist_ids(ids: &BTreeMap<u64, String>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for (&task, id) in ids {
        ensure!(
            (1..IMPORTED).contains(&task)
                && id.len() == 32
                && id.bytes().all(lower_hex)
                && seen.insert(id),
            "The workspace has invalid or duplicate task recovery IDs"
        );
    }
    Ok(())
}

pub(in crate::workspace) fn checklist_id(
    ids: &mut BTreeMap<u64, String>,
    task: u64,
) -> Result<String> {
    if let Some(id) = ids.get(&task) {
        return Ok(id.clone());
    }
    let id = new_checklist_id()?;
    ensure!(
        !ids.values().any(|existing| *existing == id),
        "Could not assign a unique recovery ID"
    );
    ids.insert(task, id.clone());
    Ok(id)
}

pub(in crate::workspace) fn new_checklist_id() -> Result<String> {
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|error| {
        anyhow::anyhow!("Could not assign an ID to the recovered task: {error}")
    })?;
    Ok(format!("{:032x}", u128::from_be_bytes(random)))
}

fn validate_title(task: &Task) -> Result<()> {
    ensure!(
        task.title == task.title.trim()
            && !task.title.is_empty()
            && task.title.encode_utf16().count() <= 500
            && !task.title.contains("<!--")
            && !task.title.contains("-->")
            && !task.title.chars().any(char::is_control),
        "Task {} has a title that needs manual recovery",
        task.id
    );
    Ok(())
}

fn merge<'a>(baseline: &str, native: &'a str, legacy: &'a str) -> Option<&'a str> {
    if native == baseline {
        Some(legacy)
    } else if legacy == baseline || legacy == native {
        Some(native)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_prepared_legacy_checklist_can_roll_back_renamed_tasks() -> Result<()> {
        let root = tempfile::tempdir()?;
        let original = root.path().join("legacy.md");
        let prepared = root.path().join("prepared.md");
        let baseline = root.path().join("baseline.json");
        let candidate = root.path().join("candidate.md");
        let existing = "- [ ] Existing task <!-- togle:id=0123456789abcdef0123456789abcdef -->";
        let original_text = format!(
            "\u{feff}# Tasks\r\n- [ ] Review notes <!-- togle:task=codex-personal:thread -->  \r\n- [x] Review notes\r\n{existing}\r\nKeep this note."
        );
        fs::write(&original, &original_text)?;
        let summary = Workspace::prepare_checklist_copy(&original, &prepared)?;
        assert_eq!(summary.assigned_ids, 2);
        assert_eq!(summary.existing_ids, 1);
        let prepared_text = fs::read_to_string(&prepared)?;
        assert_eq!(fs::read_to_string(&original)?, original_text);
        assert!(prepared_text.starts_with("\u{feff}# Tasks\r\n"));
        assert!(prepared_text.contains(" -->  \r\n"));
        assert!(prepared_text.ends_with(&format!("{existing}\r\nKeep this note.")));
        let rows = tagged_rows(&prepared_text)?;
        assert_eq!(rows.len(), 3);
        assert!(
            rows.values()
                .any(|(_, row)| row.reference == Some("codex-personal:thread"))
        );
        assert!(Workspace::prepare_checklist_copy(&original, &prepared).is_err());

        let mut workspace = Workspace::load(root.path())?;
        workspace.import_markdown_tasks(&prepared, true)?;
        workspace.export_copy(&baseline)?;
        let target = workspace
            .tasks()
            .into_iter()
            .find(|task| task.title == "Review notes" && !task.done)
            .context("Missing unchecked task")?;
        workspace.save_task(
            Some(target.id),
            Some(target.version),
            "Review finished".into(),
            target.notes,
            true,
        )?;
        let report =
            workspace.prepare_task_rollback(&baseline, &prepared, &prepared, &candidate)?;
        assert_eq!(report.updated, 1);
        let rolled_back = fs::read_to_string(&candidate)?;
        assert_eq!(
            rolled_back,
            prepared_text.replacen("[ ] Review notes", "[x] Review finished", 1)
        );
        assert!(matches!(
            workspace.import_markdown_tasks(&candidate, true)?,
            togle_session::Reply::TaskImport {
                new: 0,
                existing: 3,
                ..
            }
        ));
        Ok(())
    }

    #[test]
    fn rollback_writes_only_a_new_checklist_and_preserves_moved_rows_and_links() -> Result<()> {
        let root = tempfile::tempdir()?;
        let workspace_copy = root.path().join("workspace-backup.json");
        let base = root.path().join("original.md");
        let legacy = root.path().join("current.md");
        let output = root.path().join("candidate.md");
        let tag = " <!-- togle:task=codex-company:thread --> <!-- togle:id=0123456789abcdef0123456789abcdef -->";
        let old_line = format!("- [ ] Prepare review{tag}\r\n");
        let original = format!("# Tasks\r\n{old_line}");
        let current =
            format!("\u{feff}# Tasks\r\n- [ ] Added while away\r\n\t{old_line}Keep this note.");
        fs::write(&base, &original)?;
        fs::write(&legacy, &current)?;

        let mut workspace = Workspace::load(root.path())?;
        workspace.import_markdown_tasks(&base, true)?;
        workspace.export_copy(&workspace_copy)?;
        let task = workspace.tasks().remove(0);
        workspace.save_task(
            Some(task.id),
            Some(task.version),
            "Review complete".into(),
            task.notes,
            true,
        )?;
        let report = workspace.prepare_task_rollback(&workspace_copy, &base, &legacy, &output)?;
        assert_eq!(report.updated, 1);
        let expected = current.replace("[ ] Prepare review", "[x] Review complete");
        assert_eq!(fs::read_to_string(&output)?, expected);
        assert_eq!(fs::read_to_string(&base)?, original);
        assert_eq!(fs::read_to_string(&legacy)?, current);
        assert!(
            workspace
                .prepare_task_rollback(&workspace_copy, &base, &legacy, &output)
                .is_err()
        );

        let retry = root.path().join("retry.md");
        let report = workspace.prepare_task_rollback(&workspace_copy, &base, &output, &retry)?;
        assert_eq!(report.updated, 0);
        assert_eq!(fs::read_to_string(&retry)?, expected);

        let conflict = current.replace("Prepare review", "Already changed here");
        fs::write(&legacy, &conflict)?;
        let untouched = root.path().join("conflicted.md");
        assert!(
            workspace
                .prepare_task_rollback(&workspace_copy, &base, &legacy, &untouched)
                .is_err()
        );
        assert!(!untouched.exists());
        assert_eq!(fs::read_to_string(&legacy)?, conflict);
        Ok(())
    }

    #[test]
    fn rollback_removes_only_unchanged_rows_and_can_retry() -> Result<()> {
        let root = tempfile::tempdir()?;
        let baseline = root.path().join("baseline.json");
        let original = root.path().join("original.md");
        let current = root.path().join("current.md");
        let output = root.path().join("candidate.md");
        let row = "- [ ] Recheck the deployment <!-- togle:task=codex-personal:thread --> \
                   <!-- togle:id=0123456789abcdef0123456789abcdef -->";
        fs::write(&original, format!("# Tasks\r\n{row}\r\n"))?;
        let copied = format!("\u{feff}{row}\r\n# Tasks\r\n- [ ] Unrelated edit\r\nKeep the note.");
        fs::write(&current, &copied)?;

        let mut workspace = Workspace::load(root.path())?;
        workspace.import_markdown_tasks(&original, true)?;
        let task = workspace.tasks().remove(0);
        let linked = workspace.link_session(task.id, task.version, None, 47, true)?;
        workspace.export_copy(&baseline)?;
        assert!(
            workspace
                .remove_task(task.id, task.version, task.links_version)
                .is_err()
        );
        let original_links = fs::read(root.path().join("task-links.json"))?;
        workspace.remove_task(linked.id, linked.version, linked.links_version)?;
        assert!(workspace.tasks().is_empty());
        // Reproduce interruption between the task commit and its link cleanup.
        fs::write(root.path().join("task-links.json"), original_links)?;
        let workspace = Workspace::open(root.path())?;
        assert!(workspace.links.is_empty());
        assert_eq!(
            fs::read_to_string(root.path().join("task-links.json"))?,
            "{}"
        );

        for edited in [
            copied.replace("Recheck the deployment", "New instructions"),
            copied.replace("<!-- togle:task=codex-personal:thread -->", ""),
            copied.replacen("[ ]", "[x]", 1),
        ] {
            fs::write(&current, &edited)?;
            assert!(
                workspace
                    .prepare_task_rollback(&baseline, &original, &current, &output)
                    .is_err()
            );
            assert!(!output.exists());
        }
        fs::write(&current, &copied)?;
        let report = workspace.prepare_task_rollback(&baseline, &original, &current, &output)?;
        assert_eq!((report.updated, report.added, report.removed), (0, 0, 1));
        let expected = "\u{feff}# Tasks\r\n- [ ] Unrelated edit\r\nKeep the note.";
        assert_eq!(fs::read_to_string(&output)?, expected);
        assert_eq!(fs::read_to_string(&current)?, copied);
        let retry = root.path().join("retry.md");
        let report = workspace.prepare_task_rollback(&baseline, &original, &output, &retry)?;
        assert_eq!(report.removed, 0);
        assert_eq!(fs::read_to_string(retry)?, expected);
        Ok(())
    }

    #[test]
    fn rollback_merges_independent_edits_and_gives_new_tasks_portable_ids() -> Result<()> {
        use togle_session::{Repeat, Schedule};

        let root = tempfile::tempdir()?;
        let baseline = root.path().join("baseline.json");
        let original = root.path().join("original.md");
        let current = root.path().join("current.md");
        let output = root.path().join("candidate.md");
        let tag = "<!-- togle:id=0123456789abcdef0123456789abcdef -->";
        fs::write(&original, format!("# Tasks\r\n- [ ] Review logs {tag}\r\n"))?;
        fs::write(
            &current,
            format!("# Tasks\r\n- [x] Review logs {tag}\r\nLegacy notes"),
        )?;
        let mut workspace = Workspace::load(root.path())?;
        workspace.import_markdown_tasks(&original, true)?;
        let at = 1_797_811_200;
        let mut schedule = Schedule {
            title: "Check deployment".into(),
            instructions: "Review the previous deployment".into(),
            profile: "review-profile".into(),
            folder: root.path().to_path_buf(),
            first_day: "2026-12-22".into(),
            time: "09:00".into(),
            timezone: "UTC".into(),
            repeat: Repeat::Weekdays,
            service: None,
            meeting: None,
        };
        let job = workspace.save_job(None, None, schedule.clone(), at)?;
        let meeting = workspace.save_meeting(None, None, "Deployment review".into(), None, None)?;
        workspace.export_copy(&baseline)?;

        let task = workspace.tasks().remove(0);
        workspace.save_task(
            Some(task.id),
            Some(task.version),
            "Review service logs".into(),
            task.notes,
            false,
        )?;
        let native =
            workspace.save_task(None, None, "Prepare deployment".into(), String::new(), true)?;
        schedule.instructions = "Review both environments".into();
        workspace.save_job(Some(job.id), Some(job.version), schedule, at)?;
        workspace.save_meeting(
            Some(meeting.id),
            Some(meeting.version),
            "Deployment and incident review".into(),
            None,
            None,
        )?;
        let report = workspace.prepare_task_rollback(&baseline, &original, &current, &output)?;
        assert_eq!((report.updated, report.added), (1, 1));
        assert!(report.schedule_data_changed && report.meeting_data_changed);
        let id = workspace
            .checklist_ids()?
            .remove(&native.id)
            .context("Recovered task has no ID")?;
        let expected = format!(
            "# Tasks\r\n- [x] Review service logs {tag}\r\nLegacy notes\r\n- [x] Prepare deployment <!-- togle:id={id} -->\r\n"
        );
        assert_eq!(fs::read_to_string(&output)?, expected);
        assert!(fs::read_to_string(&current)?.ends_with("Legacy notes"));

        let reopened = Workspace::load(root.path())?;
        let retry = root.path().join("retry.md");
        let report = reopened.prepare_task_rollback(&baseline, &original, &output, &retry)?;
        assert_eq!((report.updated, report.added), (0, 0));
        assert_eq!(fs::read_to_string(&retry)?, expected);
        let archive = root.path().join("recovered-workspace.json");
        reopened.export_copy(&archive)?;
        let destination = tempfile::tempdir()?;
        Workspace::load(destination.path())?.restore_copy(&archive)?;
        let records = destination.path().join("workspace.json");
        let mut older_workspace: serde_json::Value = serde_json::from_slice(&fs::read(&records)?)?;
        older_workspace
            .as_object_mut()
            .unwrap()
            .remove("checklist_ids");
        fs::write(&records, serde_json::to_vec(&older_workspace)?)?;
        let mut restored = Workspace::load(destination.path())?;
        assert_eq!(restored.checklist_ids()?.get(&native.id), Some(&id));
        assert!(matches!(
            restored.import_markdown_tasks(&output, true)?,
            togle_session::Reply::TaskImport {
                new: 0,
                existing: 2,
                ..
            }
        ));
        assert_eq!(restored.tasks().len(), 2);

        let interrupted = tempfile::tempdir()?;
        let keys = interrupted.path().join(CHECKLIST_IDS);
        let different = if id.starts_with('0') { '1' } else { '0' };
        fs::write(
            &keys,
            format!("{{\"{}\":\"{different}{}\"}}", native.id, &id[1..]),
        )?;
        assert!(
            Workspace::load(interrupted.path())?
                .restore_copy(&archive)
                .is_err()
        );
        assert!(!interrupted.path().join("workspace.json").exists());
        fs::copy(destination.path().join(CHECKLIST_IDS), keys)?;
        Workspace::load(interrupted.path())?.restore_copy(&archive)?;
        assert_eq!(
            Workspace::load(interrupted.path())?
                .checklist_ids()?
                .get(&native.id),
            Some(&id)
        );

        let conflict = root.path().join("conflict.md");
        fs::write(
            &conflict,
            expected.replace("Prepare deployment", "Edited elsewhere"),
        )?;
        let blocked = root.path().join("blocked.md");
        assert!(
            reopened
                .prepare_task_rollback(&baseline, &original, &conflict, &blocked)
                .is_err()
        );
        assert!(!blocked.exists());
        Ok(())
    }
}
