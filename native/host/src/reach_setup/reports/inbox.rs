//! Derive the tab count and the read-only report from the same scoped,
//! bounded Inbox. A count never needs profile names or a copy of message text.
use super::shares;
use crate::workspace::Workspace;
use serde_json::{Value, json};
use std::path::Path;
use togle_session::{InboxItem, InboxTarget, InboxUpdateRef, ScheduledJob, Service, ServiceRows};

const MAX_SOURCES: usize = 40;
const MAX_UPDATES: usize = 40;
const PER_SOURCE: usize = 20;

struct Update<'a> {
    source: usize,
    reference: InboxUpdateRef,
    item: &'a InboxItem,
}

#[derive(Default)]
pub(super) struct Inbox<'a> {
    sources: Vec<(&'a ScheduledJob, &'a togle_session::ServiceReport)>,
    updates: Vec<Update<'a>>,
}

impl<'a> Inbox<'a> {
    pub(super) fn shared(workspace: &'a Workspace, folder: &Path) -> Self {
        let mut inbox = Self::default();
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
            inbox.sources.push((job, snapshot));
            for (index, item) in items.iter().take(PER_SOURCE).enumerate() {
                inbox.updates.push(Update {
                    source,
                    item,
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
        inbox.updates.sort_by_key(|row| {
            (
                row.item.handled,
                !row.item.urgent,
                std::cmp::Reverse(row.reference.checked_at),
            )
        });
        inbox.updates.truncate(MAX_UPDATES);
        inbox
    }

    pub(super) fn open(&self) -> usize {
        self.updates.iter().filter(|row| !row.item.handled).count()
    }

    pub(super) fn report(&self, mut report: Value, edit_epoch: Option<&str>) -> Value {
        let mut checks = Vec::new();
        let mut agents = Vec::new();
        let sources: Vec<_> = self
            .sources
            .iter()
            .map(|&(job, snapshot)| {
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
                    && let Some(status) = togle_session::group_reports::CheckStatus::from_job(
                        job,
                        label,
                        Some(snapshot),
                    )
                {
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
            });
            if let Some(grant) = edit_epoch {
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
        report
    }
}
