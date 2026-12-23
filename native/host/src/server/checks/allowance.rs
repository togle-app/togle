//! Local activity is enough for a recent subscription reading. A reviewed
//! service or an approved job can refresh a stale reading on an idle host.
use crate::codex::{Allowance, AllowanceRead, Profiles};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const FRESH: Duration = Duration::from_secs(240);
const BACKOFF: Duration = Duration::from_secs(45);
const PARALLEL: usize = 2;

#[derive(Default)]
pub(super) struct Cache {
    entries: BTreeMap<String, Entry>,
}
struct Entry {
    started: Instant,
    reading: Option<AllowanceRead>,
    answer: Option<Allowance>,
}

impl Entry {
    fn current(&self, at: Instant, now: u64) -> bool {
        if self.reading.is_some() {
            return true;
        }
        let age = at.saturating_duration_since(self.started);
        match self.answer {
            Some(report) => age < FRESH && report.expires > now,
            None => age < BACKOFF,
        }
    }
}

pub(super) enum Status {
    Waiting,
    Available,
    Remaining(u16),
    Unknown,
}
impl Cache {
    fn collect(&mut self, profiles: &mut Profiles, at: Instant, now: u64) {
        self.entries.retain(|_, entry| {
            if let Some(reading) = &mut entry.reading
                && let Some(result) = reading.poll(profiles)
            {
                entry.reading = None;
                entry.answer = result;
            }
            entry.current(at, now)
        });
    }
    pub(super) fn get(
        &mut self,
        profiles: &mut Profiles,
        id: &str,
        key: String,
        now: i64,
        start: bool,
    ) -> Status {
        let at = Instant::now();
        self.collect(profiles, at, now.max(0) as u64);
        if let Some(entry) = self.entries.get(&key) {
            return if entry.reading.is_some() {
                Status::Waiting
            } else if let Some(answer) = entry.answer {
                Status::Remaining(answer.remaining)
            } else {
                Status::Unknown
            };
        }
        if self.entries.len() >= 128 {
            return Status::Unknown;
        }
        if !start {
            return Status::Available;
        }
        if self
            .entries
            .values()
            .filter(|e| e.reading.is_some())
            .count()
            >= PARALLEL
        {
            return Status::Waiting;
        }
        let reading = profiles.read_allowance(id).ok();
        let pending = reading.is_some();
        self.entries.insert(
            key,
            Entry {
                started: at,
                reading,
                answer: None,
            },
        );
        if pending {
            Status::Waiting
        } else {
            Status::Unknown
        }
    }
}

impl super::Host {
    pub(in crate::server) fn finish_allowance_reads(&mut self, now: i64) {
        self.checks
            .allowance
            .collect(&mut self.profiles, Instant::now(), now.max(0) as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn evidence_expires_at_the_first_reset_and_failures_do_not_spin() {
        let now = Instant::now();
        let entry = Entry {
            started: now,
            reading: None,
            answer: Some(Allowance {
                remaining: 44,
                expires: 123,
            }),
        };
        assert!(entry.current(now, 122));
        assert!(!entry.current(now, 123));
        assert!(!entry.current(now + FRESH, 122));
        let failed = Entry {
            answer: None,
            ..entry
        };
        assert!(failed.current(now, 150));
        assert!(!failed.current(now + BACKOFF, 150));
    }
}
