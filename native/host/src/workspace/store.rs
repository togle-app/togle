//! How the workspace reaches the disk. `workspace.json` holds all of it. A
//! small one is written again with every change. A large one stays, and each
//! change goes to the end of `workspace.changes`. Both become one file again
//! when the host starts, when it stops, and when there are many changes.
use super::{FORMAT, Records};
use crate::damaged::whole as is_whole;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    fmt::Display,
    fs::{File, OpenOptions},
    io::{ErrorKind, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

pub(super) const FILE: &str = "workspace.json";
pub(super) const CHANGES: &str = "workspace.changes";
/// Up to this size the whole file is as quick as a single change.
pub(super) const SMALL: usize = 256 * 1024;
/// So many bytes of changes become part of the whole file.
const MOST_CHANGES: u64 = 1024 * 1024;

/// What is different between two states of the records.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Change {
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    set: Map<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    lists: BTreeMap<String, ListChange>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    maps: BTreeMap<String, MapChange>,
}

#[derive(Default, Serialize, Deserialize)]
struct ListChange {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    gone: Vec<u64>,
    /// New entries come last. The others keep their place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    put: Vec<Value>,
}

#[derive(Default, Serialize, Deserialize)]
struct MapChange {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    gone: Vec<String>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    put: Map<String, Value>,
}

impl Change {
    fn is_empty(&self) -> bool {
        self.set.is_empty() && self.lists.is_empty() && self.maps.is_empty()
    }

    pub fn whole<T: PartialEq + Serialize>(&mut self, name: &str, old: &T, new: &T) -> Result<()> {
        if old != new {
            self.set.insert(name.into(), serde_json::to_value(new)?);
        }
        Ok(())
    }

    pub fn map<K: Ord + Display, V: PartialEq + Serialize>(
        &mut self,
        name: &str,
        old: &BTreeMap<K, V>,
        new: &BTreeMap<K, V>,
    ) -> Result<()> {
        let mut change = MapChange::default();
        for (key, value) in new {
            if old.get(key) != Some(value) {
                let value = serde_json::to_value(value)?;
                change.put.insert(key.to_string(), value);
            }
        }
        let gone = old.keys().filter(|key| !new.contains_key(key));
        change.gone = gone.map(ToString::to_string).collect();
        if !change.put.is_empty() || !change.gone.is_empty() {
            self.maps.insert(name.into(), change);
        }
        Ok(())
    }

    fn list<T: PartialEq + Serialize>(
        &mut self,
        name: &str,
        old: &[T],
        new: &[T],
        id: impl Fn(&T) -> u64,
    ) -> Result<()> {
        let before: HashMap<_, _> = old.iter().map(|one| (id(one), one)).collect();
        let after: HashSet<_> = new.iter().map(&id).collect();
        let mut change = ListChange::default();
        let mut order = Vec::with_capacity(new.len());
        for one in old.iter().map(&id) {
            if after.contains(&one) {
                order.push(one);
            } else {
                change.gone.push(one);
            }
        }
        for one in new {
            let known = before.get(&id(one));
            if known.is_none() {
                order.push(id(one));
            }
            if known.is_none_or(|known| *known != one) {
                change.put.push(serde_json::to_value(one)?);
            }
        }
        if !new.iter().map(&id).eq(order) {
            // Someone put them in another order.
            self.set.insert(name.into(), serde_json::to_value(new)?);
        } else if !change.gone.is_empty() || !change.put.is_empty() {
            self.lists.insert(name.into(), change);
        }
        Ok(())
    }

