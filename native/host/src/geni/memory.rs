//! Local preferences per assistant account. All updates run on the host
//! thread, alongside connection changes and revocation of paired access.
use super::account::{account, digest};
use super::storage::{self, Kind, Record};
use super::{AskMode, Geni, GeniChatMessage, GeniConnection, new_context};
use anyhow::{Context, Result, ensure};
use learning::{Pattern, Style};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;
use togle_session::memory::{
    Area, CHANGED, Command, Habit, MAX_NOTES, NOTE_LIMIT, Preference, View,
};

use togle_session::skills::SkillRevision;

mod learning;
mod occurrences;
pub(super) mod requests;
pub(super) mod shortcuts;

const MAX_HABITS: usize = 64;

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(super) fn normalize(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(super) fn private_text(value: &str) -> bool {
    static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)https?://|@|(?:sk-|gh[pousr]_|eyJ)[a-z0-9_-]{10,}|\b(?:pass(?:word|code)|secret|access[-_ ]?token|api[-_ ]?key)\b|[a-z0-9+/=_-]{40}"
    ).expect("constant private detail patterns")
    });
    PRIVATE.is_match(value) || crate::credentials::contains_secret(value)
}
fn check_text(value: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty()
            && value.encode_utf16().count() <= NOTE_LIMIT
            && !value
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')),
        "Enter a preference up to {NOTE_LIMIT} characters."
    );
    ensure!(
        !private_text(value),
        "Keep private details and links out of preferences."
    );
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Book {
    /// Explicit edits invalidate samples still in flight. Concurrent
    /// completed turns can still contribute separate observations.
    generation: String,
    enabled: bool,
    notes: Vec<Preference>,
    rows: Vec<Pattern>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    requests: Vec<requests::Request>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shortcuts: Vec<shortcuts::Usage>,
}

impl Book {
    fn blank(enabled: bool) -> Self {
        Self {
            generation: String::new(),
            enabled,
            notes: vec![],
            rows: vec![],
            requests: vec![],
            shortcuts: vec![],
        }
    }
    fn habit_count(&self) -> usize {
        self.rows.len() + self.requests.len() + self.shortcuts.len()
    }

    // Keep the newest observations across all categories. A flood of
    // unrelated questions must not crowd out a shortcut used just now.
    fn limit(&mut self) {
        while self.habit_count() > MAX_HABITS {
            let request = self.requests.last().map_or(u64::MAX, |r| r.latest());
            let usage = self.shortcuts.last().map_or(u64::MAX, |r| r.latest());
            let style = self.rows.last().map_or(u64::MAX, |r| r.latest());
            if !self.requests.is_empty() && request <= usage && request <= style {
                self.requests.pop();
            } else if !self.shortcuts.is_empty() && usage <= style {
                self.shortcuts.pop();
            } else {
                self.rows.pop();
            }
        }
    }

    /// An older version of Togle started from an empty memory and learned again.
    fn join(&mut self, later: Self) -> bool {
        // Learning stays off when someone paused it in either.
        self.enabled &= later.enabled;
        for note in later.notes.into_iter().rev() {
            let words = normalize(&note.text);
            if !self.notes.iter().any(|kept| {
                kept.id == note.id || kept.area == note.area && normalize(&kept.text) == words
            }) {
                self.notes.insert(0, note);
            }
        }
        Self::join_rows(
            &mut self.rows,
            later.rows,
            Pattern::same,
            Pattern::join,
            Pattern::latest,
        );
        Self::join_rows(
            &mut self.requests,
            later.requests,
            requests::Request::same,
            requests::Request::join,
            requests::Request::latest,
        );
        Self::join_rows(
            &mut self.shortcuts,
            later.shortcuts,
            shortcuts::Usage::same,
            shortcuts::Usage::join,
            shortcuts::Usage::latest,
        );
        self.limit();
        self.notes.len() <= MAX_NOTES
    }

    fn join_rows<T>(
        rows: &mut Vec<T>,
        later: Vec<T>,
        same: fn(&T, &T) -> bool,
        join: fn(&mut T, T),
        latest: fn(&T) -> u64,
    ) {
        for row in later {
            match rows.iter_mut().find(|kept| same(kept, &row)) {
                Some(kept) => join(kept, row),
                None => rows.push(row),
            }
        }
        rows.sort_by_key(|row| std::cmp::Reverse(latest(row)));
    }

