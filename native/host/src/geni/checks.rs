//! Local To-do checks. Only references and the reviewed binding are saved.
//! The host resolves the text from Tasks again at every delivery.
use super::{
    Geni,
    account::{account, digest},
    new_context,
};
use anyhow::{Context, Result, ensure};
use chrono::{Days, TimeZone};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::LazyLock,
};
use togle_session::{
    Task,
    assistant::Identity,
    checks::{Batch, Frequency, Item, ItemRef, MAX_ITEMS},
};

#[cfg(test)]
mod tests;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Phone {
    pub device: String,
    pub grant: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Previous {
    pub task: ItemRef,
    pub session: u64,
    pub pid: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Queue {
    pub context: String,
    #[serde(default)]
    pub author: String,
    pub phone: Option<Phone>,
    pub folder: PathBuf,
    pub batch: Batch,
    pub previous: Option<Previous>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    format: u8,
    version: String,
    pub frequency: Frequency,
    pub next: Option<i64>,
    pub queue: Option<Queue>,
    pub note: String,
}

pub(crate) struct Store {
    path: PathBuf,
    pub assistant: Identity,
    pub context: String,
    pub plan: Plan,
}

impl Geni {
    pub(crate) fn checks_configured(&self) -> bool {
        self.root.join("geni-connection.json").is_file()
    }
    pub(crate) fn check_store(&self) -> Result<Store> {
        let (connection, _) = self.active()?;
        let owner = account(&self.root, &connection)?;
        let context = connection
            .context
            .context("Connect an account to review To-do checks.")?;
        let assistant = connection
            .assistant
            .context("Connect an assistant account first.")?;
        Store::open(&self.root, owner, context, assistant)
    }
}

impl Store {
    fn open(root: &Path, owner: String, context: String, assistant: Identity) -> Result<Self> {
        let path = root.join(format!("geni-checks-{owner}.json"));
        let plan = match File::open(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => Plan {
                format: 1,
                version: owner,
                frequency: Frequency::Hourly,
                next: None,
                queue: None,
                note: String::new(),
            },
            other => {
                let file = other?;
                ensure!(
                    file.metadata()?.len() <= 64 * 1024,
                    "The saved To-do checks are too large."
                );
                let plan: Plan = serde_json::from_reader(file)
                    .context("Could not read the saved To-do checks.")?;
                ensure!(
                    plan.format == 1
                        && !plan.version.is_empty()
                        && plan.note.len() <= 512
                        && plan.queue.as_ref().is_none_or(|queue| {
                            plan.frequency != Frequency::Off
                                && plan.next.is_some()
                                && queue.folder.is_absolute()
                                && !queue.batch.items.is_empty()
                                && queue.batch.items.len() < MAX_ITEMS
                                && queue.previous.is_some()
                                && queue.batch.worker.len() == 64
                                && queue.batch.items.iter().enumerate().all(|(i, item)| {
                                    item.stamp.len() == 64
                                        && !queue.batch.items[..i]
                                            .iter()
                                            .any(|prev| prev.task == item.task)
                                })
                        }),
                    "Invalid saved To-do checks."
                );
                plan
            }
        };
        Ok(Self {
            path,
            assistant,
            context,
            plan,
        })
    }

    pub(crate) fn at(&self, phone: Option<&Phone>) -> Result<String> {
        digest((&self.plan.version, &self.context, &self.assistant.at, phone))
    }

    pub(crate) fn due(&self, now: i64) -> bool {
        self.plan.frequency != Frequency::Off && self.plan.next.is_none_or(|due| due <= now)
    }

    pub(crate) fn schedule(&mut self, frequency: Frequency, now: i64) {
        self.plan.frequency = frequency;
        let zone = iana_time_zone::get_timezone()
            .ok()
            .and_then(|tz| tz.parse().ok())
            .unwrap_or(chrono_tz::UTC);
        self.plan.next = next(frequency, now, zone);
    }

    pub(crate) fn save(&mut self, note: &str, changed: bool) -> Result<()> {
        if changed {
            self.plan.version = new_context()?;
        }
        self.plan.note = note.into();
        let mut file =
            tempfile::NamedTempFile::new_in(self.path.parent().context("Missing data directory")?)?;
        serde_json::to_writer(file.as_file_mut(), &self.plan)?;
        file.as_file().sync_all()?;
        file.persist(&self.path)?;
        Ok(())
    }

    /// The persisted approval is gone *before* a new process or any input.
    /// Only a confirmed submission can put the remaining items back.
    pub(crate) fn claim(&mut self) -> Result<String> {
        self.plan.queue = None;
        self.save(
            "Check the linked agent before retrying. Delivery could not be confirmed.",
            true,
        )?;
        self.at(None)
    }
}

fn next(frequency: Frequency, now: i64, zone: Tz) -> Option<i64> {
    match frequency {
        Frequency::Off => None,
        Frequency::Hourly => now.checked_add(3600),
        Frequency::Daily => {
            let current = zone.timestamp_opt(now, 0).single()?;
            let local = current.naive_local().checked_add_days(Days::new(1))?;
            // Pick the first repeated time. During a spring gap, advance by
            // the gap just as adding one local calendar day does in Date.
            zone.from_local_datetime(&local)
                .earliest()
                .map(|date| date.timestamp())
                .or_else(|| now.checked_add(86400))
        }
    }
}

pub(crate) fn reference(task: &Task) -> Result<ItemRef> {
    Ok(ItemRef {
        task: task.id,
        stamp: digest(task)?,
    })
}

pub(crate) fn candidate(task: &Task) -> Option<Item> {
    static INBOX: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r"(?i)\b(?:inbox|mailbox|(?:company|work|urgent|unread|my|check|read|triage|process)\s+(?:e-?mails?|mail))\b"
    ).unwrap()
    });
    if task.done || !task.sessions.is_empty() {
        return None;
    }
    let text = task.agent_prompt();
    if text.trim().is_empty()
        || text.encode_utf16().count() > 1000
        || crate::cli::prompt::validate_reply(&text).is_err()
        || INBOX.is_match(&text)
        || crate::credentials::contains_secret(&text)
    {
        return None;
    }
    Some(Item {
        at: reference(task).ok()?,
        text,
    })
}

pub(crate) fn matched<'a>(tasks: &'a [Task], item: &ItemRef) -> Option<&'a Task> {
    tasks
        .iter()
        .find(|task| task.id == item.task && candidate(task).is_some_and(|row| row.at == *item))
}

pub(crate) fn fresh(tasks: &[Task], batch: &Batch) -> bool {
    batch
        .items
        .iter()
        .all(|item| matched(tasks, item).is_some())
}
