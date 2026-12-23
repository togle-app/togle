//! The calls this computer heard. Every call is one sealed file, and a sealed index lists them.
//!
//! Capture begins a call, adds lines while it runs and finishes it. It never touches the title, the notes or the meeting,
//! because the person can change those meanwhile. A deleted call never comes back: capture only writes a call it began.
use crate::vault::{Sealer, Vault};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use togle_session::calls::{
    Call, CallAgent, CallHit, CallHitLine, CallLine, CallMeeting, CallRow, CallStatus, LINE_LIMIT,
    NotesState, speech, title,
};

mod desk;
pub(crate) mod export;
pub(crate) mod writing;
pub(crate) use desk::Desk;

#[cfg(test)]
mod tests;

const LARGEST: usize = 48 * 1024 * 1024;
const LARGEST_INDEX: usize = 8 * 1024 * 1024;
/// Searching opens each call, so it looks at the latest ones and stops after enough of them match.
const SEARCHED: usize = 120;
const FOUND: usize = 30;
/// A running call is written this often, so that a crash loses little of it.
const SAVE_EVERY: Duration = Duration::from_secs(5);
const OPENED: usize = 4;
const MOST_AGENTS: usize = 20;
/// Which agents work with a call is forgotten this long after the last change.
const AGENTS_KEPT: i64 = 30 * 24 * 3_600_000;

