//! `to-do.md` beside the workspace: the same tasks as a Markdown checklist
//! that a person can read and change in any editor. A comment at the end of a
//! line names its task. Every other line stays as it is.
//!
//! The rows of the last look tell who changed what. A change in the editor
//! goes into Tasks, and a change in Tasks goes into the file.
use super::{
    Records, Workspace,
    migration::{
        IMPORTED, Item, LIMIT, checklist_id, imported_task_id, item, lower_hex, new_checklist_id,
    },
    now,
};
use crate::save;
use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::{self, File},
    io::{BufReader, ErrorKind, Read},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
    time::SystemTime,
};
use togle_session::Task;

pub(crate) const FILE: &str = "to-do.md";
pub(super) const ROWS: &str = "to-do-rows.json";
const TITLE: &str = "# To do";

type Stamp = (SystemTime, u64);

/// One item as it was in the file and in Tasks when both agreed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Row {
    /// The ID in the comment of its line.
    id: String,
    title: String,
    done: bool,
    /// The agent session that has the task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<String>,
}

type Rows = BTreeMap<u64, Row>;

pub(crate) struct Checklist {
    file: PathBuf,
    rows: Rows,
    /// The file as it was when it was last read or written here.
    seen: Option<Stamp>,
    /// The version of the tasks that agreed with the file.
    agreed: Option<u64>,
    /// A change that an editor may still be writing.
    changing: Option<Stamp>,
    /// A file that this host cannot read. It waits for the next change.
    unread: Option<Stamp>,
    /// The saved rows lack some that are known here, because a save failed.
    behind: bool,
    writing: Option<Writing>,
}

