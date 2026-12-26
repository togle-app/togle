//! Conversations about one letter or event. Each has a book of its own, and
//! one list names them all. The main conversation reads none of them.
use super::{Geni, account::digest, history::Store, older::Older};
use crate::vault::{Record, Vault};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use togle_session::{
    GeniChatMessage,
    geni_history::{CHANGED, UNAVAILABLE, View},
    geni_threads::{Answer, Command, INVALID, LIMIT, NOTES, Note, Row, Topic},
};
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

/// The conversations of one part after the list.
const PART: usize = 200;
const PART_BYTES: usize = 256 * 1024;
/// How often another agent took over each job of this computer. Conversations
/// about what a job found belong to the agent that found it: the next one
/// starts with none, also when it had the job before.
#[derive(Clone, Default)]
pub(crate) struct Assignments(pub BTreeMap<u64, u64>);

/// The job that found an item, by the name that the window gives the item:
/// "21/…" for a letter and "agent/21/…" for an event. The items of other
/// computers and of calendars without an agent name no job.
fn job(id: &str) -> Option<(&str, &str)> {
    let (head, rest) = id.split_at(if id.starts_with("agent/") { 6 } else { 0 });
    let end = rest.find('/')?;
    let number = rest.as_bytes().first().is_some_and(u8::is_ascii_digit);
    number.then_some((&id[..head.len() + end], &rest[end..]))
}

impl Assignments {
    fn at(&self, name: &str) -> Option<u64> {
        let job = name.strip_prefix("agent/").unwrap_or(name).parse().ok()?;
        self.0.get(&job).copied()
    }

    /// The topic as this computer keeps it.
    pub(crate) fn keep(&self, mut topic: Topic) -> Topic {
        topic.id = self.kept(topic.id);
        topic
    }

    fn kept(&self, id: String) -> String {
        let kept = job(&id).and_then(|(name, rest)| {
            let times = self.at(name).filter(|times| *times > 0)?;
            Some(format!("{name}@{times}{rest}"))
        });
        kept.unwrap_or(id)
    }

    /// Gives the rows the names that the window knows, without what an earlier
    /// agent found.
    fn known(&self, rows: &mut Vec<Row>) {
        rows.retain_mut(|row| {
            let name = self.show(&row.topic.id);
            name.map(|name| row.topic.id = name).is_some()
        });
    }

    /// The name that the window knows a kept topic by. None when another
    /// agent has the job now, or when the job is gone.
    fn show(&self, kept: &str) -> Option<String> {
        let Some((name, rest)) = job(kept) else {
            return Some(kept.to_owned());
        };
        let (name, times) = match name.split_once('@') {
            Some((name, times)) => (name, times.parse().ok()?),
            None => (name, 0),
        };
        // Other names can start with a number too.
        let known = name.strip_prefix("agent/").unwrap_or(name);
        if known.parse::<u64>().is_err() {
            return Some(kept.to_owned());
        }
        (self.at(name)? == times).then(|| format!("{name}{rest}"))
    }
}

/// How much of a question the list shows.
const START: usize = 140;

/// The owner of the book about one item. The account is a part of it, so
/// another account never opens it.
pub(super) fn owner(account: &str, topic: &Topic) -> Result<String> {
    digest(("geni-thread-v1", account, &topic.id))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    owner: String,
    rows: Vec<Row>,
}

struct Shelf {
    vault: Vault,
    record: Record,
    list: List,
    /// The conversations that are not in the list any more.
    older: Older,
    /// Some of them that are in it again.
    back: Vec<String>,
}

impl Shelf {
    fn open(geni: &Geni, account: &str) -> Result<Self> {
        let owner = digest(("geni-threads-v1", account))?;
        let vault = Vault::new(&geni.root)?;
        let record = Record::GeniHistory(Sha256::digest(owner.as_bytes()));
        let saved = vault.read(record);
        let list = match saved.map_err(|_| anyhow::anyhow!(UNAVAILABLE))? {
            Some(saved) => {
                let list = serde_json::from_str::<List>(&saved);
                let list = list.map_err(|_| anyhow::anyhow!(UNAVAILABLE))?;
                ensure!(list.owner == owner, "{UNAVAILABLE}");
                list
            }
            None => List {
                owner,
                rows: Vec::new(),
            },
        };
        Ok(Self {
            vault,
            record,
            list,
            older: Older::new(&geni.root),
            back: Vec::new(),
        })
    }

    fn revision(&self, context: &str) -> Result<String> {
        digest(("geni-threads-v1", context, &self.list))
    }

