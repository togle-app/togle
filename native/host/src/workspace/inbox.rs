//! Private Inbox history. A verified service thread survives a reordering or
//! another check. Ambiguous rows belong only to their original report and index.
use super::{Records, Workspace, letters::Notes};
use crate::archive::{Archive, Row};
use crate::services::{digest, inbox_signature};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use togle_session::{
    GeniChatMessage, InboxDiscussion, InboxItem, InboxRole, InboxTarget, InboxTurn, Service,
    ServiceReport, ServiceRows, Task, TaskAccount,
};

pub(super) const CHANGED: &str = "The Inbox update changed. Review it and try again.";
/// So much of the latest history is part of the record. What was before is in
/// the archive.
const MAX_TURNS: usize = 60;
const MAX_CHANNELS: usize = 250;
const MAX_BYTES: usize = 1_500_000;
/// How many earlier turns one answer has.
const PAGE: usize = 60;
pub(crate) const PAGE_BYTES: usize = 512 * 1024;

#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct Journal {
    #[serde(default)]
    channels: BTreeMap<String, History>,
    #[serde(default)]
    links: BTreeMap<String, (u64, u64)>,
    #[serde(default)]
    epochs: BTreeMap<u64, u64>,
    #[serde(default)]
    pub(super) notes: Notes,
    /// Turns that leave the record with the next save, by their shelf.
    #[serde(skip)]
    left: Vec<(String, InboxTurn)>,
    /// Shelves that go away with the next save. A name can be the start of
    /// several.
    #[serde(skip)]
    gone: Vec<String>,
}

/// Where the earlier turns of a conversation are.
fn shelf(job: u64, channel: &str) -> String {
    format!("inbox/{job}/{channel}")
}

#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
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

impl Workspace {
    /// How often another agent took over each job. A job that moved to
    /// another folder or source counts too.
    #[cfg(feature = "geni-api")]
    pub(crate) fn assignments(&self) -> crate::geni::Assignments {
        let jobs = self.records.jobs.iter();
        crate::geni::Assignments(jobs.map(|job| (job.id, self.assignment(job.id))).collect())
    }

    pub(crate) fn assignment(&self, job: u64) -> u64 {
        let epochs = &self.records.inbox.epochs;
        epochs.get(&job).copied().unwrap_or_default()
    }
}

impl Journal {
    pub(super) fn changes(&self, before: &Self, change: &mut super::store::Change) -> Result<()> {
        change.map("inbox/channels", &before.channels, &self.channels)?;
        change.map("inbox/links", &before.links, &self.links)?;
        change.map("inbox/epochs", &before.epochs, &self.epochs)?;
        self.notes.changes(&before.notes, change)
    }

    pub(super) fn forget(&mut self, job: u64) {
        self.channels.retain(|_, log| log.job != job);
        self.gone.push(shelf(job, ""));
        self.links.retain(|_, (owner, _)| *owner != job);
        self.notes.forget(job);
        *self.epochs.entry(job).or_default() += 1;
    }