/// The words of a task as one line of the file. Comment marks would break
/// the comment of the line.
fn line_title(title: &str) -> String {
    let title = title.replace("<!--", "").replace("-->", "");
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn row(id: &str, task: &Task) -> Row {
    Row {
        id: id.to_owned(),
        title: line_title(&task.title),
        done: task.done,
        agent: task.sessions.first().map(u64::to_string),
    }
}

fn stamp(file: &Path) -> Option<Stamp> {
    let data = fs::metadata(file).ok()?;
    Some((data.modified().ok()?, data.len()))
}

fn read(file: &Path) -> Result<Option<String>> {
    let open = match File::open(file) {
        Ok(open) => open,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut text = String::new();
    open.take(LIMIT + 1).read_to_string(&mut text)?;
    ensure!(text.len() as u64 <= LIMIT, "{FILE} is too large");
    Ok(Some(text))
}

/// What another thread writes now. The host goes on meanwhile.
struct Writing {
    done: Receiver<Result<Option<Stamp>>>,
    rows: Rows,
    /// The tasks that came from new lines of the file.
    added: Vec<u64>,
    /// The version of the tasks that it has.
    version: u64,
}

/// The file first. A row that is newer than its line would look like a change
/// that a person made.
fn write(
    file: &Path,
    read: Option<Stamp>,
    text: Option<String>,
    rows: Option<Vec<u8>>,
) -> Result<Option<Stamp>> {
    if let Some(text) = text {
        save::put(file, text.as_bytes(), || {
            // Someone saved it in an editor since it was read.
            ensure!(stamp(file) == read, "{FILE} changed");
            Ok(())
        })?;
    }
    let seen = stamp(file);
    if let Some(rows) = rows {
        save::put(&file.with_file_name(ROWS), &rows, || Ok(()))?;
    }
    Ok(seen)
}

impl Checklist {
    pub fn open(root: &Path) -> Self {
        let rows = File::open(root.join(ROWS)).ok();
        let rows = rows.map(|file| BufReader::new(file.take(LIMIT)));
        let rows = rows.and_then(|file| serde_json::from_reader(file).ok());
        Self {
            file: root.join(FILE),
            rows: rows.unwrap_or_default(),
            seen: None,
            agreed: None,
            changing: None,
            unread: None,
            behind: false,
            writing: None,
        }
    }

    /// Takes over what was written. Returns false while that still runs.
    fn written(&mut self) -> Result<bool> {
        let Some(writing) = &self.writing else {
            return Ok(true);
        };
        let done = match writing.done.try_recv() {
            Err(TryRecvError::Empty) => return Ok(false),
            Err(TryRecvError::Disconnected) => Err(anyhow!("{FILE} was not written")),
            Ok(done) => done,
        };
        let Some(writing) = self.writing.take() else {
            return Ok(true);
        };
        match done {
            Ok(seen) => {
                self.seen = seen;
                self.rows = writing.rows;
                self.behind = false;
                self.agreed = Some(writing.version);
                Ok(true)
            }
            Err(error) => {
                // The next look finds the new lines again. They have a task.
                let mut rows = writing.rows;
                self.behind |= !writing.added.is_empty();
                let added = writing.added.into_iter();
                self.rows
                    .extend(added.filter_map(|id| Some((id, rows.remove(&id)?))));
                Err(error)
            }
        }
    }

    /// Brings Tasks and the file together. The host calls it once a second,
    /// and most of the time there is nothing to do.
    pub fn sync(&mut self, workspace: &mut Workspace) -> Result<()> {
        if !self.written()? {
            return Ok(());
        }
        let stamp = stamp(&self.file);
        let version = workspace.task_version();
        if stamp.is_some() && stamp == self.seen && self.agreed == Some(version) {
            return Ok(());
        }
        let tasks = workspace.tasks();
        let agreed = tasks.len() == self.rows.len()
            && tasks.iter().all(|task| {
                let known = self.rows.get(&task.id);
                known.is_some_and(|known| row(&known.id, task) == *known)
            });
        let unread = stamp.is_some() && stamp == self.unread;
        // The first task makes the file.
        let nothing = stamp.is_none() && agreed && tasks.is_empty();
        let same = agreed && stamp == self.seen && !self.behind;
        if same && stamp.is_some() || unread || nothing {
            self.agreed = agreed.then_some(version);
            return Ok(());
        }
        if stamp != self.seen && stamp.is_some() && stamp != self.changing {
            // An editor can still be writing. Look again in a second.
            self.changing = stamp;
            return Ok(());
        }
        self.changing = None;
        let text = read(&self.file).inspect_err(|_| self.unread = stamp)?;
        let mut merge = Merge::new(workspace, &self.rows)?;
        let next = merge.file(text.as_deref())?;
        let added = std::mem::take(&mut merge.added);
        let rows = merge.finish(workspace)?;
        let next = (text.as_deref() != Some(&next)).then_some(next);
        let list = (rows != self.rows || self.behind)
            .then(|| serde_json::to_vec(&rows))
            .transpose()?;
        let version = workspace.task_version();
        if next.is_none() && list.is_none() {
            self.seen = self::stamp(&self.file);
            self.agreed = Some(version);
            return Ok(());
        }
        let (tell, done) = sync_channel(1);
        let file = self.file.clone();
        // A row says that its task was saved. After a power loss, a row
        // without a task would take the line of the person away.
        let tasks = save::so_far(&workspace.path);
        save::beside(move || {
            let written = tasks.wait().and_then(|()| write(&file, stamp, next, list));
            let _ = tell.send(written);
        });
        self.writing = Some(Writing {
            done,
            rows,
            added,
            version,
        });
        self.written().map(|_| ())
    }
}

/// One look at both sides. Nothing is saved before all of it is known.
struct Merge<'a> {
    before: &'a Rows,
    records: Records,
    /// Where each task stands in the records.
    places: HashMap<u64, usize>,
    changed: bool,
    added: Vec<u64>,
    removed: Vec<u64>,
    sessions: BTreeMap<u64, Vec<u64>>,
    ids: BTreeMap<u64, String>,
    names: HashSet<String>,
    known_ids: usize,
    after: Rows,
}

/// A line of the file, and the task it stands for.
struct Line<'a> {
    text: &'a str,
    item: Option<(Item<'a>, Option<u64>)>,
}

impl<'a> Merge<'a> {
    fn new(workspace: &Workspace, before: &'a Rows) -> Result<Self> {
        let ids = workspace.checklist_ids()?;
        let sessions = workspace.tasks().into_iter();
        Ok(Self {
            before,
            places: places(&workspace.records.tasks),
            records: workspace.records.clone(),
            changed: false,
            added: Vec::new(),
            removed: Vec::new(),
            sessions: sessions.map(|task| (task.id, task.sessions)).collect(),
            known_ids: ids.len(),
            names: ids.values().cloned().collect(),
            ids,
            after: Rows::new(),
        })
    }

    /// Reads the file and returns it with everything that Tasks knows. A
    /// missing file starts over with all tasks.
    fn file(&mut self, file: Option<&str>) -> Result<String> {
        let text = file.unwrap_or_default();
        let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let (mark, body) = match text.strip_prefix('\u{feff}') {
            Some(body) => ("\u{feff}", body),
            None => ("", text),
        };
        let mut lines: Vec<_> = body
            .lines()
            .map(|text| Line {
                text,
                item: item(text).map(|item| (item, None)),
            })
            .collect();
        self.recognize(&mut lines);
        if file.is_some() {
            self.removed_lines(&lines);
        }
        let mut output = Vec::new();
        for line in &lines {
            let next = match &line.item {
                None => Some(line.text.to_owned()),
                Some((item, task)) => self.line(line.text, item, *task)?,
            };
            output.extend(next);
        }
        let new: Vec<_> = self.records.tasks.iter().map(|task| task.id).collect();
        for id in new {
            if !self.after.contains_key(&id) {
                if output.is_empty() {
                    output.extend([TITLE.to_owned(), String::new()]);
                }
                let row = self.agree(id)?;
                output.push(row.line("- "));
            }
        }
        if output.is_empty() {
            return Ok(text.to_owned());
        }
        let whole = text.is_empty() || text.ends_with('\n') || output.len() != lines.len();
        let last = if whole { end } else { "" };
        Ok(format!("{mark}{}{last}", output.join(end)))
    }

    /// Finds the task of each line: by its comment, or by its words when an
    /// editor dropped the comment.
    fn recognize(&self, lines: &mut [Line<'_>]) {
        let mut names: BTreeMap<&str, u64> = BTreeMap::new();
        names.extend(self.ids.iter().map(|(task, id)| (id.as_str(), *task)));
        names.extend(
            self.before
                .iter()
                .map(|(task, row)| (row.id.as_str(), *task)),
        );
        let mut taken = BTreeSet::new();
        for (item, task) in lines.iter_mut().filter_map(|line| line.item.as_mut()) {
            let Some(id) = item.work else { continue };
            let imported = imported_task_id(&format!("id:{id}"));
            let known = names.get(id).copied().unwrap_or(imported);
            // A copied line is a new item.
            let first = taken.insert(known);
            let exists = self.before.contains_key(&known) || self.task(known).is_some();
            if first && exists {
                *task = Some(known);
            } else if !first {
                item.work = None;
            }
        }
        for (item, task) in lines.iter_mut().filter_map(|line| line.item.as_mut()) {
            if task.is_none() && item.work.is_none() {
                let same = self.before.iter().find(|(id, row)| {
                    !taken.contains(*id) && row.title == item.title && self.task(**id).is_some()
                });
                *task = same.map(|(id, _)| *id).inspect(|id| {
                    taken.insert(*id);
                });
            }
        }
    }

    /// An item whose line someone deleted leaves Tasks too. A file that lost
    /// all its items at once was more likely saved by mistake.
    fn removed_lines(&mut self, lines: &[Line<'_>]) {
        let there: BTreeSet<_> = lines
            .iter()
            .filter_map(|line| line.item.as_ref()?.1)
            .collect();
        if there.is_empty() && self.before.len() > 1 {
            return;
        }
        let gone = self.before.keys().filter(|id| !there.contains(*id));
        let gone: BTreeSet<_> = gone.filter(|id| self.places.contains_key(*id)).collect();
        if gone.is_empty() {
            return;
        }
        self.records.tasks.retain(|task| !gone.contains(&task.id));
        for id in gone {
            self.records.inbox.unlink(*id);
            self.removed.push(*id);
        }
        self.places = places(&self.records.tasks);
        self.changed = true;
    }

    fn task(&self, id: u64) -> Option<&Task> {
        self.places
            .get(&id)
            .map(|&place| &self.records.tasks[place])
    }

    /// The line as it stands from now on. None when its task was removed.
    fn line(&mut self, text: &str, item: &Item<'_>, task: Option<u64>) -> Result<Option<String>> {
        let id = match task {
            Some(id) if self.task(id).is_none() => return Ok(None),
            Some(id) => {
                self.change(id, item);
                id
            }
            None => match self.add(item)? {
                Some(id) => id,
                // The line is too long for a task.
                None => return Ok(Some(text.to_owned())),
            },
        };
        let row = self.agree(id)?;
        let reference = item.reference.map(str::to_owned);
        // The name of an older conversation stays with its item.
        let agent = match reference {
            Some(other) if !other.bytes().all(|b| b.is_ascii_digit()) => Some(other),
            _ => row.agent.clone(),
        };
        let same = item.work == Some(row.id.as_str())
            && item.title == row.title
            && item.done == row.done
            && item.reference.map(str::to_owned) == agent;
        if same {
            return Ok(Some(text.to_owned()));
        }
        let bullet = &text[..text.find('[').unwrap_or_default()];
        Ok(Some(Row { agent, ..row }.line(bullet)))
    }

    /// What the person changed in the file wins over what stood in Tasks.
    fn change(&mut self, id: u64, item: &Item<'_>) {
        let before = self.before.get(&id);
        let title = before.is_none_or(|before| before.title != item.title);
        let done = before.is_none_or(|before| before.done != item.done);
        let Some(&place) = self.places.get(&id) else {
            return;
        };
        let task = &mut self.records.tasks[place];
        let title = title && line_title(&task.title) != item.title && item.title.len() <= 2_000;
        let done = done && task.done != item.done;
        if title {
            task.title = item.title.to_owned();
        }
        if done {
            task.done = item.done;
            task.updated_at = Some(now());
        }
        if title || done {
            task.version = task.version.saturating_add(1);
            self.changed = true;
        }
    }

    fn add(&mut self, item: &Item<'_>) -> Result<Option<u64>> {
        if item.title.len() > 2_000 {
            return Ok(None);
        }
        let task = Workspace::insert_task(
            &mut self.records,
            Task {
                id: 0,
                version: 1,
                title: item.title.to_owned(),
                notes: String::new(),
                done: item.done,
                updated_at: None,
                sessions: Vec::new(),
                links_version: None,
                account: Default::default(),
            },
        )?;
        // The ID of a line from another computer stays with it.
        if let Some(id) = item.work
            && id.bytes().all(lower_hex)
            && self.names.insert(id.to_owned())
        {
            self.ids.insert(task.id, id.to_owned());
        }
        self.places.insert(task.id, self.records.tasks.len() - 1);
        self.changed = true;
        self.added.push(task.id);
        Ok(Some(task.id))
    }

    /// Records how the item stands on both sides now.
    fn agree(&mut self, id: u64) -> Result<Row> {
        let mut task = self.task(id).context("Missing task")?.clone();
        task.sessions = self.sessions.get(&id).cloned().unwrap_or_default();
        let name = match self.before.get(&id) {
            Some(before) => before.id.clone(),
            None if id < IMPORTED => checklist_id(&mut self.ids, id)?,
            None => match self.ids.get(&id) {
                Some(name) => name.clone(),
                None => new_checklist_id()?,
            },
        };
        let row = row(&name, &task);
        self.after.insert(id, row.clone());
        Ok(row)
    }

    fn finish(self, workspace: &mut Workspace) -> Result<Rows> {
        let native = self.ids.into_iter().filter(|(id, _)| *id < IMPORTED);
        let native: BTreeMap<_, _> = native.collect();
        if native.len() > self.known_ids {
            workspace.write_checklist_ids(&native, true)?;
        }
        if self.changed {
            workspace.replace(self.records)?;
        }
        if !self.removed.is_empty() {
            workspace.links.retain(|id, _| !self.removed.contains(id));
            workspace.links_need_save = true;
            workspace.persist_pending_links()?;
        }
        Ok(self.after)
    }
}

fn places(tasks: &[Task]) -> HashMap<u64, usize> {
    let places = tasks.iter().enumerate();
    places.map(|(place, task)| (task.id, place)).collect()
}

impl Row {
    fn line(&self, bullet: &str) -> String {
        let done = if self.done { 'x' } else { ' ' };
        let mut line = format!("{bullet}[{done}] {}", self.title);
        if let Some(agent) = &self.agent {
            line += &format!(" <!-- togle:task={agent} -->");
        }
        line + &format!(" <!-- togle:id={} -->", self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Desk {
        root: tempfile::TempDir,
        workspace: Workspace,
        list: Checklist,
    }

    impl Desk {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            Self {
                workspace: Workspace::open(root.path()).unwrap(),
                list: Checklist::open(root.path()),
                root,
            }
        }

        fn task(&mut self, title: &str) -> Task {
            let saved = self
                .workspace
                .save_task(None, None, title.into(), "Notes".into(), false);
            saved.unwrap()
        }

        fn sync(&mut self) {
            // The first look waits for an editor that may still be writing.
            for _ in 0..3 {
                self.list.sync(&mut self.workspace).unwrap();
            }
        }

        fn text(&self) -> String {
            fs::read_to_string(self.root.path().join(FILE)).unwrap()
        }

        /// Someone changes the file in an editor.
        fn edit(&mut self, change: impl Fn(String) -> String) {
            let file = self.root.path().join(FILE);
            let before = stamp(&file);
            let text = change(fs::read_to_string(&file).unwrap_or_default());
            loop {
                fs::write(&file, &text).unwrap();
                if stamp(&file) != before {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }

        fn tasks(&self) -> Vec<(String, bool)> {
            let tasks = self.workspace.tasks().into_iter();
            tasks.map(|task| (task.title, task.done)).collect()
        }
    }

    fn open(title: &str) -> (String, bool) {
        (title.into(), false)
    }

    #[test]
    fn a_new_line_counts_once_its_task_is_on_the_disk() {
        let mut desk = Desk::new();
        desk.task("First");
        desk.sync();
        let rows = |desk: &Desk| fs::read(desk.root.path().join(ROWS)).unwrap();
        let before = rows(&desk);
        // Nobody can write the file of the tasks for a while.
        let tasks = desk.workspace.path.clone();
        fs::remove_file(&tasks).unwrap();
        fs::create_dir(&tasks).unwrap();
        desk.edit(|text| text + "- [ ] Second\n");
        let request = save::Scope::open();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let wait = || {
            assert!(std::time::Instant::now() < until, "nothing changed");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        while desk.list.sync(&mut desk.workspace).is_ok() {
            wait();
        }
        assert_eq!(rows(&desk), before);
        assert!(desk.text().ends_with("- [ ] Second\n"));

        fs::remove_dir(&tasks).unwrap();
        while rows(&desk) == before {
            let _ = desk.list.sync(&mut desk.workspace);
            wait();
        }
        drop(request);
        let saved = Workspace::open(desk.root.path()).unwrap();
        let titles: Vec<_> = saved.tasks().into_iter().map(|task| task.title).collect();
        assert_eq!(titles.len(), 2, "{titles:?}");
        assert!(titles.contains(&"First".to_owned()) && titles.contains(&"Second".to_owned()));
    }

    #[test]
    fn a_change_in_an_editor_during_a_slow_write_stays() {
        let mut desk = Desk::new();
        desk.task("Water the beds");
        desk.sync();
        desk.edit(|text| text + "- [ ] Call Marta\n");
        let file = desk.root.path().join(FILE);
        let read = stamp(&file);
        let ours = desk
            .text()
            .replace("Call Marta", "Call Marta <!-- togle:id=0 -->");
        // The person saves again while the disk still takes the last write.
        desk.edit(|text| text + "- [ ] Buy seeds\n");
        assert!(write(&file, read, Some(ours), None).is_err());
        assert!(desk.text().ends_with("- [ ] Call Marta\n- [ ] Buy seeds\n"));
        desk.sync();
        let titles = ["Water the beds", "Call Marta", "Buy seeds"];
        assert_eq!(desk.tasks(), titles.map(open));
    }

    #[test]
    fn a_line_gets_one_task_even_if_the_file_was_not_written() {
        let mut desk = Desk::new();
        desk.task("Water the beds");
        desk.sync();
        desk.edit(|text| text + "- [ ] Call Marta\n");
        // Its first look only sees that the file changed.
        desk.list.sync(&mut desk.workspace).unwrap();
        let scope = save::Scope::open();
        desk.list.sync(&mut desk.workspace).unwrap();
        drop(scope);
        let (tell, done) = sync_channel(1);
        tell.send(Err(anyhow!("The disk is full"))).unwrap();
        let writing = desk.list.writing.as_mut().expect("it writes beside");
        while writing.done.try_recv().is_err() {
            std::thread::yield_now();
        }
        writing.done = done;
        assert!(desk.list.sync(&mut desk.workspace).is_err());
        // The file has the line without a mark again.
        desk.edit(|text| {
            let line = text.lines().find(|line| line.contains("Marta")).unwrap();
            text.replace(line, "- [ ] Call Marta")
        });
        desk.sync();
        assert_eq!(desk.tasks(), ["Water the beds", "Call Marta"].map(open));
    }

    #[test]
    fn tasks_and_the_file_follow_each_other() {
        let mut desk = Desk::new();
        desk.sync();
        assert!(!desk.root.path().join(FILE).exists(), "no task, no file");
        let first = desk.task("Review the copy");
        desk.task("Fix the login <!-- soon -->");
        desk.sync();
        let text = desk.text();
        assert!(text.starts_with("# To do\n\n- [ ] Review the copy <!-- togle:id="));
        assert!(text.contains("- [ ] Fix the login soon <!-- togle:id="));
        assert_eq!(text.lines().count(), 4);
        // Writing it does not count as a change by someone else.
        let version = |desk: &Desk| desk.workspace.tasks()[0].version;
        desk.sync();
        assert_eq!((version(&desk), desk.text()), (1, text));

        desk.edit(|text| text.replace("- [ ] Review the copy", "* [x] Review the new copy"));
        desk.edit(|text| format!("{text}\nBuy milk is not an item\n  - [ ] Call Marta\n"));
        desk.sync();
        let expected = [
            ("Review the new copy".to_owned(), true),
            open("Fix the login <!-- soon -->"),
            open("Call Marta"),
        ];
        assert_eq!(desk.tasks(), expected);
        let text = desk.text();
        assert!(text.contains("* [x] Review the new copy <!-- togle:id="));
        assert!(text.contains("\nBuy milk is not an item\n  - [ ] Call Marta <!-- togle:id="));

        // A change in Togle keeps the rest of the file.
        let task = desk.workspace.tasks()[2].clone();
        let save = desk.workspace.save_task(
            Some(task.id),
            Some(task.version),
            "Call Marta today".into(),
            String::new(),
            true,
        );
        save.unwrap();
        let linked = desk.workspace.tasks()[0].clone();
        let session = desk
            .workspace
            .link_session(first.id, linked.version, None, 42, true);
        session.unwrap();
        desk.sync();
        let text = desk.text();
        assert!(text.contains("  - [x] Call Marta today <!-- togle:id="));
        assert!(text.contains("Review the new copy <!-- togle:task=42 --> <!-- togle:id="));
        assert!(text.contains("\nBuy milk is not an item\n"));
        assert_eq!(desk.workspace.tasks()[0].notes, "Notes");
    }

    #[test]
    fn a_deleted_item_leaves_both_sides_but_a_lost_file_takes_nothing() {
        let mut desk = Desk::new();
        for title in ["One", "Two", "Three"] {
            desk.task(title);
        }
        desk.sync();
        let without = |text: String, word: &str| -> String {
            let lines = text.lines().filter(|line| !line.contains(word));
            lines.map(|line| format!("{line}\r\n")).collect()
        };
        desk.edit(|text| without(text, "Two"));
        desk.sync();
        assert_eq!(desk.tasks(), [open("One"), open("Three")]);
        assert!(!desk.text().contains("Two"));
        let task = desk.workspace.tasks()[0].clone();
        desk.workspace
            .remove_task(task.id, task.version, task.links_version)
            .unwrap();
        desk.sync();
        assert!(!desk.text().contains("One") && desk.text().contains("Three"));
        assert!(desk.text().ends_with("-->\r\n"), "its line ends stay");

        desk.task("Four");
        desk.sync();
        desk.edit(|_| String::new());
        desk.sync();
        assert_eq!(desk.tasks(), [open("Three"), open("Four")]);
        assert!(desk.text().contains("Three") && desk.text().contains("Four"));
        fs::remove_file(desk.root.path().join(FILE)).unwrap();
        desk.sync();
        assert_eq!(desk.tasks().len(), 2);
        assert!(desk.text().contains("Three") && desk.text().contains("Four"));
    }

    #[test]
    fn both_sides_can_change_while_the_host_is_off() {
        let mut desk = Desk::new();
        desk.task("Title");
        desk.task("Other");
        desk.sync();
        let task = desk.workspace.tasks()[0].clone();
        desk.workspace
            .save_task(Some(task.id), Some(1), "Title".into(), "Notes".into(), true)
            .unwrap();
        desk.task("Added in Togle");
        desk.edit(|text| text.replace("] Title", "] New title"));
        desk.edit(|text| format!("{text}- [ ] Added in the editor\n"));
        desk.list = Checklist::open(desk.root.path());
        desk.sync();
        let expected = [
            ("New title".to_owned(), true),
            open("Other"),
            open("Added in Togle"),
            open("Added in the editor"),
        ];
        assert_eq!(desk.tasks(), expected);
        let text = desk.text();
        assert!(text.contains("- [x] New title <!-- togle:id="));
        assert_eq!(text.matches("togle:id=").count(), 4);
    }

    #[test]
    fn a_copied_line_is_a_new_item_and_a_lost_comment_comes_back() {
        let mut desk = Desk::new();
        let first = desk.task("Pack the box");
        desk.sync();
        let line = desk.text().lines().last().unwrap().to_owned();
        desk.edit(|text| format!("{text}{line}\n"));
        desk.sync();
        assert_eq!(desk.tasks(), [open("Pack the box"), open("Pack the box")]);
        let mut ids: Vec<_> = desk.text().lines().skip(2).map(str::to_owned).collect();
        ids.dedup();
        assert_eq!(ids.len(), 2, "each has an ID of its own");

        let mut desk = Desk::new();
        let again = desk.task("Pack the box");
        assert_eq!(again.id, first.id);
        desk.sync();
        let line = desk.text();
        desk.edit(|_| "# To do\n\n- [x] Pack the box\n".into());
        desk.sync();
        assert_eq!(desk.tasks(), [("Pack the box".to_owned(), true)]);
        assert_eq!(desk.text(), line.replace("[ ]", "[x]"), "with the same ID");
        // An older conversation keeps its name on its line.
        let agent = "- [ ] Old one <!-- togle:task=claude:3f2a -->\n";
        desk.edit(|text| text + agent);
        desk.sync();
        assert!(
            desk.text()
                .contains("- [ ] Old one <!-- togle:task=claude:3f2a --> <!-- togle:id=")
        );
    }
}
