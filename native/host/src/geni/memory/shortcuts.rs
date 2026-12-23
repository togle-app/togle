//! Only a completed shortcut can be promoted. Correlate a correction with
//! the exact recorded answer and version, never with a matching shortcut name.
use super::{
    Book, Geni, Habit, Result, SkillRevision, Store, Style, new_context, occurrences::Occurrences,
};
use serde::{Deserialize, Serialize};
use togle_session::geni_history::Entry;

const CORRECTION_WINDOW: u64 = 10 * 60_000;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Usage {
    pub id: String,
    pub muted: bool,
    pub skill: SkillRevision,
    samples: Occurrences,
}

impl Usage {
    pub fn valid(&self) -> bool {
        super::valid_id(&self.skill.id) && self.skill.version > 0 && self.samples.valid()
    }
    pub fn matches(&self, turn: &str) -> bool {
        !self.muted && self.samples.contains(turn)
    }
    pub fn prune(&mut self, now: u64) -> bool {
        self.samples.prune(now)
    }
    pub fn len(&self) -> usize {
        self.samples.len()
    }
    pub fn latest(&self) -> u64 {
        self.samples.latest()
    }
    pub fn same(&self, other: &Self) -> bool {
        self.skill == other.skill
    }
    pub fn join(&mut self, later: Self) {
        self.muted |= later.muted;
        self.samples.join(&later.samples);
    }

    pub fn view(&self, key: &str) -> Habit {
        Habit {
            id: self.id.clone(),
            title: format!("/{key}"),
            detail: if self.len() >= 2 {
                "Geni moves this shortcut up the slash menu."
            } else {
                "Recently used skill."
            }
            .into(),
            count: self.len(),
            at: self.latest(),
            muted: self.muted,
        }
    }
}

pub(in crate::geni) fn favorites(geni: &Geni) -> Result<Vec<SkillRevision>> {
    let (active, _) = geni.active()?;
    if !active.connected() {
        return Ok(vec![]);
    }
    let store = Store::open(&geni.root, &active)?;
    if !store.book.enabled {
        return Ok(vec![]);
    }
    Ok(store
        .book
        .shortcuts
        .into_iter()
        .filter(|row| !row.muted && row.len() >= 2)
        .take(3)
        .map(|row| row.skill)
        .collect())
}

// A previous slash command suppresses global learning, even if it was too
// old, was edited, or was run while learning was paused.
pub(in crate::geni) fn previous(turns: &[Entry], question: &str) -> Option<(String, u64)> {
    Style::correction(question)?;
    let previous = turns
        .iter()
        .rev()
        .find(|entry| Style::correction(&entry.question).is_none())?;
    previous
        .question
        .trim_start()
        .starts_with('/')
        .then(|| (previous.id.clone(), previous.at))
}

pub(super) fn target(book: &Book, id: &str, at: u64, now: u64) -> Option<SkillRevision> {
    if now.checked_sub(at)? > CORRECTION_WINDOW {
        return None;
    }
    book.shortcuts
        .iter()
        .find(|row| row.matches(id))
        .map(|row| row.skill.clone())
}

pub(super) fn observe(
    rows: &mut Vec<Usage>,
    skill: &SkillRevision,
    id: &str,
    at: u64,
) -> Result<()> {
    let mut row = if let Some(index) = rows.iter().position(|row| &row.skill == skill) {
        if rows[index].muted || rows[index].samples.contains(id) {
            return Ok(());
        }
        rows.remove(index)
    } else {
        Usage {
            id: new_context()?,
            skill: skill.clone(),
            muted: false,
            samples: Occurrences::default(),
        }
    };
    row.samples.add(id, at);
    rows.insert(0, row);
    rows.sort_by_key(|row| std::cmp::Reverse(row.latest()));
    Ok(())
}