    fn between(old: &Records, new: &Records) -> Result<Self> {
        // A new field has to be named here, or a large workspace loses it.
        let Records {
            format: _,
            changes: _,
            forgotten: _,
            next_task,
            tasks,
            checklist_ids,
            next_job,
            next_run,
            jobs,
            job_history,
            past_jobs,
            manual_runs,
            run_tasks,
            phone_jobs,
            ended_checks,
            copied,
            reports,
            bindings,
            github,
            inbox_marks,
            inbox,
            next_meeting,
            meetings,
            meeting_evidence,
            preparation_reviews,
            next_follow_up,
            meeting_follow_ups,
            calendar_access,
            account_agents,
        } = new;
        let mut change = Self::default();
        change.whole("next_task", &old.next_task, next_task)?;
        change.whole("next_job", &old.next_job, next_job)?;
        change.whole("next_run", &old.next_run, next_run)?;
        change.whole("next_meeting", &old.next_meeting, next_meeting)?;
        change.whole("next_follow_up", &old.next_follow_up, next_follow_up)?;
        change.whole("manual_runs", &old.manual_runs, manual_runs)?;
        change.whole("ended_checks", &old.ended_checks, ended_checks)?;
        change.list("tasks", &old.tasks, tasks, |task| task.id)?;
        change.list("jobs", &old.jobs, jobs, |job| job.id)?;
        change.list("meetings", &old.meetings, meetings, |one| one.id)?;
        change.map("checklist_ids", &old.checklist_ids, checklist_ids)?;
        change.map("job_history", &old.job_history, job_history)?;
        change.map("past_jobs", &old.past_jobs, past_jobs)?;
        change.map("run_tasks", &old.run_tasks, run_tasks)?;
        change.map("phone_jobs", &old.phone_jobs, phone_jobs)?;
        change.map("copied", &old.copied, copied)?;
        change.map("reports", &old.reports, reports)?;
        change.map("bindings", &old.bindings, bindings)?;
        change.map("github", &old.github, github)?;
        change.map("inbox_marks", &old.inbox_marks, inbox_marks)?;
        change.map("meeting_evidence", &old.meeting_evidence, meeting_evidence)?;
        change.map(
            "preparation_reviews",
            &old.preparation_reviews,
            preparation_reviews,
        )?;
        change.map(
            "meeting_follow_ups",
            &old.meeting_follow_ups,
            meeting_follow_ups,
        )?;
        change.map("calendar_access", &old.calendar_access, calendar_access)?;
        change.map("account_agents", &old.account_agents, account_agents)?;
        inbox.changes(&old.inbox, &mut change)?;
        Ok(change)
    }
}

/// The rows of a list, empty where one went away, and where each one is.
type Rows = (Vec<Option<Value>>, HashMap<u64, usize>);

/// The records as plain JSON while the changes go in, one after the other.
struct Replay {
    whole: Value,
    lists: HashMap<String, Rows>,
}

fn field<'a>(whole: &'a mut Value, name: &str) -> Result<&'a mut Value> {
    let mut place = whole;
    for part in name.split('/') {
        if place.is_null() {
            *place = Value::Object(Map::new());
        }
        let object = place.as_object_mut().context("Invalid workspace")?;
        place = object.entry(part).or_insert(Value::Null);
    }
    Ok(place)
}

fn number(entry: &Value) -> Result<u64> {
    entry["id"].as_u64().context("Invalid workspace entry")
}

impl Replay {
    fn add(&mut self, change: Change) -> Result<()> {
        for (name, value) in change.set {
            self.lists.remove(&name);
            *field(&mut self.whole, &name)? = value;
        }
        for (name, change) in change.lists {
            if !self.lists.contains_key(&name) {
                let rows = match field(&mut self.whole, &name)?.take() {
                    Value::Null => Vec::new(),
                    Value::Array(rows) => rows,
                    _ => anyhow::bail!("Invalid workspace"),
                };
                let mut places = HashMap::new();
                for (place, row) in rows.iter().enumerate() {
                    places.insert(number(row)?, place);
                }
                let rows = rows.into_iter().map(Some).collect();
                self.lists.insert(name.clone(), (rows, places));
            }
            let (rows, places) = self.lists.get_mut(&name).context("Missing list")?;
            for id in change.gone {
                if let Some(place) = places.remove(&id) {
                    rows[place] = None;
                }
            }
            for row in change.put {
                let id = number(&row)?;
                if let Some(&place) = places.get(&id) {
                    rows[place] = Some(row);
                } else {
                    places.insert(id, rows.len());
                    rows.push(Some(row));
                }
            }
        }
        for (name, change) in change.maps {
            let place = field(&mut self.whole, &name)?;
            if place.is_null() {
                *place = Value::Object(Map::new());
            }
            let map = place.as_object_mut().context("Invalid workspace")?;
            for key in change.gone {
                map.remove(&key);
            }
            map.extend(change.put);
        }
        Ok(())
    }

    fn records(mut self) -> Result<Records> {
        for (name, (rows, _)) in std::mem::take(&mut self.lists) {
            *field(&mut self.whole, &name)? = rows.into_iter().flatten().collect();
        }
        // Numbers as the keys of a map only come back from text.
        Ok(serde_json::from_slice(&serde_json::to_vec(&self.whole)?)?)
    }
}

