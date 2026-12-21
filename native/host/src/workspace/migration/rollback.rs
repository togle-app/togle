use super::{Item, LIMIT, Workspace, imported_task_id, item, read_copy};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Write},
    path::Path,
};
use togle_session::Task;

#[derive(Serialize)]
pub struct TaskRollback {
    updated: usize,
}

impl Workspace {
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
        let (candidate, updated) = reconcile(&previous.tasks, &self.tasks(), &original, &current)?;
        ensure!(
            candidate.len() as u64 <= LIMIT,
            "The recovered checklist is too large"
        );
        let folder = output.parent().context("Choose a new checklist file")?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        file.write_all(candidate.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist_noclobber(output)
            .context("Choose a new checklist file")?;
        Ok(TaskRollback { updated })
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
    original: &str,
    current: &str,
) -> Result<(String, usize)> {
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
    for task in updated {
        let old = baseline
            .remove(&task.id)
            .context("A task added in Native Dev needs manual recovery")?;
        ensure!(
            old.notes == task.notes && old.sessions == task.sessions,
            "Task {} has notes or linked sessions that need manual recovery",
            task.id
        );
        if old.title == task.title && old.done == task.done {
            continue;
        }
        let (_, before) = original
            .get(&task.id)
            .context("A changed task has no original checklist ID")?;
        ensure!(
            before.title == old.title && before.done == old.done,
            "The original checklist and workspace copy disagree on task {}",
            task.id
        );
        let (line, row) = current_rows
            .get(&task.id)
            .context("A changed task was removed from the checklist")?;
        ensure!(
            row.work == before.work && row.reference == before.reference,
            "The checklist link changed for task {}",
            task.id
        );
        if row.title == task.title && row.done == task.done {
            continue;
        }
        ensure!(
            row.title == before.title && row.done == before.done,
            "The checklist and Native Dev both changed task {}",
            task.id
        );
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
        changes.insert(*line, (row, task));
    }
    ensure!(
        baseline.is_empty(),
        "Tasks removed from Native Dev need manual recovery"
    );
    let mut result = String::new();
    for (line, text) in current.split_inclusive('\n').enumerate() {
        if let Some((row, task)) = changes.get(&line) {
            let state = text
                .find('[')
                .context("Could not locate the checklist checkbox")?
                + 1;
            let tail = text[state + 2..].trim_start();
            let title = text.len() - tail.len();
            result.push_str(&text[..state]);
            result.push(if task.done { 'x' } else { ' ' });
            result.push_str(&text[state + 1..title]);
            result.push_str(&task.title);
            result.push_str(&text[title + row.title.len()..]);
        } else {
            result.push_str(text);
        }
    }
    Ok((result, changes.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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
}