    /// The conversation about this item, if it left the list.
    fn get(&self, id: &str) -> Result<Option<Row>> {
        self.older.get(&self.shelf(), &digest(id)?)
    }

    /// The row of this item. The newest one comes first.
    fn row(&mut self, topic: &Topic) -> &mut Row {
        let shelf = self.shelf();
        let rows = &mut self.list.rows;
        let place = rows.iter().position(|row| row.topic.id == topic.id);
        let older = || {
            let name = digest(&topic.id).ok()?;
            let row = self.older.get::<Row>(&shelf, &name).ok()??;
            Some((name, row))
        };
        let mut row = match place {
            Some(place) => rows.remove(place),
            None => match older() {
                Some((name, row)) => {
                    self.back.push(name);
                    row
                }
                None => Row {
                    topic: topic.clone(),
                    pinned: false,
                    at: 0,
                    turns: 0,
                    last: None,
                    notes: Vec::new(),
                },
            },
        };
        row.topic = topic.clone();
        rows.insert(0, row);
        &mut rows[0]
    }

    /// Takes the pin off what an earlier agent found, so it makes room first.
    fn unpin_past(&mut self, jobs: &Assignments) -> Result<()> {
        let rows = self.list.rows.iter_mut();
        let past = rows.filter(|row| row.pinned && jobs.show(&row.topic.id).is_none());
        if past.map(|row| row.pinned = false).count() > 0 {
            self.save()?;
        }
        Ok(())
    }

    /// Where the conversations are that left the list.
    fn shelf(&self) -> String {
        format!("threads/{}", self.list.owner)
    }

    fn save(&mut self) -> Result<()> {
        let rows = &mut self.list.rows;
        rows.sort_by_key(|row| std::cmp::Reverse(row.at));
        let mut old = Vec::new();
        while rows.len() > LIMIT {
            let spare = rows.iter().rposition(|row| !row.pinned);
            let gone = rows.remove(spare.unwrap_or(rows.len() - 1));
            old.push((digest(&gone.topic.id)?, gone));
        }
        let failed = |_| anyhow::anyhow!("Could not save this conversation.");
        let data = Zeroizing::new(serde_json::to_string(&self.list)?);
        let shelf = self.shelf();
        // The oldest one comes first, so the last one kept is the newest.
        let gone = old.iter().map(|(name, row)| (name.clone(), row));
        self.older.keep(&shelf, gone).map_err(failed)?;
        self.vault.save(self.record, &data).map_err(failed)?;
        for name in std::mem::take(&mut self.back) {
            if old.iter().all(|(gone, _)| *gone != name) {
                let _ = self.older.take(&shelf, &name);
            }
        }
        Ok(())
    }

    /// The next part of the conversations that left the list.
    fn after(&self, last: Option<&str>) -> Result<(Vec<Row>, bool)> {
        let last = last.map(digest).transpose()?;
        let page = self
            .older
            .page(&self.shelf(), last.as_deref(), PART, PART_BYTES);
        let (mut rows, more): (Vec<Row>, _) = page?;
        rows.retain(|row| {
            self.list
                .rows
                .iter()
                .all(|one| one.topic.id != row.topic.id)
        });
        Ok((rows, more))
    }
}

fn now() -> Result<u64> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    Ok(now.as_millis().try_into()?)
}

/// How a question starts, on one line.
fn start(question: &str) -> String {
    let line = question.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(START) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line,
    }
}

/// Tells the model what the last question is about. Nobody else reads it.
pub(super) fn name(messages: &mut [GeniChatMessage], about: &str) {
    if let Some(last) = messages.last_mut() {
        last.text = format!("{}\n\n{about}", last.text);
    }
}

/// The list names the conversation as soon as it has an answer.
pub(super) fn answered(
    geni: &Geni,
    account: &str,
    topic: &Topic,
    question: &str,
    turns: usize,
) -> Result<()> {
    let mut shelf = Shelf::open(geni, account)?;
    let row = shelf.row(topic);
    row.at = now()?;
    row.turns = turns;
    row.last = Some(start(question));
    shelf.save()
}

