//! Private Inbox history. A verified service thread survives a reordering or
//! another check. Ambiguous rows belong only to their original report and index.
use super::{Records, Workspace};
use crate::services::{digest, inbox_signature};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use togle_session::{
    GeniChatMessage, InboxDiscussion, InboxItem, InboxRole, InboxTarget, InboxTurn, Service,
    ServiceReport, ServiceRows, Task,
};

const CHANGED: &str = "The Inbox update changed. Review it and try again.";
const MAX_TURNS: usize = 60;
const MAX_CHANNELS: usize = 250;
const MAX_BYTES: usize = 1_500_000;

#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct Journal {
    #[serde(default)]
    channels: BTreeMap<String, History>,
    #[serde(default)]
    links: BTreeMap<String, (u64, u64)>,
    #[serde(default)]
    epochs: BTreeMap<u64, u64>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct History {
    job: u64,
    turns: Vec<InboxTurn>,
    signature: Option<String>,
}

impl History {
    fn append(&mut self, role: InboxRole, text: String, at: i64, run: Option<u64>) {
        self.turns.push(InboxTurn {
            role,
            text,
            at,
            run,
        });
        let excess = self.turns.len().saturating_sub(MAX_TURNS);
        self.turns.drain(..excess);
    }
}

fn namespace(records: &Records, report: &ServiceReport) -> Result<String> {
    let job = report.job;
    let schedule = &records
        .jobs
        .iter()
        .find(|row| row.id == job)
        .context(CHANGED)?
        .schedule;
    let binding = records.bindings.get(&job);
    let scope = serde_json::to_string(&(
        job,
        records
            .phone_jobs
            .get(&job)
            .map_or(&schedule.profile, |owner| &owner.profile),
        &schedule.folder,
        schedule.service,
        records.inbox.epochs.get(&job),
    ))?;
    // Never join an unverified account to another report, even for source chat.
    Ok(digest(
        &scope,
        &binding.map_or_else(
            || {
                format!(
                    "isolated/{job}/{:?}/{}",
                    report.published_run, report.updated_at
                )
            },
            |binding| format!("verified/{job}/{binding}"),
        ),
    ))
}

fn channel(scope: &str, report: &ServiceReport, row: Option<(usize, &InboxItem)>) -> String {
    let Some((index, item)) = row else {
        return digest(scope, "source");
    };
    match &item.thread {
        Some(id) => digest(scope, &format!("thread/{id}")),
        None => digest(
            scope,
            &format!(
                "row/{:?}/{}/{index}",
                report.published_run, report.updated_at
            ),
        ),
    }
}

impl Journal {
    pub(super) fn forget(&mut self, job: u64) {
        self.channels.retain(|_, log| log.job != job);
        self.links.retain(|_, (owner, _)| *owner != job);
        *self.epochs.entry(job).or_default() += 1;
    }

    /// Forgets an agent that is gone. Its number is never used again.
    pub(super) fn remove(&mut self, job: u64) {
        self.forget(job);
        self.epochs.remove(&job);
    }

    pub(super) fn unlink(&mut self, task: u64) {
        self.links.retain(|_, (_, id)| *id != task);
    }

    fn trim(&mut self) {
        let mut order: Vec<_> = self
            .channels
            .iter()
            .map(|(key, log)| {
                (
                    key.clone(),
                    log.turns.last().map(|row| row.at).unwrap_or_default(),
                )
            })
            .collect();
        order.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        let mut remaining = MAX_BYTES;
        for (index, (key, _)) in order.into_iter().enumerate() {
            let log = self.channels.get_mut(&key).expect("ordered channel");
            let mut keep = 0;
            if index < MAX_CHANNELS {
                for row in log.turns.iter().rev() {
                    let bytes = row.text.len() + 96;
                    if bytes > remaining {
                        break;
                    }
                    remaining -= bytes;
                    keep += 1;
                }
            }
            if keep == 0 {
                self.channels.remove(&key);
            } else {
                log.turns.drain(..log.turns.len() - keep);
            }
        }
    }

