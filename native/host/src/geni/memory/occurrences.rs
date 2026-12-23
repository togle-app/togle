//! A bounded, newest-first list for habits derived from completed turns.
//! It stores no query, answer, argument or expanded instruction.
use super::learning::{MAX_SAMPLES, WINDOW};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Seen {
    pub turn: String,
    pub at: u64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Occurrences(Vec<Seen>);

impl Occurrences {
    pub fn valid(&self) -> bool {
        let mut ids = BTreeSet::new();
        !self.0.is_empty()
            && self.len() <= MAX_SAMPLES
            && self.0.windows(2).all(|s| s[0].at >= s[1].at)
            && self
                .0
                .iter()
                .all(|s| super::valid_id(&s.turn) && ids.insert(&s.turn))
    }

    pub fn prune(&mut self, now: u64) -> bool {
        self.0.retain(|s| now.saturating_sub(s.at) < WINDOW);
        !self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn latest(&self) -> u64 {
        self.0.first().map_or(0, |s| s.at)
    }
    pub fn contains(&self, turn: &str) -> bool {
        self.0.iter().any(|s| s.turn == turn)
    }
    pub fn iter(&self) -> impl Iterator<Item = &Seen> {
        self.0.iter()
    }

    pub fn join(&mut self, later: &Self) {
        for seen in later.iter() {
            self.add(&seen.turn, seen.at);
        }
    }

    pub fn add(&mut self, turn: &str, at: u64) {
        if self.contains(turn) {
            return;
        }
        self.0.push(Seen {
            turn: turn.into(),
            at,
        });
        self.0.sort_by_key(|s| std::cmp::Reverse(s.at));
        self.0.truncate(MAX_SAMPLES);
    }
}
