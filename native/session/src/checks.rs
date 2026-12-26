//! The host sends only reviewable text and opaque revisions. A client may
//! choose existing items but cannot supply instructions or a worker command.
use serde::{Deserialize, Serialize};

pub const MAX_ITEMS: usize = 12;
/// The share of a plan that work which starts by itself always leaves.
pub const RESERVE: u16 = crate::geni_manage::RESERVE as u16;
/// The smallest share that can be chosen.
pub const LEAST_RESERVE: u16 = crate::geni_manage::RESERVES[0] as u16;
pub const CHANGED: &str = "Automatic tasks changed. Refresh before saving.";
pub const TASK_CHANGED: &str = "A selected task changed. Review the list again.";
pub const ALLOWANCE: &str =
    "Queued work needs a confirmed sign-in and a recent subscription allowance above reserve.";

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frequency {
    #[default]
    Hourly,
    Daily,
    Off,
}

impl Frequency {
    pub const ALL: [Self; 3] = [Self::Hourly, Self::Daily, Self::Off];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hourly => "Hourly",
            Self::Daily => "Daily",
            Self::Off => "Off",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemRef {
    pub task: u64,
    pub stamp: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub at: ItemRef,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Worker {
    pub key: String,
    pub name: String,
    /// The share of its plan that is left, in percent. None while it is not
    /// known, or for a device that may not see the usage of the computer.
    pub remaining: Option<u16>,
    /// Work can start by itself: its sign-in is confirmed and more than the
    /// reserve is left.
    pub automatic: bool,
}

impl Worker {
    /// The computer says that work can start, and not how much is left.
    pub fn usage_private(&self) -> bool {
        self.automatic && self.remaining.is_none()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub worker: String,
    pub items: Vec<ItemRef>,
}

impl Batch {
    pub fn validate(&self, frequency: Frequency, worker: &Worker) -> Result<(), &'static str> {
        if self.items.is_empty()
            || self.items.len() > MAX_ITEMS
            || self
                .items
                .iter()
                .enumerate()
                .any(|(i, item)| self.items[..i].iter().any(|other| other.task == item.task))
        {
            return Err("Choose between one and twelve different tasks.");
        }
        // The computer compares the rest of the plan with the reserve that was chosen there.
        if self.worker != worker.key || worker.remaining == Some(0) {
            return Err("Choose an available agent with a working folder.");
        }
        if self.items.len() > 1 {
            if frequency == Frequency::Off {
                return Err("Choose a check interval for queued work.");
            }
            if !worker.automatic {
                return Err(ALLOWANCE);
            }
        }
        Ok(())
    }
}

/// A page belongs to one exact list, project, grant and schedule revision.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub index: u16,
    pub stamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum CheckCommand {
    Open,
    More {
        page: Page,
    },
    Save {
        at: String,
        frequency: Frequency,
        batch: Option<Batch>,
    },
    /// Geni starts the eligible tasks one at a time, each next one after the
    /// reply to the one before.
    /// Takes the Work tasks, or only the named task in its own account.
    Work {
        /// Only this task.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<u64>,
    },
    /// As `Work`, for the Personal tasks.
    WorkPersonal,
    /// No further task starts for this request. The running one goes on.
    StopWork {
        request: String,
    },
    /// How the last request stands, without reading agents and tasks again.
    Progress,
}

/// What became of the last request to work through the to-dos.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Automatic {
    pub request: String,
    /// The task that started last.
    pub last: u64,
    pub started: u16,
    /// Eligible tasks beyond the limit of one request.
    pub extra: u16,
    /// Some tasks still wait for their turn.
    pub more: bool,
    /// Why no further task starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub stopped: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckView {
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    pub frequency: Frequency,
    pub next: Option<i64>,
    pub note: String,
    pub open: usize,
    pub queued: Vec<u64>,
    pub starting: bool,
    pub items: Vec<Item>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more: Option<Page>,
    pub folder: Option<String>,
    pub workers: Vec<Worker>,
    pub reading_usage: bool,
    pub meeting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automatic: Option<Automatic>,
}

impl CheckView {
    /// What a device sees that may not see the usage of the computer.
    pub fn without_usage(mut self) -> Self {
        for worker in &mut self.workers {
            worker.remaining = None;
        }
        self
    }
}

impl crate::Task {
    /// User-authored work for Quick Task or an attributed assistant handoff.
    pub fn agent_prompt(&self) -> String {
        if self.notes.trim().is_empty() {
            self.title.clone()
        } else {
            format!(
                "{}\n\n{}",
                self.title,
                self.notes.replace("\r\n", "\n").replace('\r', "\n")
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_deliberate_distinct_choices_can_be_queued() {
        let mut worker = Worker {
            key: "a".into(),
            name: "A".into(),
            remaining: None,
            automatic: false,
        };
        let mut batch = Batch {
            worker: "a".into(),
            items: vec![],
        };
        assert!(batch.validate(Frequency::Hourly, &worker).is_err());
        batch.items.push(ItemRef {
            task: 1,
            stamp: "v1".into(),
        });
        assert!(batch.validate(Frequency::Off, &worker).is_ok());
        batch.items.push(ItemRef {
            task: 2,
            stamp: "v2".into(),
        });
        assert_eq!(batch.validate(Frequency::Daily, &worker), Err(ALLOWANCE));
        worker.automatic = true;
        worker.remaining = Some(0);
        assert!(batch.validate(Frequency::Daily, &worker).is_err());
        worker.remaining = Some(LEAST_RESERVE + 1);
        assert!(batch.validate(Frequency::Off, &worker).is_err());
        assert!(batch.validate(Frequency::Hourly, &worker).is_ok());
        batch.items[1].task = 1;
        assert!(batch.validate(Frequency::Daily, &worker).is_err());
        batch.items = (0..=MAX_ITEMS)
            .map(|id| ItemRef {
                task: id as u64,
                stamp: "s".into(),
            })
            .collect();
        assert!(batch.validate(Frequency::Hourly, &worker).is_err());
        batch.items.remove(0);
        assert!(batch.validate(Frequency::Hourly, &worker).is_ok());
        batch.worker = "b".into();
        assert!(batch.validate(Frequency::Hourly, &worker).is_err());
    }
}
