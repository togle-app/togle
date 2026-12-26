//! What people keep with a letter: whether someone opened it, until when it
//! waits, and a reply that nobody sent. Every device that may open the letter
//! shares it. A new report takes a mark over while the letter says the same.
use super::{Records, Workspace, inbox::CHANGED, letter_steps::Decided};
use crate::services::inbox_signature;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use togle_session::{
    InboxItem, InboxNote, InboxTarget, InboxUpdateRef, REPLY_LIMIT, ServiceReport, ServiceRows,
};

/// The letters of one connection with a mark. Only the ones in the latest
/// report are looked up.
const MAX_MARKS: usize = 5_000;
/// Replies that are empty again. One with words stays until someone sends it
/// or takes it away.
const MAX_EMPTY: usize = 120;
const YEAR: i64 = 366 * 86_400;

#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
pub(super) struct Notes {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    marks: BTreeMap<u64, Vec<Mark>>,
    /// The channel of a letter and its reply.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    replies: BTreeMap<String, Written>,
    /// The suggested tasks that someone added or dismissed, the oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) decided: Vec<Decided>,
}

#[derive(Clone, PartialEq, Deserialize, Serialize)]
struct Mark {
    thread: String,
    signature: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    seen: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    snoozed: Option<i64>,
}

/// An empty text stays as well, so that a device with an older one can't bring
/// it back.
#[derive(Clone, PartialEq, Deserialize, Serialize)]
struct Written {
    job: u64,
    text: String,
    version: u64,
    at: i64,
}

impl Notes {
    pub(super) fn changes(&self, before: &Self, change: &mut super::store::Change) -> Result<()> {
        change.map("inbox/notes/marks", &before.marks, &self.marks)?;
        change.map("inbox/notes/replies", &before.replies, &self.replies)?;
        change.whole("inbox/notes/decided", &before.decided, &self.decided)
    }

    pub(super) fn forget(&mut self, job: u64) {
        self.marks.remove(&job);
        self.replies.retain(|_, reply| reply.job != job);
        self.decided.retain(|one| !one.of(job));
    }

    /// Puts what someone marked into a new report.
    pub(super) fn carry(&mut self, job: u64, items: &mut [InboxItem]) -> Result<()> {
        let Some(marks) = self.marks.get_mut(&job) else {
            return Ok(());
        };
        for item in items {
            let place = |mark: &Mark| Some(&mark.thread) == item.thread.as_ref();
            let Some(at) = marks.iter().position(place) else {
                continue;
            };
            if marks[at].signature == inbox_signature(item)? {
                item.seen = marks[at].seen;
                item.snoozed = marks[at].snoozed;
            } else {
                marks.remove(at);
            }
        }
        Ok(())
    }

    /// Keeps the marks of a letter for the next report.
    pub(super) fn mark(&mut self, job: u64, item: &InboxItem) -> Result<()> {
        let Some(thread) = &item.thread else {
            return Ok(());
        };
        let marks = self.marks.entry(job).or_default();
        marks.retain(|mark| &mark.thread != thread);
        if item.seen || item.snoozed.is_some() {
            marks.push(Mark {
                thread: thread.clone(),
                signature: inbox_signature(item)?,
                seen: item.seen,
                snoozed: item.snoozed,
            });
            let excess = marks.len().saturating_sub(MAX_MARKS);
            marks.drain(..excess);
        }
        Ok(())
    }

    /// The reply that waits for someone to send it.
    pub(super) fn reply(&self, channel: &str) -> Option<&str> {
        let text = self.replies.get(channel).map(|reply| reply.text.as_str());
        text.filter(|text| !text.is_empty())
    }

    pub(super) fn move_reply(&mut self, from: &str, to: String) {
        if let Some(reply) = self.replies.remove(from) {
            self.replies.insert(to, reply);
        }
    }

    pub(super) fn note(&self, channel: &str) -> InboxNote {
        InboxNote {
            reply: self.reply(channel).unwrap_or_default().into(),
            version: self.replies.get(channel).map_or(0, |reply| reply.version),
            ..InboxNote::default()
        }
    }