#[derive(Serialize, Deserialize)]
struct Head {
    /// The whole file that these changes belong to.
    base: String,
}

pub(super) struct Store {
    /// The name of a large file on the disk. Changes to it go to the end of
    /// the other one.
    base: Option<String>,
    /// How long that one is. None before this host started it.
    size: Option<u64>,
    /// The disk has changes beside the whole file.
    apart: bool,
    disk: Arc<Disk>,
}

/// What both files say.
pub(super) struct Found {
    pub store: Store,
    /// Nothing without the whole file or when that one is damaged.
    pub records: Option<Records>,
    /// The file that is damaged. The records have every change before the
    /// damage.
    pub broken: Option<&'static str>,
}

/// Writes in order what the store decided. The host goes on meanwhile.
struct Disk {
    folder: PathBuf,
    due: Mutex<VecDeque<Due>>,
    /// The changes that are safe. Only the one who writes holds it.
    changes: Mutex<Changes>,
}

#[derive(Default)]
struct Changes {
    file: Option<File>,
    size: u64,
}

struct Due {
    number: u64,
    /// The whole file, or a part of the changes that starts or goes on.
    kind: Kind,
    bytes: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Whole,
    First,
    More,
}

impl Disk {
    /// Writes everything that is due. What fails stays due.
    fn write(&self) -> Result<()> {
        let mut changes = self.changes.lock().unwrap();
        loop {
            let mut due = std::mem::take(&mut *self.due.lock().unwrap());
            // A whole file has every change before it.
            if let Some(last) = due.iter().rposition(|one| one.kind == Kind::Whole) {
                due.drain(..last);
            }
            let Some(first) = due.front() else {
                return Ok(());
            };
            let whole = first.kind == Kind::Whole;
            let count = if whole { 1 } else { due.len() };
            let written = if whole {
                self.whole(&mut changes, &first.bytes)
            } else {
                self.add(&mut changes, &due)
            };
            if written.is_ok() {
                due.drain(..count);
            }
            let mut waiting = self.due.lock().unwrap();
            due.append(&mut waiting);
            *waiting = due;
            drop(waiting);
            written?;
        }
    }

    fn whole(&self, changes: &mut Changes, text: &[u8]) -> Result<()> {
        crate::save::put(&self.folder.join(FILE), text, || Ok(()))?;
        // These belong to the file before. A new one starts when it is needed.
        *changes = Changes::default();
        let _ = std::fs::remove_file(self.folder.join(CHANGES));
        Ok(())
    }

    fn add(&self, changes: &mut Changes, due: &VecDeque<Due>) -> Result<()> {
        let path = self.folder.join(CHANGES);
        let starts = due.front().is_some_and(|one| one.kind == Kind::First);
        let mut file = match changes.file.take().filter(|_| !starts) {
            Some(file) => file,
            None if starts => {
                changes.size = 0;
                File::create(path)?
            }
            None => {
                // Half a line must not stand before the next one.
                let mut file = OpenOptions::new().write(true).open(path)?;
                file.set_len(changes.size)?;
                file.seek(SeekFrom::End(0))?;
                file
            }
        };
        let lines: Vec<u8> = due.iter().flat_map(|one| &one.bytes).copied().collect();
        // After an error the file is opened again, at its last safe end.
        file.write_all(&lines)?;
        file.sync_data()?;
        #[cfg(unix)]
        if starts {
            File::open(&self.folder)?.sync_all()?;
        }
        changes.size += lines.len() as u64;
        changes.file = Some(file);
        Ok(())
    }
}