    fn validate(&self) -> Result<()> {
        let mut revisions = BTreeSet::new();
        let mut ids = BTreeSet::new();
        ensure!(
            valid_id(&self.generation)
                && self.notes.len() <= MAX_NOTES
                && self.rows.iter().filter(|p| p.skill.is_none()).count() <= 4
                && self.habit_count() <= MAX_HABITS
                && self.shortcuts.iter().all(|r| valid_id(&r.id)
                    && ids.insert(&r.id)
                    && revisions.insert(&r.skill)
                    && r.valid())
                && self
                    .requests
                    .iter()
                    .all(|r| valid_id(&r.id) && ids.insert(&r.id) && r.valid())
                && self
                    .notes
                    .iter()
                    .all(|n| valid_id(&n.id) && ids.insert(&n.id) && check_text(&n.text).is_ok())
                && self
                    .rows
                    .iter()
                    .all(|p| valid_id(&p.id) && ids.insert(&p.id) && p.valid()),
            "Could not read assistant memory."
        );
        Ok(())
    }

    fn change(&mut self, command: Command) -> Result<()> {
        match command {
            Command::Open | Command::ReviewSkill { .. } => return Ok(()),
            Command::Learn { enabled, .. } => self.enabled = enabled,
            Command::Reset { .. } => *self = Self::blank(self.enabled),
            Command::Forget { id, .. } => {
                if let Some(i) = self.notes.iter().position(|n| n.id == id) {
                    self.notes.remove(i);
                } else if let Some(i) = self.shortcuts.iter().position(|r| r.id == id) {
                    self.shortcuts.remove(i);
                } else if let Some(i) = self.requests.iter().position(|r| r.id == id) {
                    self.requests.remove(i);
                } else {
                    let i = self.rows.iter().position(|p| p.id == id).context(CHANGED)?;
                    self.rows.remove(i);
                }
            }
            Command::Mute { id, muted, .. } => {
                if let Some(item) = self.shortcuts.iter_mut().find(|r| r.id == id) {
                    item.muted = muted;
                } else if let Some(item) = self.requests.iter_mut().find(|r| r.id == id) {
                    item.muted = muted;
                } else {
                    self.rows
                        .iter_mut()
                        .find(|p| p.id == id)
                        .context(CHANGED)?
                        .muted = muted;
                }
            }
            Command::Preference { id, area, text, .. } => {
                let text = text.trim();
                check_text(text)?;
                let words = normalize(text);
                ensure!(
                    !self.notes.iter().any(|n| Some(&n.id) != id.as_ref()
                        && n.area == area
                        && normalize(&n.text) == words),
                    "Geni already knows this."
                );
                let id = if let Some(id) = id {
                    let i = self
                        .notes
                        .iter()
                        .position(|n| n.id == id)
                        .context(CHANGED)?;
                    self.notes.remove(i);
                    id
                } else {
                    ensure!(
                        self.notes.len() < MAX_NOTES,
                        "Forget a preference before adding another."
                    );
                    new_context()?
                };
                self.notes.insert(
                    0,
                    Preference {
                        id,
                        area,
                        text: text.to_owned(),
                    },
                );
            }
        }
        self.generation = new_context()?;
        Ok(())
    }

    fn hints(&self, area: Area, request: &str, skill: Option<&SkillRevision>) -> Vec<String> {
        if !self.enabled {
            return vec![];
        }
        fn words(s: &str) -> BTreeSet<String> {
            s.to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|s| s.chars().count() >= 4)
                .map(str::to_owned)
                .collect()
        }
        let tokens = words(request);
        let mut notes: Vec<_> = self
            .notes
            .iter()
            .filter(|n| n.area == area || n.area == Area::All)
            .collect();
        notes.sort_by_cached_key(|n| {
            let matches = words(&n.text).intersection(&tokens).count();
            std::cmp::Reverse(2 * matches + usize::from(n.area == area))
        });
        notes
            .into_iter()
            .map(|n| n.text.clone())
            .chain(self.rows.iter().filter_map(|p| {
                // Scoped corrections take precedence for the same aspect.
                // A conflicting latest correction suspends even a global hint.
                if p.skill.as_ref() != skill
                    && (p.skill.is_some()
                        || self.rows.iter().any(|other| {
                            !other.muted
                                && other.area == area
                                && other.length == p.length
                                && other.skill.as_ref() == skill
                        }))
                {
                    return None;
                }
                p.hint(area)
            }))
            .take(5)
            .collect()
    }
}

pub(super) fn take_over(record: &Record) -> Result<()> {
    record.adopt(Book::validate, Book::join).map(drop)
}

struct Store {
    record: Record,
    owner: String,
    book: Book,
    keys: std::collections::BTreeMap<SkillRevision, String>,
}

impl Store {
    fn open(root: &Path, active: &GeniConnection) -> Result<Self> {
        let owner = account(root, active)?;
        Self::load(root, owner)
    }

