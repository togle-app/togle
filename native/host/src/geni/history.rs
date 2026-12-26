//! Persist delivered Ask Geni turns separately from goals, meeting material,
//! private Inbox replies and learning records. Only the original question is
//! saved. Skill expansions, instructions and provider actions stay out.
use super::{
    Geni,
    account::{account, digest},
    new_context,
    older::Older,
    threads,
};
use crate::vault::{Record, Vault};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use togle_session::{
    GeniChatMessage, GeniConnection,
    geni_history::{CHANGED, Command, Entry, Receipt, TURN_LIMIT, UNAVAILABLE, View},
    geni_threads::Topic,
};
use zeroize::Zeroizing;

/// The turns of one page of older ones.
const PAGE: usize = 30;
// The full view must fit in a single encrypted device response after escaping.
// Each turn is one user question and one assistant reply (60 messages).
const LIMIT: usize = 152_000;

mod previous;
#[cfg(test)]
mod tests;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Book {
    owner: String,
    generation: String,
    turns: Vec<Entry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous: Option<String>,
}

pub(super) struct Store {
    vault: Vault,
    record: Record,
    book: Book,
    older: Older,
}

/// Where the book of this owner is.
fn record(owner: &str) -> Record {
    Record::GeniHistory(Sha256::digest(owner.as_bytes()))
}

/// Where the older turns of this owner are. The owner is a digest.
fn shelves(owner: &str) -> String {
    format!("geni/{owner}/")
}

impl Store {
    /// The book of the main conversation, or of the one about an item.
    pub(super) fn open(
        geni: &Geni,
        context: &str,
        topic: Option<&Topic>,
    ) -> Result<(Self, GeniConnection)> {
        let active = geni.connection()?;
        ensure!(active.context.as_deref() == Some(context), "{CHANGED}");
        let mut owner = account(&geni.root, &active)?;
        if let Some(topic) = topic {
            owner = threads::owner(&owner, topic)?;
        }
        let vault = Vault::new(&geni.root)?;
        let record = record(&owner);
        let book = match vault
            .read(record)
            .map_err(|_| anyhow::anyhow!(UNAVAILABLE))?
        {
            Some(saved) => {
                let book: Book =
                    serde_json::from_str(&saved).map_err(|_| anyhow::anyhow!(UNAVAILABLE))?;
                ensure!(
                    saved.len() <= LIMIT
                        && book.owner == owner
                        && book.turns.len() <= TURN_LIMIT
                        && !book.generation.is_empty(),
                    "{UNAVAILABLE}"
                );
                book
            }
            // Reads on an unused connection must not create a device key.
            None => Book {
                owner,
                generation: "initial".to_owned(),
                turns: Vec::new(),
                previous: None,
            },
        };
        Ok((
            Self {
                vault,
                record,
                book,
                older: Older::new(&geni.root),
            },
            active,
        ))
    }

    pub(super) fn revision(&self, context: &str) -> Result<String> {
        digest(("geni-chat-v1", context, &self.book))
    }

    /// The turns that left the book. Those of a cleared conversation have
    /// another generation and never come back.
    fn shelf(&self) -> String {
        format!("{}{}", shelves(&self.book.owner), self.book.generation)
    }

    pub(super) fn view(self, at: String, changed: bool) -> View {
        View {
            at,
            earlier: self.older.has(&self.shelf()),
            turns: changed.then_some(self.book.turns),
        }
    }

    /// A page of the turns before this one, in their order.
    pub(super) fn earlier(&self, at: String, before: &str) -> Result<View> {
        let shelf = self.shelf();
        let known = |turns: &[Entry]| turns.iter().any(|turn| turn.id == before);
        ensure!(
            known(&self.book.turns) || self.older.get::<Entry>(&shelf, before)?.is_some(),
            "{CHANGED}"
        );
        let (mut turns, earlier) = self.older.page(&shelf, Some(before), PAGE, LIMIT)?;
        // A stop between two saves leaves a turn in both places.
        turns.retain(|turn: &Entry| !self.book.turns.iter().any(|kept| kept.id == turn.id));
        turns.reverse();
        Ok(View {
            at,
            turns: Some(turns),
            earlier,
        })
    }

    /// A fresh generation rejects delayed replies, even for an empty chat.
    /// Nothing here closes an agent or a shell.
    pub(super) fn clear(&mut self) -> Result<()> {
        self.book.turns.clear();
        self.book.generation = new_context()?;
        self.save()?;
        self.older.forget(&shelves(&self.book.owner))
    }

    fn save(&mut self) -> Result<()> {
        let extra = self.book.turns.len().saturating_sub(TURN_LIMIT);
        let mut old: Vec<_> = self.book.turns.drain(..extra).collect();
        let data = loop {
            let data = Zeroizing::new(serde_json::to_string(&self.book)?);
            if data.len() <= LIMIT {
                break data;
            }
            ensure!(
                self.book.turns.len() > 1,
                "This answer is too large to save."
            );
            old.push(self.book.turns.remove(0));
        };
        let failed = |_| anyhow::anyhow!("Could not save this conversation.");
        // A turn leaves the book only once it is safe elsewhere.
        let turns = old.iter().map(|turn| (turn.id.clone(), turn));
        self.older.keep(&self.shelf(), turns).map_err(failed)?;
        self.vault.save(self.record, &data).map_err(failed)
    }
}

