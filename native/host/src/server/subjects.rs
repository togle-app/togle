//! Subject classification is optional, scoped to one local AI connection,
//! and entirely separate from interactive CLI sessions.
use super::Host;
use crate::geni::{AskMode, ChatOptions, Turn};
use anyhow::{Result, ensure};
use request::{Projects, Task};
use std::collections::BTreeMap;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};
use togle_session::{AgentGroups, GeniChatMessage, Session};

mod apply;
mod request;
#[cfg(test)]
mod tests;

const SETTLE: Duration = Duration::from_secs(20);
const TIMEOUT: Duration = Duration::from_secs(80);

#[derive(Default)]
pub(super) struct Sorting {
    viewed: Option<Instant>,
    sampled: Option<Instant>,
    held: BTreeMap<String, Held>,
    pending: Option<Pending>,
}

struct Held {
    names: Vec<(u64, u64)>,
    since: Instant,
    retry: Option<Instant>,
    failures: u32,
}

struct Pending {
    turn: Turn,
    started: Instant,
    connection: String,
    group: String,
    selected: Vec<(u64, u64)>,
}

impl Sorting {
    /// A person has the sessions on the screen.
    pub fn viewed(&mut self) {
        self.viewed = Some(Instant::now());
    }

    /// Only then does the model sort them.
    pub fn in_view(&self) -> bool {
        self.viewed
            .is_some_and(|last| last.elapsed() < Duration::from_secs(12))
    }

    pub(super) fn clear(&mut self) {
        self.held.clear();
        self.pending = None;
    }

    fn next_group(&mut self, data: &Projects, now: Instant) -> Option<String> {
        self.held.retain(|key, _| data.contains_key(key));
        let mut next = None;
        for (group, rows) in data {
            let names = rows
                .iter()
                .filter(|r| r.waiting)
                .map(|r| (r.id, r.revision))
                .collect::<Vec<_>>();
            if rows.len() < 2 || names.is_empty() {
                self.held.remove(group);
                continue;
            }
            let held = self.held.entry(group.clone()).or_insert_with(|| Held {
                names: Vec::new(),
                since: now,
                retry: None,
                failures: 0,
            });
            if held.names != names {
                held.names = names;
                held.since = now;
            }
            if next.is_none()
                && now.saturating_duration_since(held.since) >= SETTLE
                && held.retry.is_none_or(|retry| retry <= now)
            {
                next = Some(group.clone());
            }
        }
        next
    }

    fn failed(&mut self, group: &str, now: Instant) {
        if let Some(held) = self.held.get_mut(group) {
            let seconds = (600u64 << held.failures.min(6)).min(6 * 3600);
            held.failures = held.failures.saturating_add(1);
            held.retry = Some(now + Duration::from_secs(seconds));
        }
    }
}

impl Host {
    pub(super) fn tick_subjects(&mut self) {
        let now = Instant::now();
        if self.sorting.pending.is_some() {
            self.collect_subjects(now);
            return;
        }
        if !self.sorting.in_view()
            || self
                .sorting
                .sampled
                .is_some_and(|last| last.elapsed() < Duration::from_secs(3))
            || self.geni.busy()
        {
            return;
        }
        self.sorting.sampled = Some(now);
        let Some(groups) = self.groups.read().ok().filter(|g| g.subjects.enabled) else {
            self.sorting.clear();
            return;
        };
        let Some(connection) = groups.subjects.connection.clone() else {
            return;
        };
        let groups = groups.clone();
        let data = self.subject_rows(&groups, &self.list_sessions());
        let Some(group) = self.sorting.next_group(&data, now) else {
            return;
        };
        let Some(input) = request::select(&data[&group]) else {
            return;
        };
        let turn = self.geni.begin_chat(
            vec![GeniChatMessage {
                user: true,
                text: input.prompt,
            }],
            AskMode::Subjects,
            Some(&connection),
            ChatOptions::default(),
            &mut self.profiles,
        );
        match turn {
            Ok(turn) => {
                self.sorting.pending = Some(Pending {
                    turn,
                    started: now,
                    connection,
                    group,
                    selected: input.selected,
                })
            }
            Err(_) => self.sorting.failed(&group, now),
        }
    }

    fn subject_rows(&self, groups: &AgentGroups, sessions: &[Session]) -> Projects {
        request::projects(groups, sessions, |id| self.cli.get(&id)?.opening_question())
    }

    fn collect_subjects(&mut self, now: Instant) {
        let Some(task) = self.sorting.pending.take() else {
            return;
        };
        if !self.groups.read().is_ok_and(|g| {
            g.subjects.enabled && g.subjects.connection.as_ref() == Some(&task.connection)
        }) {
            self.sorting.clear();
            return;
        }
        let result = match task.turn.answer.try_recv() {
            Err(TryRecvError::Empty) if task.started.elapsed() < TIMEOUT => {
                self.sorting.pending = Some(task);
                return;
            }
            Ok(Ok(answer)) if task.started.elapsed() < TIMEOUT && answer.screen.is_none() => {
                self.apply_subjects(&task, &answer.text)
            }
            _ => Err(anyhow::anyhow!("No subject labels returned.")),
        };
        if result.is_err() {
            self.sorting.failed(&task.group, now);
        } else {
            self.sorting.held.remove(&task.group);
        }
    }

    fn apply_subjects(&mut self, task: &Pending, text: &str) -> Result<()> {
        ensure!(
            self.geni.connection()?.context.as_ref() == Some(&task.connection),
            "The AI account changed."
        );
        let mut groups = self.groups.read()?.clone();
        let sessions = self.list_sessions();
        let data = self.subject_rows(&groups, &sessions);
        let Some(rows) = data.get(&task.group) else {
            return Ok(());
        };
        let Some(subset) = unchanged(rows, &task.selected) else {
            return Ok(());
        };
        let answer = crate::geni::subjects::parse(text, subset.len())?;
        apply::labels(&mut groups, &sessions, &task.group, &subset, answer)?;
        self.groups.save(groups)?;
        Ok(())
    }
}

fn unchanged<'a>(rows: &'a [Task], selected: &[(u64, u64)]) -> Option<Vec<&'a Task>> {
    selected
        .iter()
        .map(|&(id, revision)| rows.iter().find(|r| r.id == id && r.revision == revision))
        .collect()
}