impl Geni {
    pub(crate) fn threads(
        &self,
        context: &str,
        command: Command,
        jobs: &Assignments,
    ) -> Result<Answer> {
        let active = self.connection()?;
        ensure!(active.context.as_deref() == Some(context), "{CHANGED}");
        let account = super::account::account(&self.root, &active)?;
        match command {
            Command::List { known } => self.shelf(context, &account, known, jobs),
            Command::Open { topic, known } => {
                let topic = jobs.keep(topic);
                ensure!(topic.valid(), "{INVALID}");
                let (store, _) = Store::open(self, context, Some(&topic))?;
                let at = store.revision(context)?;
                let changed = known.as_ref() != Some(&at);
                Ok(Answer::Turns {
                    view: store.view(at, changed),
                })
            }
            Command::Earlier { topic, before } => {
                let topic = jobs.keep(topic);
                ensure!(topic.valid(), "{INVALID}");
                let (store, _) = Store::open(self, context, Some(&topic))?;
                let view = store.earlier(store.revision(context)?, &before)?;
                Ok(Answer::Turns { view })
            }
            Command::Older { after } => {
                let mut shelf = Shelf::open(self, &account)?;
                let mut last = after.map(|id| jobs.kept(id));
                // A part can hold only what an earlier agent found. The window
                // goes on after the last row that it got, so it gets one.
                let (rows, more) = loop {
                    let (mut rows, more) = shelf.after(last.as_deref())?;
                    last = rows.last().map(|row| row.topic.id.clone());
                    jobs.known(&mut rows);
                    if !rows.is_empty() || !more || last.is_none() {
                        break (rows, more);
                    }
                };
                // Use the very same visible list as Command::List for the revision.
                // Leave storage names intact until after the page has been read.
                jobs.known(&mut shelf.list.rows);
                Ok(Answer::List {
                    at: shelf.revision(context)?,
                    rows: Some(rows),
                    older: more.into(),
                    finds: true,
                })
            }
            Command::Find { id } => {
                let shelf = Shelf::open(self, &account)?;
                let kept = jobs.kept(id);
                let listed = shelf.list.rows.iter().find(|row| row.topic.id == kept);
                let mut rows = match listed {
                    Some(row) => vec![row.clone()],
                    None => shelf.get(&kept)?.into_iter().collect(),
                };
                jobs.known(&mut rows);
                Ok(Answer::List {
                    at: shelf.revision(context)?,
                    rows: Some(rows),
                    older: 0,
                    finds: true,
                })
            }
            Command::Pin { topic, pinned } => {
                let topic = jobs.keep(topic);
                ensure!(topic.valid(), "{INVALID}");
                let mut shelf = Shelf::open(self, &account)?;
                let row = shelf.row(&topic);
                row.pinned = pinned;
                if row.at == 0 {
                    row.at = now()?;
                }
                let empty = !pinned && row.turns == 0 && row.notes.is_empty();
                if empty {
                    // Nothing is left to show.
                    shelf.list.rows.remove(0);
                }
                shelf.save()?;
                self.shelf(context, &account, None, jobs)
            }
            Command::Note { topic, text } => {
                let topic = jobs.keep(topic);
                let text = start(&text);
                ensure!(topic.valid() && !text.is_empty(), "{INVALID}");
                let mut shelf = Shelf::open(self, &account)?;
                let row = shelf.row(&topic);
                row.at = now()?;
                if row.notes.last().is_none_or(|last| last.text != text) {
                    row.notes.push(Note { at: row.at, text });
                }
                let extra = row.notes.len().saturating_sub(NOTES);
                row.notes.drain(..extra);
                shelf.save()?;
                self.shelf(context, &account, None, jobs)
            }
            Command::Clear { topic, at } => {
                let topic = jobs.keep(topic);
                ensure!(topic.valid(), "{INVALID}");
                let (mut store, _) = Store::open(self, context, Some(&topic))?;
                ensure!(store.revision(context)? == at, "{CHANGED}");
                store.clear()?;
                let mut shelf = Shelf::open(self, &account)?;
                let row = shelf.row(&topic);
                row.turns = 0;
                row.last = None;
                if !row.pinned && row.notes.is_empty() {
                    shelf.list.rows.remove(0);
                }
                shelf.save()?;
                Ok(Answer::Turns {
                    view: View {
                        at: store.revision(context)?,
                        turns: Some(Vec::new()),
                        earlier: false,
                    },
                })
            }
        }
    }

    /// The conversations that a window can open, by the names that it knows.
    fn shelf(
        &self,
        context: &str,
        account: &str,
        known: Option<String>,
        jobs: &Assignments,
    ) -> Result<Answer> {
        let mut shelf = Shelf::open(self, account)?;
        shelf.unpin_past(jobs)?;
        jobs.known(&mut shelf.list.rows);
        let at = shelf.revision(context)?;
        let changed = known.as_ref() != Some(&at);
        Ok(Answer::List {
            at,
            older: shelf.older.count(&shelf.shelf()),
            rows: changed.then_some(shelf.list.rows),
            finds: true,
        })
    }
}