impl Geni {
    pub(crate) fn history(&self, context: &str, command: Command) -> Result<View> {
        let (mut store, _) = Store::open(self, context, None)?;
        let mut at = store.revision(context)?;
        let changed = match command {
            Command::Open { known } => known.as_ref() != Some(&at),
            Command::Clear { at: wanted } => {
                ensure!(wanted == at, "{CHANGED}");
                store.clear()?;
                // Without its source entries a suggestion is already
                // unresolvable, even if the memory store is read-only.
                let _ = super::memory::requests::cleared(&self.root, &store.book.owner);
                at = store.revision(context)?;
                true
            }
            Command::Earlier { before } => return store.earlier(at, &before),
        };
        Ok(store.view(at, changed))
    }
}

pub(super) struct Pending {
    /// None is the main conversation.
    topic: Option<Topic>,
    owner: String,
    context: String,
    generation: String,
    revision: String,
    question: String,
    model: Option<String>,
    pub(super) id: String,
    pub(super) previous_shortcut: Option<(String, u64)>,
    started: u64,
    signal: Option<super::memory::requests::Signal>,
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ask Geni conversation")
    }
}

impl Pending {
    pub(super) fn prepare(
        geni: &Geni,
        context: &str,
        at: &str,
        question: &str,
        topic: Option<&Topic>,
    ) -> Result<(Self, Vec<GeniChatMessage>)> {
        let (store, active) = Store::open(geni, context, topic)?;
        ensure!(store.revision(context)? == at, "{CHANGED}");
        ensure!(
            !question.trim().is_empty() && question.len() <= 8000,
            "Enter a question up to 8 KB."
        );
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis()
            .try_into()?;
        let mut messages = Vec::with_capacity(13);
        for turn in store
            .book
            .turns
            .iter()
            .rev()
            .filter(|turn| {
                !turn.answer.trim().is_empty()
                    && turn.answer.len() <= 8000
                    && turn.question.len() <= 8000
            })
            .take(6)
        {
            messages.push(GeniChatMessage {
                user: false,
                text: turn.answer.clone(),
            });
            messages.push(GeniChatMessage {
                user: true,
                text: turn.question.clone(),
            });
        }
        messages.reverse();
        messages.push(GeniChatMessage {
            user: true,
            text: question.into(),
        });
        // Only the main conversation shows what someone asks again and again.
        let main = topic.is_none();
        let signal = || super::memory::requests::Signal::prepare(&geni.root, &active, question);
        let previous = || super::memory::shortcuts::previous(&store.book.turns, question);
        Ok((
            Self {
                topic: topic.cloned(),
                previous_shortcut: main.then(previous).flatten(),
                signal: main.then(signal).and_then(Result::ok).flatten(),
                revision: at.to_owned(),
                owner: store.book.owner,
                context: context.to_owned(),
                generation: store.book.generation,
                question: question.to_owned(),
                model: active.display_model().map(str::to_owned),
                id: new_context()?,
                started,
            },
            messages,
        ))
    }

    pub(super) fn record(&self, geni: &Geni, answer: &str) -> Result<Option<Receipt>> {
        let topic = self.topic.as_ref();
        let (mut store, active) = Store::open(geni, &self.context, topic)?;
        ensure!(
            store.book.owner == self.owner
                && store.book.generation == self.generation
                && !store.book.turns.iter().any(|turn| turn.id == self.id),
            "{CHANGED}"
        );
        if answer.trim().is_empty() {
            return Ok(None);
        }
        let contiguous = store.revision(&self.context)? == self.revision;
        let total = store.book.turns.len() + 1;
        store.book.turns.push(Entry {
            id: self.id.clone(),
            at: self.started,
            question: self.question.clone(),
            answer: answer.to_owned(),
            model: self.model.clone(),
        });
        if store.save().is_err() {
            // A full disk may leave this reply visible only to the asker.
            // Unlike a failed identity check, the chat is still current.
            return Ok(None);
        }
        if let Some(signal) = &self.signal {
            let _ = signal.record(&geni.root, &self.owner, &self.id, self.started);
        }
        if let Some(topic) = topic {
            // The item still leads to the conversation if the list is full
            // or can't be written.
            let turns = store.book.turns.len();
            let _ = account(&geni.root, &active)
                .and_then(|owner| threads::answered(geni, &owner, topic, &self.question, turns));
        }
        Ok(Some(Receipt {
            id: self.id.clone(),
            at: self.started,
            revision: (contiguous && total == store.book.turns.len())
                .then(|| store.revision(&self.context))
                .transpose()?,
        }))
    }
}