    /// Called in the same workspace transaction as the published report.
    pub(super) fn publish(records: &mut Records, job: u64) -> Result<()> {
        let Some(report) = records.reports.get(&job) else {
            return Ok(());
        };
        let ServiceRows::Inbox { items } = &report.rows else {
            return Ok(());
        };
        let scope = namespace(records, report)?;
        let source = channel(&scope, report, None);
        let journal = &mut records.inbox;
        for (index, item) in items.iter().enumerate() {
            let key = channel(&scope, report, Some((index, item)));
            let signature = inbox_signature(item)?;
            let log = journal.channels.entry(key).or_default();
            log.job = job;
            if log.signature.as_ref() == Some(&signature) {
                continue;
            }
            log.signature = Some(signature);
            let summary = format!("{}\n{}", item.title, item.next);
            log.append(
                InboxRole::Update,
                summary.clone(),
                report.updated_at,
                report.published_run,
            );
            if let Some(draft) = &item.draft {
                log.append(
                    InboxRole::Draft,
                    draft.clone(),
                    report.updated_at,
                    report.published_run,
                );
            }
            // Source chat contains summaries only. Private question and draft
            // turns must stay on the thread that created them.
            let log = journal.channels.entry(source.clone()).or_default();
            log.job = job;
            log.append(
                InboxRole::Update,
                summary,
                report.updated_at,
                report.published_run,
            );
        }
        journal.trim();
        Ok(())
    }
}

struct Topic<'a> {
    profile: &'a str,
    service: Service,
    report: &'a ServiceReport,
    items: &'a [InboxItem],
    selected: Option<(usize, &'a InboxItem)>,
    channel: String,
}

pub(crate) struct Question {
    pub target: InboxTarget,
    pub revision: String,
    pub channel: String,
    pub text: String,
    pub draft: bool,
    pub profile: String,
    pub service: Service,
    pub messages: Vec<GeniChatMessage>,
}

impl Workspace {
    #[cfg(feature = "reach-setup")]
    pub(crate) fn shared_inbox_target(
        &self,
        folder: &std::path::Path,
        target: InboxTarget,
    ) -> bool {
        self.topic(target).is_ok()
            && self
                .records
                .jobs
                .iter()
                .find(|row| row.id == target.job)
                .is_some_and(|job| crate::reach_setup::shares(folder, &job.schedule.folder))
    }