    /// A message and the task that someone made of it.
    pub(super) fn link(&mut self, channel: String, job: u64, task: u64) {
        self.links.insert(channel, (job, task));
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
                for row in log.turns.iter().rev().take(MAX_TURNS) {
                    let bytes = row.text.len() + 96;
                    if bytes > remaining {
                        break;
                    }
                    remaining -= bytes;
                    keep += 1;
                }
            }
            let shelf = shelf(log.job, &key);
            let left = log.turns.drain(..log.turns.len() - keep);
            self.left.extend(left.map(|turn| (shelf.clone(), turn)));
            if keep == 0 {
                self.channels.remove(&key);
            }
        }
    }

    /// Puts what leaves the record into the archive. The record is saved after
    /// that, so a turn can be there already.
    pub(super) fn move_left(&mut self, archive: &Archive) -> Result<()> {
        for start in std::mem::take(&mut self.gone) {
            self.left.retain(|(shelf, _)| !shelf.starts_with(&start));
            archive.forget_all(&start)?;
        }
        let mut shelves = BTreeMap::<String, Vec<InboxTurn>>::new();
        for (shelf, turn) in std::mem::take(&mut self.left) {
            shelves.entry(shelf).or_default().push(turn);
        }
        for (shelf, turns) in shelves {
            let known = archive.page(&shelf, None, turns.len(), usize::MAX)?;
            let mut place = known.first().map_or(0, |row| row.place);
            let mut rows = Vec::new();
            for turn in turns {
                let body = serde_json::to_vec(&turn)?;
                if known.iter().any(|row| row.body == body) {
                    continue;
                }
                place += 1;
                let id = place.to_string();
                rows.push((shelf.as_str(), Row { place, id, body }));
            }
            if !rows.is_empty() {
                archive.keep(rows)?;
            }
        }
        Ok(())
    }

    /// The unsent reply to a letter without an ID goes along to the next
    /// report, so nobody loses what they wrote. The same account has to have
    /// exactly one letter with these words before and now. The conversation
    /// stays behind, because it never moves by a guess.
    pub(super) fn take_replies_along(records: &mut Records, before: &ServiceReport) -> Result<()> {
        let Some(report) = records.reports.get(&before.job) else {
            return Ok(());
        };
        let scope = namespace(records, report)?;
        if namespace(records, before)? != scope {
            return Ok(());
        }
        let letters = |report: &ServiceReport| -> Result<BTreeMap<String, Option<String>>> {
            let mut letters = BTreeMap::new();
            if let ServiceRows::Inbox { items } = &report.rows {
                let rows = items.iter().enumerate();
                for (index, item) in rows.filter(|(_, item)| item.thread.is_none()) {
                    let key = channel(&scope, report, Some((index, item)));
                    letters
                        .entry(inbox_signature(item)?)
                        .and_modify(|one| *one = None)
                        .or_insert(Some(key));
                }
            }
            Ok(letters)
        };
        let mut now = letters(report)?;
        for (words, from) in letters(before)? {
            if let (Some(from), Some(Some(to))) = (from, now.remove(&words)) {
                records.inbox.notes.move_reply(&from, to);
            }
        }
        Ok(())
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

impl Topic<'_> {
    /// What an answer is about. Marks and tasks don't make it outdated.
    fn basis(&self, turns: &[InboxTurn]) -> Result<String> {
        let report = (self.report.updated_at, self.report.published_run);
        let said = serde_json::to_string(&(report, turns))?;
        Ok(digest(&self.channel, &said))
    }
}

pub(crate) struct Question {
    pub target: InboxTarget,
    pub basis: String,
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
        folder: &crate::reach_setup::SharedFolder,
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

