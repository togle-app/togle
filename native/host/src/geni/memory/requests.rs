//! Only the saved conversation contains question text. Learned patterns hold
//! fingerprints and IDs, and cannot reconstruct a draft without that chat.
use super::{CHANGED, Geni, Habit, Result, Store, digest, new_context, normalize};
use anyhow::{Context, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::LazyLock,
};
use togle_session::{
    GeniConnection,
    geni_history::Entry,
    skills::{SkillDraft, skill_key},
};

use super::occurrences::Occurrences;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    pub id: String,
    pub muted: bool,
    fingerprint: String,
    template: bool,
    samples: Occurrences,
}

impl Request {
    pub fn valid(&self) -> bool {
        self.fingerprint.len() == 64
            && self.fingerprint.bytes().all(|b| b.is_ascii_hexdigit())
            && self.samples.valid()
    }
    pub fn prune(&mut self, now: u64) -> bool {
        self.samples.prune(now)
    }
    pub fn latest(&self) -> u64 {
        self.samples.latest()
    }
    pub fn len(&self) -> usize {
        self.samples.len()
    }
    pub fn same(&self, other: &Self) -> bool {
        self.fingerprint == other.fingerprint && self.template == other.template
    }
    pub fn join(&mut self, later: Self) {
        self.muted |= later.muted;
        self.samples.join(&later.samples);
    }

    fn resolve(
        &self,
        history: &BTreeMap<&str, &Entry>,
        zone: chrono_tz::Tz,
        active: bool,
    ) -> Option<(Habit, Option<SkillDraft>)> {
        let mut days = BTreeSet::new();
        let mut values = BTreeSet::new();
        let mut first = None;
        let mut count = 0;
        for sample in self.samples.iter() {
            let Some(turn) = history.get(sample.turn.as_str()) else {
                continue;
            };
            if turn.at != sample.at {
                continue;
            }
            let Some(candidate) = Candidate::parse(&turn.question) else {
                continue;
            };
            if candidate.fingerprint != self.fingerprint
                || candidate.value.is_some() != self.template
            {
                continue;
            }
            if let Some(value) = candidate.value {
                values.insert(value);
            }
            let day = chrono::DateTime::from_timestamp_millis(i64::try_from(sample.at).ok()?)?
                .with_timezone(&zone)
                .date_naive();
            days.insert(day);
            first.get_or_insert((sample.at, candidate.instructions));
            count += 1;
        }
        let (at, instructions) = first?;
        if count < 2 || (self.template && values.len() < 2) {
            return None;
        }
        let name = title(&instructions, self.template);
        let ready = count >= 3 && days.len() >= 2;
        let detail = if self.template {
            format!(
                "{} · Choose a name each time.",
                instructions.replace("{input}", "…")
            )
        } else {
            name.clone()
        };
        let habit = Habit {
            id: self.id.clone(),
            count,
            at,
            muted: self.muted,
            title: if ready {
                "Make this a skill?"
            } else {
                "Repeated request"
            }
            .into(),
            detail,
        };
        let draft = (active && !self.muted && ready).then(|| SkillDraft {
            key: skill_key(&name),
            name,
            instructions,
        });
        Some((habit, draft))
    }
}

pub(in crate::geni) struct Signal {
    generation: String,
    fingerprint: String,
    template: bool,
}

impl Signal {
    pub(in crate::geni) fn prepare(
        root: &Path,
        active: &GeniConnection,
        question: &str,
    ) -> Result<Option<Self>> {
        let Some(candidate) = Candidate::parse(question) else {
            return Ok(None);
        };
        let mut store = Store::open(root, active)?;
        if !store.book.enabled {
            return Ok(None);
        }
        if store.book.generation.is_empty() {
            store.save()?;
        }
        Ok(Some(Self {
            generation: store.book.generation,
            fingerprint: candidate.fingerprint,
            template: candidate.value.is_some(),
        }))
    }

    pub(in crate::geni) fn record(
        &self,
        root: &Path,
        owner: &str,
        turn: &str,
        at: u64,
    ) -> Result<()> {
        let mut store = Store::load(root, owner.to_owned())?;
        if !store.book.enabled || store.book.generation != self.generation {
            return Ok(());
        }
        let requests = &mut store.book.requests;
        let mut row = if let Some(index) = requests.iter().position(|entry| {
            entry.fingerprint == self.fingerprint && entry.template == self.template
        }) {
            if requests[index].muted || requests[index].samples.contains(turn) {
                return Ok(());
            }
            requests.remove(index)
        } else {
            Request {
                id: new_context()?,
                fingerprint: self.fingerprint.clone(),
                template: self.template,
                muted: false,
                samples: Occurrences::default(),
            }
        };
        row.samples.add(turn, at);
        requests.insert(0, row);
        requests.sort_by_key(|r| std::cmp::Reverse(r.latest()));
        store.save()
    }
}

pub(in crate::geni) fn cleared(root: &Path, owner: &str) -> Result<()> {
    let mut store = Store::load(root, owner.to_owned())?;
    if !store.book.requests.is_empty() {
        store.book.requests.clear();
        store.save()?;
    }
    Ok(())
}

pub(super) fn resolve(
    geni: &Geni,
    context: &str,
    store: &Store,
    review: Option<&str>,
    out: &mut togle_session::memory::View,
) -> Result<()> {
    let rows = &store.book.requests;
    if rows.iter().any(|r| r.len() >= 2) {
        let existing = geni.skill_fingerprints()?;
        let current = geni
            .history(
                context,
                togle_session::geni_history::Command::Open { known: None },
            )?
            .turns
            .context(CHANGED)?;
        let history = current
            .iter()
            .map(|entry| (entry.id.as_str(), entry))
            .collect();
        let zone = iana_time_zone::get_timezone()
            .ok()
            .and_then(|zone| zone.parse().ok())
            .unwrap_or(chrono_tz::UTC);
        for row in rows
            .iter()
            .filter(|r| r.len() >= 2 && !existing.contains(&r.fingerprint))
        {
            let Some((habit, draft)) = row.resolve(&history, zone, out.enabled) else {
                continue;
            };
            if let Some(draft) = draft {
                out.reviewable.push(row.id.clone());
                if Some(row.id.as_str()) == review {
                    out.suggestion = Some(draft);
                }
            }
            out.habits.push(habit);
        }
        out.habits.sort_by_key(|h| std::cmp::Reverse(h.at));
    }
    ensure!(review.is_none() || out.suggestion.is_some(), "{CHANGED}");
    Ok(())
}

mod candidate;
use candidate::{Candidate, title};