pub(crate) const GONE: &str = "This call is no longer available.";
const INTERRUPTED: &str = "Notes generation was interrupted. Generate notes again to retry.";

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| {
            i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
        })
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Agents {
    changed: i64,
    list: Vec<CallAgent>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Index {
    next: u64,
    rows: BTreeMap<u64, CallRow>,
    agents: BTreeMap<u64, Agents>,
    /// Notes are written on their own after a call.
    automatic_notes: bool,
    /// Calls that Geni was asked to name, and when it may be asked again.
    named: BTreeMap<u64, Option<i64>>,
}

impl Default for Index {
    fn default() -> Self {
        Self {
            next: 0,
            rows: BTreeMap::new(),
            agents: BTreeMap::new(),
            automatic_notes: true,
            named: BTreeMap::new(),
        }
    }
}

struct Running {
    call: Call,
    changed: bool,
    saved: Instant,
}

pub(crate) struct Calls {
    root: PathBuf,
    sealer: Option<Sealer>,
    index: Option<Index>,
    running: Option<Running>,
    /// The calls looked at last. Old ones must not collect in memory.
    opened: Vec<Call>,
    /// Calls that ended since the last look. They get their notes.
    ended: Vec<u64>,
}

fn name(id: u64) -> String {
    format!("call-{id}")
}

impl Calls {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            sealer: None,
            index: None,
            running: None,
            opened: Vec::new(),
            ended: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn fixture(root: &Path) -> Self {
        Self {
            sealer: Some(Sealer::fixture()),
            ..Self::new(root)
        }
    }

    fn folder(&self) -> PathBuf {
        self.root.join("calls")
    }

    fn path(&self, id: u64) -> PathBuf {
        self.folder().join(format!("{id}.sealed"))
    }

    fn sealer(&mut self, create: bool) -> Result<&Sealer> {
        if self.sealer.is_none() {
            self.sealer = Some(Vault::new(&self.root)?.sealer(create)?);
        }
        self.sealer.as_ref().context("Missing device key")
    }

    fn index(&mut self) -> Result<&mut Index> {
        if self.index.is_none() {
            let index = self.load()?;
            self.index = Some(index);
        }
        self.index.as_mut().context("Missing call list")
    }

    /// The saved list, corrected by the files that are really there. A call that was running when Togle stopped, and notes
    /// that were being written, say so instead of waiting for ever.
    fn load(&mut self) -> Result<Index> {
        let mut files = Vec::new();
        match std::fs::read_dir(self.folder()) {
            Ok(entries) => {
                for entry in entries {
                    let file = entry?.file_name();
                    if let Some(id) = file
                        .to_str()
                        .and_then(|name| name.strip_suffix(".sealed"))
                        .and_then(|name| name.parse::<u64>().ok())
                    {
                        files.push(id);
                    }
                }
            }
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Index::default()),
            Err(error) => return Err(error.into()),
        }
        let path = self.folder().join("index.sealed");
        if files.is_empty() && !path.exists() {
            return Ok(Index::default());
        }
        let saved = self
            .sealer(false)?
            .read(&path, "calls", LARGEST_INDEX)?
            .and_then(|text| serde_json::from_slice::<Index>(&text).ok());
        let complete = saved.is_some();
        let mut index = saved.unwrap_or_default();
        let before = index.rows.len();
        index.rows.retain(|id, _| files.contains(id));
        let mut changed = !complete || index.rows.len() != before;
        for id in files {
            index.next = index.next.max(id);
            let row = index.rows.get(&id);
            let settled = row.is_some_and(|row| {
                row.status != CallStatus::Live && row.notes != NotesState::Writing
            });
            if settled {
                continue;
            }
            // One unreadable file must not hide the other calls.
            let Ok(mut call) = self.read(id) else {
                continue;
            };
            let mut fixed = false;
            if call.is_live() {
                call.status = CallStatus::Interrupted;
                call.ended_at = Some(call.lines.last().map_or(call.started_at, |line| line.end));
                fixed = true;
            }
            if let Some(notes) = call
                .notes
                .as_mut()
                .filter(|notes| notes.state == NotesState::Writing)
            {
                notes.state = NotesState::Failed;
                notes.problem = Some(INTERRUPTED.into());
                notes.revision += 1;
                fixed = true;
            }
            if fixed {
                call.version += 1;
                self.write(&call)?;
            }
            index.rows.insert(id, call.row());
            changed = true;
        }
        let kept: Vec<_> = index.rows.keys().copied().collect();
        let old = now() - AGENTS_KEPT;
        index
            .agents
            .retain(|id, agents| kept.contains(id) && agents.changed >= old);
        index.named.retain(|id, _| kept.contains(id));
        if changed {
            self.write_index(&index)?;
        }
        Ok(index)
    }

    fn read(&mut self, id: u64) -> Result<Call> {
        let path = self.path(id);
        let text = self
            .sealer(false)?
            .read(&path, &name(id), LARGEST)?
            .context(GONE)?;
        let call: Call = serde_json::from_slice(&text)
            .map_err(|_| anyhow::anyhow!("Could not read this call"))?;
        ensure!(call.id == id, "Could not read this call");
        Ok(call)
    }

    fn write(&mut self, call: &Call) -> Result<()> {
        let path = self.path(call.id);
        let text = zeroize::Zeroizing::new(serde_json::to_vec(call)?);
        ensure!(text.len() <= LARGEST, "This call is too long to save");
        self.sealer(true)?.write(&path, &name(call.id), &text)
    }

    fn write_index(&mut self, index: &Index) -> Result<()> {
        let path = self.folder().join("index.sealed");
        let text = zeroize::Zeroizing::new(serde_json::to_vec(index)?);
        self.sealer(true)?.write(&path, "calls", &text)
    }

    fn change_index(&mut self, change: impl FnOnce(&mut Index)) -> Result<()> {
        let mut index = self.index()?.clone();
        change(&mut index);
        self.write_index(&index)?;
        self.index = Some(index);
        Ok(())
    }

    /// Every call, the newest first.
    pub fn rows(&mut self) -> Result<Vec<CallRow>> {
        let live = self.running.as_ref().map(|running| running.call.row());
        let mut rows: Vec<_> = self.index()?.rows.values().cloned().collect();
        if let Some(live) = live
            && let Some(row) = rows.iter_mut().find(|row| row.id == live.id)
        {
            *row = live;
        }
        rows.sort_by_key(|row| std::cmp::Reverse((row.started_at, row.id)));
        Ok(rows)
    }

    #[cfg(test)]
    pub fn row(&mut self, id: u64) -> Option<CallRow> {
        self.index().ok()?.rows.get(&id).cloned()
    }

    pub fn get(&mut self, id: u64) -> Result<Call> {
        if let Some(running) = self
            .running
            .as_ref()
            .filter(|running| running.call.id == id)
        {
            return Ok(running.call.clone());
        }
        ensure!(self.index()?.rows.contains_key(&id), "{GONE}");
        if let Some(at) = self.opened.iter().position(|call| call.id == id) {
            let call = self.opened.remove(at);
            self.opened.push(call.clone());
            return Ok(call);
        }
        let call = self.read(id)?;
        self.remember(call.clone());
        Ok(call)
    }

    fn remember(&mut self, call: Call) {
        self.opened.retain(|other| other.id != call.id);
        self.opened.push(call);
        if self.opened.len() > OPENED {
            self.opened.remove(0);
        }
    }

    /// Changes one call and saves it at once.
    pub fn change(
        &mut self,
        id: u64,
        change: impl FnOnce(&mut Call) -> Result<()>,
    ) -> Result<Call> {
        let mut call = self.get(id)?;
        change(&mut call)?;
        call.id = id;
        call.version += 1;
        call.settle_title();
        self.write(&call)?;
        let row = call.row();
        self.change_index(|index| {
            index.rows.insert(id, row);
        })?;
        if let Some(running) = self
            .running
            .as_mut()
            .filter(|running| running.call.id == id)
        {
            running.call = call.clone();
            running.changed = false;
            running.saved = Instant::now();
        } else {
            self.remember(call.clone());
        }
        Ok(call)
    }

    /// A call that starts now. It is in the list before anyone said a word.
    #[allow(dead_code, reason = "The recorder of the voice feature calls it")]
    pub fn begin(&mut self, meeting: Option<CallMeeting>, brief: String, at: i64) -> Result<u64> {
        ensure!(
            self.running.is_none(),
            "End the current call before starting another"
        );
        let id = self.index()?.next + 1;
        let mut call = Call::live(id, at, meeting);
        call.brief = brief;
        call.settle_title();
        self.add(&call)?;
        self.running = Some(Running {
            call,
            changed: false,
            saved: Instant::now(),
        });
        Ok(id)
    }

    fn add(&mut self, call: &Call) -> Result<()> {
        self.write(call)?;
        let row = call.row();
        self.change_index(|index| {
            index.next = index.next.max(row.id);
            index.rows.insert(row.id, row);
        })
    }

    /// Adds a call that ended elsewhere, such as one of an earlier Togle version.
    #[allow(dead_code, reason = "The import of earlier calls uses it")]
    pub fn keep(&mut self, mut call: Call) -> Result<u64> {
        call.id = self.index()?.next + 1;
        call.version = 1;
        call.settle_title();
        self.add(&call)?;
        Ok(call.id)
    }

    pub fn running(&self) -> Option<&Call> {
        self.running.as_ref().map(|running| &running.call)
    }

    /// A change by capture while the call runs. It reaches the disk with the next `tick`.
    #[allow(dead_code, reason = "The recorder of the voice feature calls it")]
    pub fn capture(&mut self, id: u64, change: impl FnOnce(&mut Call)) -> Result<()> {
        let running = self
            .running
            .as_mut()
            .filter(|running| running.call.id == id)
            .context("This call is not running")?;
        change(&mut running.call);
        let lines = &mut running.call.lines;
        if lines.len() > LINE_LIMIT {
            lines.drain(..lines.len() - LINE_LIMIT);
        }
        running.call.version += 1;
        running.changed = true;
        Ok(())
    }

    /// Adds what was heard, or corrects the line that has the same number.
    #[allow(dead_code, reason = "The recorder of the voice feature calls it")]
    pub fn heard(&mut self, id: u64, line: CallLine) -> Result<()> {
        self.capture(id, |call| {
            match call.lines.iter_mut().rev().find(|old| old.id == line.id) {
                Some(old) => *old = line,
                None => call.lines.push(line),
            }
        })
    }

    #[allow(dead_code, reason = "The recorder of the voice feature calls it")]
    pub fn finish(&mut self, id: u64, at: i64) -> Result<Call> {
        self.capture(id, |call| {
            call.status = CallStatus::Ended;
            call.ended_at = Some(at.max(call.started_at));
        })?;
        let running = self.running.take().context(GONE)?;
        let call = running.call;
        if let Err(error) = self.write(&call) {
            // Keep it in memory. The next `finish` can still save it.
            self.running = Some(Running {
                call,
                changed: true,
                saved: Instant::now(),
            });
            return Err(error);
        }
        let row = call.row();
        self.change_index(|index| {
            index.rows.insert(id, row);
        })?;
        self.remember(call.clone());
        self.ended.push(id);
        Ok(call)
    }

    /// The calls that ended since this was last asked.
    pub fn take_ended(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.ended)
    }

    /// The calls that have no name yet and that Geni may be asked about.
    pub fn unnamed(&mut self, at: i64) -> Vec<u64> {
        let Ok(index) = self.index() else {
            return Vec::new();
        };
        index
            .rows
            .values()
            .filter(|row| {
                row.titled_by == togle_session::calls::TitledBy::Nobody
                    && row.status != CallStatus::Live
                    && match index.named.get(&row.id) {
                        None => true,
                        Some(retry) => retry.is_some_and(|retry| retry <= at),
                    }
            })
            .map(|row| row.id)
            .collect()
    }

    pub fn asked_name(&mut self, id: u64, retry: Option<i64>) -> Result<()> {
        self.change_index(|index| {
            index.named.insert(id, retry);
        })
    }

    /// Saves a running call that changed. A failed write is tried again with the next one.
    pub fn tick(&mut self) {
        let Some(running) = self
            .running
            .as_mut()
            .filter(|running| running.changed && running.saved.elapsed() >= SAVE_EVERY)
        else {
            return;
        };
        running.saved = Instant::now();
        let call = running.call.clone();
        if self.write(&call).is_ok()
            && let Some(running) = &mut self.running
        {
            running.changed = running.call.version != call.version;
        }
    }

    pub fn rename(&mut self, id: u64, title: &str) -> Result<Call> {
        let title = title::typed(title).map_err(anyhow::Error::msg)?;
        self.change(id, |call| {
            call.title = title;
            call.titled_by = togle_session::calls::TitledBy::Person;
            Ok(())
        })
    }

    pub fn remove(&mut self, id: u64) -> Result<()> {
        ensure!(
            self.running
                .as_ref()
                .is_none_or(|running| running.call.id != id),
            "End the call before deleting it."
        );
        self.index()?;
        self.opened.retain(|call| call.id != id);
        match std::fs::remove_file(self.path(id)) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let _ = std::fs::remove_file(self.shared(id));
        self.change_index(|index| {
            index.rows.remove(&id);
            index.agents.remove(&id);
            index.named.remove(&id);
        })
    }

    /// A meeting that is deleted leaves its calls behind. They keep the meeting's title.
    pub fn leave_meeting(&mut self, meeting: u64) -> Result<()> {
        let ids: Vec<_> = self
            .index()?
            .rows
            .values()
            .filter(|row| row.meeting == Some(meeting))
            .map(|row| row.id)
            .collect();
        for id in ids {
            self.change(id, |call| {
                if let Some(meeting) = call.meeting.take() {
                    call.brief = [meeting.title, std::mem::take(&mut call.brief)]
                        .into_iter()
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n");
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    pub fn automatic_notes(&mut self) -> bool {
        self.index().is_ok_and(|index| index.automatic_notes)
    }

    pub fn set_automatic_notes(&mut self, on: bool) -> Result<()> {
        self.change_index(|index| index.automatic_notes = on)
    }

    /// The agents that work with a call, and when each was last sent it.
    pub fn agents(&mut self, id: u64) -> Result<Vec<CallAgent>> {
        Ok(self
            .index()?
            .agents
            .get(&id)
            .map(|agents| agents.list.clone())
            .unwrap_or_default())
    }

    /// One that is taken off no longer keeps when it was sent the call.
    pub fn set_agents(&mut self, id: u64, sessions: &[u64]) -> Result<()> {
        ensure!(self.index()?.rows.contains_key(&id), "{GONE}");
        let before = self.agents(id)?;
        let mut list: Vec<CallAgent> = Vec::new();
        for &session in sessions {
            if list.len() < MOST_AGENTS && !list.iter().any(|agent| agent.session == session) {
                list.push(CallAgent {
                    session,
                    sent_at: before
                        .iter()
                        .find(|agent| agent.session == session)
                        .and_then(|agent| agent.sent_at),
                });
            }
        }
        self.change_index(|index| {
            if list.is_empty() {
                index.agents.remove(&id);
            } else {
                index.agents.insert(
                    id,
                    Agents {
                        changed: now(),
                        list,
                    },
                );
            }
        })
    }

    pub fn sent_to(&mut self, id: u64, sessions: &[u64], at: i64) -> Result<()> {
        self.change_index(|index| {
            if let Some(agents) = index.agents.get_mut(&id) {
                agents.changed = at;
                for agent in &mut agents.list {
                    if sessions.contains(&agent.session) {
                        agent.sent_at = Some(at);
                    }
                }
            }
        })
    }

    fn shared(&self, id: u64) -> PathBuf {
        self.root.join("shared-calls").join(format!("{id}.md"))
    }

    /// Writes the plain file that an agent reads. Agents are ordinary programs and cannot open a sealed call.
    pub fn share(&mut self, id: u64) -> Result<PathBuf> {
        let call = self.get(id)?;
        let path = self.shared(id);
        let folder = path.parent().context("Missing folder")?;
        std::fs::create_dir_all(folder)?;
        private(folder)?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        std::io::Write::write_all(&mut file, export::for_agent(&call).as_bytes())?;
        file.persist(&path)?;
        Ok(path)
    }

    /// Removes the plain copies that agents were given two weeks ago or earlier.
    pub fn sweep(&self) {
        const KEPT: Duration = Duration::from_secs(14 * 24 * 3_600);
        let Ok(entries) = std::fs::read_dir(self.root.join("shared-calls")) else {
            return;
        };
        for entry in entries.flatten() {
            let old = entry
                .metadata()
                .and_then(|data| data.modified())
                .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > KEPT));
            if old {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// What a search needs, so that it can run while the host answers other windows.
    pub fn finder(&mut self) -> Result<Finder> {
        let rows = self.rows()?;
        Ok(Finder {
            live: self.running.as_ref().map(|running| running.call.clone()),
            sealer: if rows.is_empty() {
                None
            } else {
                Some(self.sealer(false)?.clone())
            },
            folder: self.folder(),
            rows,
        })
    }
}

#[cfg(unix)]
fn private(folder: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

/// The data folder belongs to the signed-in Windows user already.
#[cfg(not(unix))]
fn private(_: &Path) -> Result<()> {
    Ok(())
}

pub(crate) struct Finder {
    live: Option<Call>,
    sealer: Option<Sealer>,
    folder: PathBuf,
    rows: Vec<CallRow>,
}

impl Finder {
    /// The calls that have all of these words in one line, in the title or in the notes. The newest call comes first.
    pub fn find(self, query: &str) -> Vec<CallHit> {
        let words: Vec<_> = query
            .to_lowercase()
            .split_whitespace()
            .take(6)
            .map(str::to_owned)
            .collect();
        let mut hits = Vec::new();
        if words.is_empty() {
            return hits;
        }
        let has = |text: &str| {
            let text = text.to_lowercase();
            words.iter().all(|word| text.contains(word))
        };
        for row in self.rows.iter().take(SEARCHED) {
            let live = self.live.as_ref().filter(|call| call.id == row.id).cloned();
            let Some(call) = live.or_else(|| {
                let path = self.folder.join(format!("{}.sealed", row.id));
                let text = self
                    .sealer
                    .as_ref()?
                    .read(&path, &name(row.id), LARGEST)
                    .ok()??;
                serde_json::from_slice(&text).ok()
            }) else {
                continue;
            };
            let lines: Vec<_> = call
                .lines
                .iter()
                .filter(|line| has(&line.text))
                .take(3)
                .map(|line| CallHitLine {
                    at: line.at,
                    who: speech::label(line),
                    text: shortened(&line.text, 240),
                })
                .collect();
            if !lines.is_empty() || has(&call.title) || call.notes_text().is_some_and(has) {
                hits.push(CallHit {
                    call: call.id,
                    title: call.title,
                    started_at: call.started_at,
                    lines,
                });
            }
            if hits.len() == FOUND {
                break;
            }
        }
        hits
    }
}

fn shortened(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.into();
    }
    text.chars().take(limit - 1).chain(['…']).collect()
}