    fn load(root: &Path, owner: String) -> Result<Self> {
        let record = Record::new(root, Kind::Memory, &owner);
        let saved = record.adopt(Book::validate, Book::join)?;
        let mut book = saved.unwrap_or(Book::blank(true));
        let at = now();
        let mut changed = false;
        // An edit or deletion invalidates the old version in every account,
        // including profiles loaded later by the expiry sweep. Keep unreadable
        // libraries intact but hide any unavailable revisions.
        let keys = if book.shortcuts.is_empty() && book.rows.iter().all(|p| p.skill.is_none()) {
            Default::default()
        } else if let Ok(keys) = super::skills::keys(root) {
            let before = book.habit_count();
            book.shortcuts.retain(|s| keys.contains_key(&s.skill));
            book.rows
                .retain(|p| p.skill.as_ref().is_none_or(|s| keys.contains_key(s)));
            changed |= before != book.habit_count();
            keys
        } else {
            Default::default()
        };
        book.shortcuts.retain_mut(|row| {
            let before = row.len();
            let keep = row.prune(at);
            changed |= !keep || row.len() != before;
            keep
        });
        book.requests.retain_mut(|row| {
            let before = row.len();
            let keep = row.prune(at);
            changed |= !keep || row.len() != before;
            keep
        });
        book.rows.retain_mut(|row| {
            let before = row.len();
            let keep = row.prune(at);
            changed |= !keep || row.len() != before;
            keep
        });
        if changed {
            record.write(&book)?;
        }
        Ok(Self {
            owner,
            record,
            book,
            keys,
        })
    }

    fn revision(&self, context: &str) -> Result<String> {
        digest((&self.owner, context, &self.book))
    }

    fn save(&mut self) -> Result<()> {
        if self.book.generation.is_empty() {
            self.book.generation = new_context()?;
        }
        self.book.limit();
        self.book.validate()?;
        self.record.write(&self.book)
    }
}

/// Retire expired samples in inactive accounts too. Work through one
/// file at a time on the host loop so it cannot race an editor or block
/// other terminals on a large set of profiles.
#[derive(Default)]
pub(super) struct Expiry {
    checked: Option<std::time::Instant>,
    remaining: Vec<String>,
}

impl Geni {
    pub(crate) fn expire_habits(&mut self) {
        use std::time::{Duration, Instant};
        let expiry = &mut self.expiry;
        if expiry.remaining.is_empty()
            && expiry
                .checked
                .is_none_or(|last| last.elapsed() >= Duration::from_secs(3600))
        {
            expiry.checked = Some(Instant::now());
            expiry.remaining = storage::owners(&self.root, Kind::Memory)
                .into_iter()
                .collect();
        }
        if let Some(owner) = expiry.remaining.pop() {
            let _ = Store::load(&self.root, owner);
        }
    }

    pub(crate) fn memory(&self, context: &str, command: Command) -> Result<View> {
        self.memory_for(context, command, true)
    }

    pub(crate) fn memory_for(
        &self,
        context: &str,
        command: Command,
        history: bool,
    ) -> Result<View> {
        let (active, _) = self.active()?;
        ensure!(active.context.as_deref() == Some(context), "{CHANGED}");
        let mut store = Store::open(&self.root, &active)?;
        if let Some(at) = command.revision() {
            ensure!(at == store.revision(context)?, "{CHANGED}");
        }
        let review = match command {
            Command::Open => None,
            Command::ReviewSkill { id, .. } => {
                ensure!(history && store.book.enabled, "{CHANGED}");
                Some(id)
            }
            command => {
                if !history && let Command::Mute { id, .. } | Command::Forget { id, .. } = &command
                {
                    ensure!(
                        !store.book.requests.iter().any(|r| &r.id == id),
                        "{CHANGED}"
                    );
                }
                store.book.change(command)?;
                store.save()?;
                None
            }
        };
        let mut view = View {
            at: store.revision(context)?,
            enabled: store.book.enabled,
            notes: store.book.notes.clone(),
            habits: store
                .book
                .rows
                .iter()
                .filter_map(|p| match &p.skill {
                    None => Some(p.view(None)),
                    Some(s) => store.keys.get(s).map(|key| p.view(Some(key))),
                })
                .chain(
                    store
                        .book
                        .shortcuts
                        .iter()
                        .filter_map(|r| store.keys.get(&r.skill).map(|key| r.view(key))),
                )
                .collect(),
            reviewable: Vec::new(),
            suggestion: None,
        };
        view.habits.sort_by_key(|h| std::cmp::Reverse(h.at));
        if history {
            let resolved = requests::resolve(self, context, &store, review.as_deref(), &mut view);
            if review.is_some() {
                resolved?;
            }
        }
        Ok(view)
    }
}

mod observation;
pub(super) use observation::{Observation, Source, prepare};

#[cfg(test)]
mod tests;