impl Store {
    /// Reads both files and changes neither.
    pub fn open(folder: &Path) -> Result<Found> {
        const UNREADABLE: &str = "Could not read the Native Dev workspace";
        let found = |store, records, broken| Found {
            store,
            records,
            broken,
        };
        let disk = Disk {
            folder: folder.into(),
            due: Mutex::default(),
            changes: Mutex::default(),
        };
        let mut store = Self {
            base: None,
            size: None,
            apart: false,
            disk: Arc::new(disk),
        };
        let whole = match std::fs::read(folder.join(FILE)) {
            Ok(whole) => whole,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(found(store, None, None));
            }
            Err(error) => return Err(error.into()),
        };
        let mut records: Records = match serde_json::from_slice(&whole) {
            Ok(records) => records,
            Err(_) if !is_whole(&whole) => return Ok(found(store, None, Some(FILE))),
            // Another version may understand it.
            Err(error) => return Err(error).context(UNREADABLE),
        };
        store.base = records.changes.take();
        let format = records.format;
        let changes = match &store.base {
            Some(base) if format == FORMAT => {
                changes(&folder.join(CHANGES), base).context(UNREADABLE)?
            }
            _ => Changed::default(),
        };
        let broken = changes.broken.then_some(CHANGES);
        // The next save writes everything into one file again.
        store.apart = changes.broken || !changes.all.is_empty();
        if !changes.all.is_empty() {
            let mut replay = Replay {
                whole: serde_json::from_slice(&whole)?,
                lists: HashMap::new(),
            };
            for change in changes.all {
                replay.add(change).context(UNREADABLE)?;
            }
            records = replay.records().context(UNREADABLE)?;
            records.changes = None;
        }
        Ok(found(store, Some(records), broken))
    }

    pub fn save(&mut self, old: &Records, new: &Records) -> Result<()> {
        if let Some(base) = &self.base
            && (!self.apart || self.size.is_some())
        {
            let change = Change::between(old, new)?;
            if change.is_empty() {
                return Ok(());
            }
            let mut lines = Vec::new();
            if self.size.is_none() {
                lines = serde_json::to_vec(&Head { base: base.clone() })?;
                lines.push(b'\n');
            }
            serde_json::to_writer(&mut lines, &change)?;
            lines.push(b'\n');
            let size = self.size.unwrap_or_default() + lines.len() as u64;
            if size <= MOST_CHANGES {
                let kind = match self.size {
                    None => Kind::First,
                    Some(_) => Kind::More,
                };
                return self.send(kind, lines, (self.base.clone(), Some(size), true));
            }
        }
        self.write(new)
    }

    /// The disk gets this after everything before it. When nobody can go on
    /// without it and it fails, the store is as it was.
    fn send(
        &mut self,
        kind: Kind,
        bytes: Vec<u8>,
        (base, size, apart): (Option<String>, Option<u64>, bool),
    ) -> Result<()> {
        static NUMBER: AtomicU64 = AtomicU64::new(1);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        self.disk.due.lock().unwrap().push_back(Due {
            number,
            kind,
            bytes,
        });
        let disk = self.disk.clone();
        let saved = crate::save::own(&self.disk.folder.join(FILE), move || disk.write());
        if saved.is_err() {
            let mut due = self.disk.due.lock().unwrap();
            due.retain(|one| one.number != number);
            return saved;
        }
        (self.base, self.size, self.apart) = (base, size, apart);
        Ok(())
    }

    /// Writes everything into the one file that every version reads.
    fn write(&mut self, records: &Records) -> Result<()> {
        let mut text = serde_json::to_vec(records)?;
        let mut base = None;
        if text.len() > SMALL {
            let mut name = [0; 8];
            getrandom::fill(&mut name).map_err(|_| anyhow::anyhow!("Could not name a file"))?;
            let name = format!("{:016x}", u64::from_le_bytes(name));
            ensure!(text.pop() == Some(b'}'), "Invalid workspace");
            text.extend(format!(",\"changes\":\"{name}\"}}").as_bytes());
            base = Some(name);
        }
        self.send(Kind::Whole, text, (base, None, false))
    }

    /// Leaves one file with everything, for this version or an earlier one.
    pub fn settle(&mut self, records: &Records) -> Result<()> {
        if self.apart {
            self.write(records)?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Changed {
    all: Vec<Change>,
    /// More of them follow after a damaged part.
    broken: bool,
}

/// The confirmed changes to this file.
fn changes(path: &Path, base: &str) -> Result<Changed> {
    let mut found = Changed::default();
    let text = match std::fs::read(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(found),
        Err(error) => return Err(error.into()),
    };
    // The host can end while it writes the last line. Nobody was told that
    // this change was saved.
    let end = text.iter().rposition(|byte| *byte == b'\n').unwrap_or(0);
    let mut lines = text[..end].split(|byte| *byte == b'\n');
    let head = lines.next().unwrap_or_default();
    if !serde_json::from_slice::<Head>(head).is_ok_and(|head| head.base == base) {
        found.broken = end > 0 && !is_whole(head);
        return Ok(found);
    }
    let mut lines = lines.peekable();
    while let Some(line) = lines.next() {
        match serde_json::from_slice(line) {
            Ok(change) => found.all.push(change),
            Err(_) if lines.peek().is_none() => {}
            Err(_) if !is_whole(line) => {
                found.broken = true;
                break;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
