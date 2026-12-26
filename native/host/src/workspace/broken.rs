//! Tasks, schedules and meetings after a file of them was damaged. The host
//! goes on with what is left, and the damaged file stays under another name.
use super::{TaskLinks, Workspace, checklist, migration, now, store};
use crate::{damaged::whole, save};
use anyhow::{Context, Result};
use std::{collections::BTreeMap, fs, io::ErrorKind, path::Path};
use togle_session::DamagedFile;

pub(super) const LINKS: &str = "task-links.json";
const RECORDS: &str = "Tasks, schedules and meetings";
const NEWEST: &str = "Latest changes to tasks, schedules and meetings";
const LINKED: &str = "Links between tasks and sessions";

/// What is damaged beside the records that the host goes on with.
#[derive(Default)]
pub(super) struct Broken {
    /// Files that stay in their place until new ones take it, and what was in
    /// them.
    pub files: Vec<(&'static str, &'static str)>,
    /// All tasks, schedules and meetings are gone.
    lost: bool,
    /// The new files are not written yet.
    unsaved: bool,
    /// What the person has to hear about.
    kept: Vec<DamagedFile>,
}

impl Broken {
    /// `empty` says that there are no records.
    pub fn new(file: Option<&'static str>, empty: bool) -> Self {
        let what = if empty { RECORDS } else { NEWEST };
        Self {
            files: file.map(|file| (file, what)).into_iter().collect(),
            lost: empty && file.is_some(),
            ..Self::default()
        }
    }

    /// Where the numbers of new records start. Sessions, goals and earlier
    /// runs still name the lost ones, so no number of those comes back.
    pub fn first_number(&self) -> u64 {
        if self.lost {
            u64::try_from(now()).unwrap_or_default()
        } else {
            0
        }
    }

    /// The saved links. Nothing when there are none or when they belong to
    /// tasks that are gone.
    pub fn links(&mut self, root: &Path) -> Result<Option<BTreeMap<u64, TaskLinks>>> {
        const UNREADABLE: &str = "Could not read task links";
        if self.lost {
            return Ok(None);
        }
        let text = match fs::read(root.join(LINKS)) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error).context(UNREADABLE),
        };
        match serde_json::from_slice(&text) {
            Ok(links) => Ok(Some(links)),
            Err(_) if !whole(&text) => {
                self.files.push((LINKS, LINKED));
                Ok(None)
            }
            Err(error) => Err(error).context(UNREADABLE),
        }
    }
}

impl Workspace {
    /// Keeps the damaged files under another name and writes new ones. A
    /// damaged file stays until the new one is there. When the power goes
    /// before that, the next start finds the damage again.
    pub(super) fn leave_damage(&mut self) -> Result<()> {
        if self.broken.lost {
            // These belong to the lost tasks. Without them the open items in
            // `to-do.md` become tasks again.
            for name in [
                store::CHANGES,
                LINKS,
                migration::CHECKLIST_IDS,
                checklist::ROWS,
            ] {
                let file = self.path.with_file_name(name);
                if file.try_exists()? {
                    save::set_aside(&file)?;
                }
            }
            self.broken.lost = false;
            self.broken.unsaved = true;
        }
        while let Some((name, what)) = self.broken.files.last().copied() {
            let kept = save::keep_damaged(&self.path.with_file_name(name))?;
            let what = what.to_owned();
            let kept = kept.map(|kept| DamagedFile { what, kept });
            self.broken.kept.extend(kept);
            self.broken.files.pop();
            self.broken.unsaved = true;
        }
        if self.broken.unsaved {
            self.links_need_save = true;
            self.persist_pending_links()?;
            self.commit(self.records.clone())?;
            self.broken.unsaved = false;
        }
        Ok(())
    }

