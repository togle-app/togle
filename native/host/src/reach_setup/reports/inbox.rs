//! Derive the tab count and the read-only report from the same scoped,
//! bounded Inbox. A count never needs profile names or a copy of message text.
use super::shares;
use crate::workspace::Workspace;
use serde_json::{Value, json};
use togle_session::{InboxItem, InboxTarget, InboxUpdateRef, ScheduledJob, Service, ServiceRows};

const MAX_SOURCES: usize = 40;
const MAX_UPDATES: usize = 40;
const PER_SOURCE: usize = 20;

struct Source<'a> {
    job: &'a ScheduledJob,
    snapshot: &'a togle_session::ServiceReport,
    assignment: u64,
}

struct Update<'a> {
    source: usize,
    reference: InboxUpdateRef,
    item: &'a InboxItem,
    /// The reply that nobody sent. Only a device that may open the letter
    /// sees how it starts.
    reply: Option<String>,
    /// It has a task here already.
    added: bool,
}

#[derive(Default)]
pub(super) struct Inbox<'a> {
    sources: Vec<Source<'a>>,
    updates: Vec<Update<'a>>,
    now: i64,
}

/// Words of a letter for one line on another device.
fn line(text: &str, limit: usize) -> String {
    let text = super::redacted(text, limit);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl<'a> Inbox<'a> {
    pub(super) fn shared(
        workspace: &'a Workspace,
        folder: &crate::reach_setup::SharedFolder,
    ) -> Self {
        let mut inbox = Self {
            now: crate::workspace::now(),
            ..Self::default()
        };
        for (job, snapshot) in workspace.service_snapshots() {
            let ServiceRows::Inbox { items } = &snapshot.rows else {
                continue;
            };
            if !job.schedule.service.is_some_and(Service::is_inbox)
                || !shares(folder, &job.schedule.folder)
            {
                continue;
            }
            let source = inbox.sources.len();
            inbox.sources.push(Source {
                job,
                snapshot,
                assignment: workspace.assignment(job.id),
            });
            let mut notes = workspace.letter_notes(snapshot).into_iter();
            for (index, item) in items.iter().take(PER_SOURCE).enumerate() {
                let (reply, task) = notes.next().unwrap_or_default();
                inbox.updates.push(Update {
                    source,
                    item,
                    reply,
                    added: task.is_some(),
                    reference: InboxUpdateRef {
                        job: job.id,
                        checked_at: snapshot.updated_at,
                        published_run: snapshot.published_run,
                        index,
                        version: item.state_version,
                    },
                });
            }
        }
        let now = inbox.now;
        inbox.updates.sort_by_key(|row| {
            (
                !row.item.is_open(now),
                !row.item.urgent,
                std::cmp::Reverse(row.reference.checked_at),
            )
        });
        inbox.updates.truncate(MAX_UPDATES);
        inbox
    }

    pub(super) fn open(&self) -> usize {
        let open = |row: &&Update<'_>| row.item.is_open(self.now);
        self.updates.iter().filter(open).count()
    }

    pub(super) fn report(
        &self,
        workspace: &Workspace,
        mut report: Value,
        edit_epoch: Option<&str>,
        meetings: bool,
    ) -> Value {
        let mut checks = Vec::new();
        let mut agents = Vec::new();
        let sources: Vec<_> = self
            .sources
            .iter()
            .map(|one| {
                let job = one.job;
                let source = super::service_source(job);
                // Don't reveal the name of a private profile when a read-only
                // device has no item or agent on which to see that name.
                let label = if edit_epoch.is_some()
                    || self.updates.iter().any(|u| u.reference.job == job.id)
                {
                    source.clone()
                } else {
                    job.schedule.service.map_or("Inbox", |s| s.label()).into()
                };
                if checks.len() < MAX_SOURCES
                    && let Some(mut status) = workspace.check_status(job, label, one.snapshot)
                {
                    status.assignment = one.assignment;
                    checks.push(status);
                }
                let target = InboxTarget {
                    job: job.id,
                    version: job.version,
                    update: None,
                };
                if let Some(grant) = edit_epoch
                    && agents.len() < MAX_SOURCES
                {
                    agents.push(json!({"source":source,"access":{"target":target,"grant":grant}}));
                }
                (source, target)
            })
            .collect();
        let mut rows = Vec::new();
        for update in &self.updates {
            let (source, target) = &sources[update.source];
            let item = update.item;
            let mut row = json!({
                "title": super::redacted(&item.title, 200), "source": source, "checked_at":update.reference.checked_at,
                "next": super::redacted(&item.next, 360), "urgent": item.urgent, "handled": item.handled,
                "seen": item.seen, "snoozed": item.snoozed, "received": item.received,
            });
            for (name, text) in [
                ("sender", &item.sender),
                ("channel", &item.channel),
                ("due", &item.due),
            ] {
                if let Some(text) = text {
                    row[name] = json!(line(text, 240));
                }
            }
            if let Some(thread) = &item.thread {
                row["id"] = json!(thread);
            }
            if update.added {
                row["added"] = json!(true);
            }
            if let Some(meeting) = &item.meeting {
                if meetings {
                    row["meeting"] = json!(meeting);
                } else if edit_epoch.is_some() {
                    // The letter asks for a meeting. What it asks for needs
                    // the permission for the calendar.
                    row["meeting"] = json!({"id": meeting.id});
                }
            }
            if let Some(grant) = edit_epoch {
                if let Some(reply) = &update.reply {
                    row["reply"] = json!(line(reply, 240));
                }
                let target = InboxTarget {
                    update: Some(update.reference),
                    ..*target
                };
                row["access"] = json!({"grant":grant,"target":target});
            }
            rows.push(row);
        }
        if !checks.is_empty() {
            report["checks"] = json!(checks);
        }
        if !agents.is_empty() {
            report["agents"] = json!(agents);
        }
        report["items"] = Value::Array(rows);
        report["notes"] = json!(true);
        report
    }
}