    /// What a task made of this message starts with. None when it has one.
    pub(super) fn letter_for_task(&self, target: InboxTarget) -> Result<Option<LetterForTask>> {
        let view = self.inbox_discussion(target)?;
        if view.task.is_some() {
            return Ok(None);
        }
        let (_, item) = self
            .topic(target)?
            .selected
            .context("Select an update to make a task.")?;
        Ok(Some(LetterForTask {
            job: target.job,
            channel: view.channel,
            next: item.next.clone(),
            account: self.records.job_account(target.job),
        }))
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
        let task = self.linked_task(&topic.channel);
        let link = topic.selected.and_then(|(_, item)| item.link.clone());
        let note = log.notes.note(&topic.channel);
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
            earlier: self.has_earlier_turns(target.job, &topic.channel),
            channel: topic.channel,
            revision,
            turns,
            task,
            waiting: false,
            notice: None,
            note: Some(note),
            link,
            can_ask: cfg!(feature = "geni-api")
                && self.records.bindings.contains_key(&target.job)
                && !topic.profile.contains(':'),
        })
    }

    /// None without earlier turns. The first page has no name.
    fn has_earlier_turns(&self, job: u64, channel: &str) -> Option<String> {
        let rows = self.archive.page(&shelf(job, channel), None, 1, 0).ok()?;
        (!rows.is_empty()).then(String::new)
    }

    /// The same conversation with the turns before the ones that a view with
    /// this name has.
    pub(crate) fn earlier_inbox_turns(
        &self,
        target: InboxTarget,
        before: &str,
        bytes: usize,
    ) -> Result<InboxDiscussion> {
        let mut view = self.inbox_discussion(target)?;
        let shelf = shelf(target.job, &view.channel);
        let from = match before.parse::<i64>() {
            Ok(place) => Some((place, "")),
            Err(_) => None,
        };
        let mut rows = self.archive.page(&shelf, from, PAGE + 1, bytes)?;
        let more = rows.len() > PAGE || {
            let last = rows.last().map(|row| (row.place, ""));
            last.is_some() && !self.archive.page(&shelf, last, 1, 0)?.is_empty()
        };
        rows.truncate(PAGE);
        view.earlier = rows
            .last()
            .filter(|_| more)
            .map(|row| row.place.to_string());
        let turns = rows
            .iter()
            .rev()
            .map(|row| serde_json::from_slice(&row.body));
        view.turns = turns
            .collect::<Result<_, _>>()
            .context("Could not read older history.")?;
        Ok(view)
    }

    /// The task that someone made of a letter, while it exists.
    fn linked_task(&self, channel: &str) -> Option<u64> {
        let (_, id) = self.records.inbox.links.get(channel)?;
        let mut tasks = self.records.tasks.iter();
        tasks.any(|row| row.id == *id).then_some(*id)
    }

    pub(super) fn inbox_channel(&self, target: InboxTarget) -> Result<String> {
        Ok(self.topic(target)?.channel)
    }

    /// The unsent reply and the task of each letter in a report.
    pub(crate) fn letter_notes(
        &self,
        report: &ServiceReport,
    ) -> Vec<(Option<String>, Option<u64>)> {
        let ServiceRows::Inbox { items } = &report.rows else {
            return Vec::new();
        };
        let Ok(scope) = namespace(&self.records, report) else {
            return vec![(None, None); items.len()];
        };
        let notes = &self.records.inbox.notes;
        let note = |(index, item)| {
            let channel = channel(&scope, report, Some((index, item)));
            let reply = notes.reply(&channel).map(str::to_owned);
            (reply, self.linked_task(&channel))
        };
        items.iter().enumerate().map(note).collect()
    }

    /// What an answer about this would be about now.
    pub(crate) fn inbox_basis(&self, target: InboxTarget) -> Result<String> {
        let turns = self.inbox_discussion(target)?.turns;
        self.topic(target)?.basis(&turns)
    }

    /// The same letter after someone marked it or changed its agent.
    fn renewed(&self, mut target: InboxTarget) -> Result<InboxTarget> {
        let mut jobs = self.records.jobs.iter();
        let job = jobs.find(|job| job.id == target.job).context(CHANGED)?;
        target.version = job.version;
        if let Some(update) = &mut target.update {
            let report = self.records.reports.get(&target.job).context(CHANGED)?;
            let ServiceRows::Inbox { items } = &report.rows else {
                anyhow::bail!(CHANGED);
            };
            update.version = items.get(update.index).context(CHANGED)?.state_version;
        }
        Ok(target)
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
        // The reply in the box is not a turn, and a better one starts from it.
        if draft && let Some(reply) = self.records.inbox.notes.reply(&view.channel) {
            let reply = reply.chars().take(3_000).collect::<String>();
            messages.push(GeniChatMessage {
                user: true,
                text: format!("The reply in my box now. Keep what it says: {reply}"),
            });
        }
        messages.push(GeniChatMessage {
            user: true,
            text: text.into(),
        });
        Ok(Question {
            target,
            basis: topic.basis(&view.turns)?,
            channel: view.channel,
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
        let target = self.renewed(question.target)?;
        ensure!(
            self.inbox_channel(target)? == question.channel
                && self.inbox_basis(target)? == question.basis,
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

    /// Removes what people asked and what the agent answered. What came with
    /// the reports stays, and so do the unsent reply and the task.
    pub(crate) fn clear_inbox_discussion(
        &mut self,
        target: InboxTarget,
        revision: &str,
    ) -> Result<InboxDiscussion> {
        let view = self.inbox_discussion(target)?;
        ensure!(view.revision == revision, CHANGED);
        let mut records = self.records.clone();
        let stays = |turn: &InboxTurn| match turn.role {
            InboxRole::Update => true,
            InboxRole::Draft => turn.run.is_some(),
            InboxRole::Question | InboxRole::Answer => false,
        };
        if let Some(log) = records.inbox.channels.get_mut(&view.channel) {
            log.turns.retain(stays);
        }
        self.replace(records)?;
        self.archive
            .sift(&shelf(target.job, &view.channel), |row| {
                serde_json::from_slice(&row.body).is_ok_and(|turn| stays(&turn))
            })?;
        self.inbox_discussion(target)
    }

    /// Makes one task of a letter. A second request finds the first task.
    pub(crate) fn create_inbox_task(
        &mut self,
        target: InboxTarget,
        revision: &str,
        title: Option<&str>,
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
        let account = self.records.job_account(target.job);
        let mut records = self.records.clone();
        let title = title.unwrap_or(&item.title);
        let task = Self::insert_task(
            &mut records,
            Task {
                id: 0,
                version: 1,
                title: title.split_whitespace().collect::<Vec<_>>().join(" "),
                notes: item.next.clone(),
                done: false,
                updated_at: None,
                sessions: Vec::new(),
                links_version: None,
                account,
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

/// A message that becomes a task.
pub(super) struct LetterForTask {
    pub job: u64,
    pub channel: String,
    pub next: String,
    pub account: TaskAccount,
}

#[cfg(test)]
pub(crate) mod tests;