    /// The damaged files that `recover` gave another name.
    pub fn take_damaged(&mut self) -> Vec<DamagedFile> {
        std::mem::take(&mut self.broken.kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{Checklist, Records, large};
    use togle_session::Task;

    fn save_task(workspace: &mut Workspace, title: &str) -> Result<Task> {
        workspace.save_task(None, None, title.into(), String::new(), false)
    }

    fn sync(root: &Path, workspace: &mut Workspace) -> Result<()> {
        let mut list = Checklist::open(root);
        // The first look waits for an editor that may still be writing.
        for _ in 0..3 {
            list.sync(workspace)?;
        }
        Ok(())
    }

    fn titles(workspace: &Workspace) -> Vec<String> {
        let mut titles: Vec<_> = workspace.tasks().into_iter().map(|t| t.title).collect();
        titles.sort();
        titles
    }

    #[test]
    fn a_damaged_workspace_gives_way_and_the_checklist_brings_the_tasks_back() -> Result<()> {
        let half = br#"{"format":1,"next_task":2,"tasks":[{"id"#;
        let damages: [&[u8]; 3] = [b"", &[0; 200], half];
        for damage in damages {
            let root = tempfile::tempdir()?;
            let file = root.path().join(store::FILE);
            let mut workspace = Workspace::open(root.path())?;
            save_task(&mut workspace, "Call the printer")?;
            let last = save_task(&mut workspace, "Check the export")?;
            workspace.link_session(last.id, last.version, last.links_version, 41, true)?;
            sync(root.path(), &mut workspace)?;
            drop(workspace);
            fs::write(&file, damage)?;

            // A tool that copies the workspace stops, and no file changes.
            assert!(Workspace::load(root.path()).is_err());
            let mut workspace = Workspace::start(root.path())?;
            assert_eq!(fs::read(&file)?, damage);
            workspace.recover()?;
            let kept = workspace.take_damaged();
            assert_eq!(kept.len(), 1);
            assert_eq!(kept[0].what, RECORDS);
            assert_eq!(fs::read(&kept[0].kept)?, damage);
            assert!(root.path().join("task-links.json.damaged").exists());

            // The new tasks take no number and no session of a lost one.
            sync(root.path(), &mut workspace)?;
            assert_eq!(titles(&workspace), ["Call the printer", "Check the export"]);
            let tasks = workspace.tasks();
            assert!(
                tasks
                    .iter()
                    .all(|task| task.id > last.id && task.sessions.is_empty())
            );
            let mut again = Workspace::open(root.path())?;
            assert_eq!(titles(&again), titles(&workspace));
            assert!(again.take_damaged().is_empty());
        }
        Ok(())
    }

    #[test]
    fn damaged_links_leave_the_tasks_as_they_are() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        let task = save_task(&mut workspace, "Call the printer")?;
        workspace.link_session(task.id, task.version, task.links_version, 41, true)?;
        drop(workspace);
        fs::write(root.path().join(LINKS), [0; 30])?;
        let mut workspace = Workspace::start(root.path())?;
        workspace.recover()?;
        assert_eq!(workspace.tasks()[0].id, task.id);
        assert_eq!(workspace.take_damaged()[0].what, LINKED);
        let again = Workspace::open(root.path())?;
        assert!(again.tasks()[0].sessions.is_empty());
        Ok(())
    }

    #[test]
    fn damaged_changes_keep_everything_before_the_damage() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        // Changes go beside a large file.
        workspace.replace(large::records(&workspace, root.path(), 3_000, 1, 0))?;
        let size = fs::metadata(root.path().join(store::FILE))?.len();
        assert!(size > store::SMALL as u64, "{size}");
        for title in ["First", "Second", "Third"] {
            save_task(&mut workspace, title)?;
        }
        drop(workspace);
        let changes = root.path().join(store::CHANGES);
        let mut lines: Vec<_> = fs::read(&changes)?
            .split(|byte| *byte == b'\n')
            .map(<[u8]>::to_vec)
            .collect();
        assert_eq!(lines.len(), 5, "a head, three changes and the end");
        let length = lines[2].len();
        lines[2] = vec![0; length];
        let damage = lines.join(&b'\n');
        fs::write(&changes, &damage)?;

        let mut workspace = Workspace::start(root.path())?;
        workspace.recover()?;
        let kept = workspace.take_damaged();
        assert_eq!(fs::read(&kept[0].kept)?, damage);
        let known = titles(&workspace);
        assert!(known.contains(&"First".into()) && !known.contains(&"Third".into()));
        assert!(!changes.exists());
        assert_eq!(titles(&Workspace::open(root.path())?), known);
        Ok(())
    }

    #[test]
    fn a_workspace_of_a_later_version_still_asks_for_an_update() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut later = serde_json::to_value(Records::begin(0))?;
        later["format"] = 2.into();
        let later = serde_json::to_vec(&later)?;
        fs::write(root.path().join(store::FILE), &later)?;
        let error = Workspace::start(root.path()).err().context("It started")?;
        assert_eq!(
            error.to_string(),
            "Update Native Dev to open this workspace"
        );
        assert_eq!(fs::read(root.path().join(store::FILE))?, later);
        Ok(())
    }
}