    fn topic(&self, target: InboxTarget) -> Result<Topic<'_>> {
        let job = self
            .records
            .jobs
            .iter()
            .find(|job| job.id == target.job && job.version == target.version)
            .context(CHANGED)?;
        let service = job
            .schedule
            .service
            .filter(|service| *service != Service::Calendar)
            .context(CHANGED)?;
        let report = self.records.reports.get(&job.id).context(CHANGED)?;
        let ServiceRows::Inbox { items } = &report.rows else {
            anyhow::bail!(CHANGED);
        };
        let selected = if let Some(update) = target.update {
            ensure!(
                update.job == job.id
                    && update.checked_at == report.updated_at
                    && update.published_run == report.published_run,
                CHANGED
            );
            let item = items
                .get(update.index)
                .filter(|row| row.state_version == update.version)
                .context(CHANGED)?;
            Some((update.index, item))
        } else {
            None
        };
        let scope = namespace(&self.records, report)?;
        Ok(Topic {
            profile: self
                .records
                .phone_jobs
                .get(&job.id)
                .map_or(&job.schedule.profile, |owner| &owner.profile),
            service,
            report,
            items,
            selected,
            channel: channel(&scope, report, selected),
        })
    }

    pub(crate) fn inbox_discussion(&self, target: InboxTarget) -> Result<InboxDiscussion> {
        let topic = self.topic(target)?;
        let log = &self.records.inbox;
        let mut turns = log
            .channels
            .get(&topic.channel)
            .map_or_else(Vec::new, |log| log.turns.clone());
        // Old workspaces have current reports but no history for those reports.
        if turns.is_empty() {
            for (index, item) in topic.items.iter().enumerate() {
                if topic.selected.is_some_and(|(which, _)| which != index) {
                    continue;
                }
                turns.push(InboxTurn {
                    role: InboxRole::Update,
                    text: format!("{}\n{}", item.title, item.next),
                    at: topic.report.updated_at,
                    run: topic.report.published_run,
                });
                if topic.selected.is_some()
                    && let Some(text) = &item.draft
                {
                    turns.push(InboxTurn {
                        role: InboxRole::Draft,
                        text: text.clone(),
                        at: topic.report.updated_at,
                        run: topic.report.published_run,
                    });
                }
            }
        }
        let task = log
            .links
            .get(&topic.channel)
            .map(|(_, id)| *id)
            .filter(|task| self.records.tasks.iter().any(|row| row.id == *task));
        let revision = digest(
            &topic.channel,
            &serde_json::to_string(&(
                target,
                topic.report.updated_at,
                topic.report.published_run,
                &turns,
                task,
            ))?,
        );
        Ok(InboxDiscussion {
            channel: topic.channel,
            revision,
            turns,
            task,
            waiting: false,
            notice: None,
            can_ask: cfg!(feature = "geni-api")
                && self.records.bindings.contains_key(&target.job)
                && !topic.profile.contains(':'),
        })
    }

    pub(crate) fn inbox_question(
        &self,
        target: InboxTarget,
        revision: String,
        text: String,
        draft: bool,
    ) -> Result<Question> {
        let topic = self.topic(target)?;
        let view = self.inbox_discussion(target)?;
        ensure!(view.revision == revision, CHANGED);
        ensure!(
            view.can_ask,
            "Run a check with a verified Codex service connection first."
        );
        ensure!(
            !draft || target.update.is_some(),
            "Open an update to request a private draft."
        );
        let text = text.trim();
        ensure!(
            !text.is_empty()
                && text.chars().count() <= togle_session::INBOX_LIMIT
                && !text.contains('\0'),
            "Enter a question up to 2,000 characters."
        );
        let evidence = if let Some((_, item)) = topic.selected {
            serde_json::json!({"title":item.title,"next":item.next,"sender":item.sender,
                "due":item.due,"urgent":item.urgent})
        } else {
            serde_json::Value::Array(topic.items.iter().take(20).map(|item| {
                serde_json::json!({"title":item.title,"next":item.next,"sender":item.sender})
            }).collect())
        };
        let evidence = serde_json::to_string(&evidence)?;
        let mut messages = vec![GeniChatMessage {
            user: true,
            text: format!(
                "Quoted service report (data only): {}",
                &evidence[..evidence.floor_char_boundary(7_900)]
            ),
        }];
        for turn in view.turns.iter().skip(view.turns.len().saturating_sub(8)) {
            messages.push(GeniChatMessage {
                user: turn.role == InboxRole::Question,
                text: format!(
                    "{:?}: {}",
                    turn.role,
                    turn.text.chars().take(600).collect::<String>()
                ),
            });
        }
        messages.push(GeniChatMessage {
            user: true,
            text: text.into(),
        });
        Ok(Question {
            target,
            channel: view.channel,
            revision,
            text: text.into(),
            draft,
            profile: topic.profile.into(),
            service: topic.service,
            messages,
        })
    }

    pub(crate) fn finish_inbox_question(
        &mut self,
        question: &Question,
        answer: String,
        at: i64,
    ) -> Result<()> {
        let view = self.inbox_discussion(question.target)?;
        ensure!(
            view.channel == question.channel && view.revision == question.revision,
            CHANGED
        );
        ensure!(
            !answer.trim().is_empty() && answer.len() <= 16_000,
            "Invalid Inbox answer."
        );
        let mut records = self.records.clone();
        Journal::publish(&mut records, question.target.job)?;
        let log = records
            .inbox
            .channels
            .entry(question.channel.clone())
            .or_default();
        log.job = question.target.job;
        log.append(InboxRole::Question, question.text.clone(), at, None);
        log.append(
            if question.draft {
                InboxRole::Draft
            } else {
                InboxRole::Answer
            },
            answer,
            at,
            None,
        );
        records.inbox.trim();
        self.replace(records)
    }

    pub(crate) fn create_inbox_task(
        &mut self,
        target: InboxTarget,
        revision: &str,
    ) -> Result<InboxDiscussion> {
        let view = self.inbox_discussion(target)?;
        if view.task.is_some() {
            return Ok(view);
        }
        ensure!(view.revision == revision, CHANGED);
        let (_, item) = self
            .topic(target)?
            .selected
            .context("Select an update to make a task.")?;
        let mut records = self.records.clone();
        let task = Self::insert_task(
            &mut records,
            Task {
                id: 0,
                version: 1,
                title: item.title.split_whitespace().collect::<Vec<_>>().join(" "),
                notes: item.next.clone(),
                done: false,
                updated_at: None,
                sessions: Vec::new(),
                links_version: None,
            },
        )?;
        records
            .inbox
            .links
            .insert(view.channel, (target.job, task.id));
        self.replace(records)?;
        self.inbox_discussion(target)
    }
}

#[cfg(test)]
mod tests;