    fn write(&mut self, channel: String, job: u64, text: String, at: i64) {
        // The time makes sure that a version never comes twice, also when an
        // old entry made room.
        let before = self.replies.get(&channel).map_or(0, |reply| reply.version);
        let version = (before + 1).max(at.unsigned_abs());
        let reply = Written {
            job,
            text,
            version,
            at,
        };
        self.replies.insert(channel.clone(), reply);
        let empty = |reply: &Written| reply.text.is_empty();
        let mut old: Vec<_> = self
            .replies
            .iter()
            .filter(|(key, reply)| **key != channel && empty(reply))
            .map(|(key, reply)| (reply.at, key.clone()))
            .collect();
        old.sort();
        for (_, key) in old.iter().take(old.len().saturating_sub(MAX_EMPTY)) {
            self.replies.remove(key);
        }
    }
}

/// The letter that a request names, while its report is still the newest.
fn letter(records: &mut Records, update: InboxUpdateRef) -> Result<&mut InboxItem> {
    let report = records.reports.get_mut(&update.job).context(CHANGED)?;
    ensure!(
        report.updated_at == update.checked_at && report.published_run == update.published_run,
        CHANGED
    );
    let ServiceRows::Inbox { items } = &mut report.rows else {
        anyhow::bail!(CHANGED);
    };
    items.get_mut(update.index).context(CHANGED)
}

impl Workspace {
    /// Moves a letter out of the way until this time, or brings it back. It
    /// can't be done and wait at the same time. Returns its new version.
    pub(crate) fn snooze_inbox(
        &mut self,
        update: InboxUpdateRef,
        until: Option<i64>,
        at: i64,
    ) -> Result<u64> {
        ensure!(
            until.is_none_or(|until| until > at && until <= at + YEAR),
            "Choose a time within the next year."
        );
        let mut records = self.records.clone();
        let item = letter(&mut records, update)?;
        if item.snoozed == until && !item.handled {
            return Ok(item.state_version);
        }
        ensure!(item.state_version == update.version, CHANGED);
        item.state_version = item.state_version.checked_add(1).context(CHANGED)?;
        item.snoozed = until;
        item.handled = false;
        let item = item.clone();
        super::services::unmark(&mut records, update.job, &item);
        records.inbox.notes.mark(update.job, &item)?;
        self.replace(records)?;
        Ok(item.state_version)
    }

    /// Someone opened a letter. That changes nothing that a review is about.
    pub(crate) fn see_inbox(&mut self, update: InboxUpdateRef) -> Result<()> {
        let mut records = self.records.clone();
        let item = letter(&mut records, update)?;
        if std::mem::replace(&mut item.seen, true) {
            return Ok(());
        }
        let item = item.clone();
        records.inbox.notes.mark(update.job, &item)?;
        self.replace(records)
    }

    /// Keeps a reply that nobody sent yet. The writer has to know the one that
    /// is there, so no device overwrites what another one wrote.
    pub(crate) fn write_inbox_reply(
        &mut self,
        target: InboxTarget,
        version: u64,
        text: String,
        at: i64,
    ) -> Result<()> {
        ensure!(target.update.is_some(), "Open a letter to write a reply.");
        ensure!(
            text.chars().count() <= REPLY_LIMIT && !text.contains('\0'),
            "Write a reply of up to 8,000 characters."
        );
        let channel = self.inbox_channel(target)?;
        let known = self.records.inbox.notes.note(&channel);
        if known.reply == text {
            return Ok(());
        }
        ensure!(
            known.version == version,
            "Someone changed this reply on another device."
        );
        let mut records = self.records.clone();
        let notes = &mut records.inbox.notes;
        notes.write(channel, target.job, text, at);
        self.replace(records)
    }

    /// A report as the windows of this computer show it, with the replies that
    /// wait and the tasks that someone made.
    pub(super) fn noted(&self, mut report: ServiceReport) -> ServiceReport {
        let notes = self.letter_notes(&report);
        if let ServiceRows::Inbox { items } = &mut report.rows {
            for (item, (reply, task)) in items.iter_mut().zip(notes) {
                item.reply = reply;
                item.task = task;
            }
        }
        report
    }
}

#[cfg(test)]
mod tests;
