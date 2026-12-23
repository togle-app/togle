//! Persist delivered Ask Geni turns separately from goals, meeting material,
//! private Inbox replies and learning records. Only the original question is
//! saved. Skill expansions, instructions and provider actions stay out.
use super::{
    Geni,
    account::{account, digest},
    new_context,
};
use crate::vault::{Record, Vault};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use togle_session::{
    GeniChatMessage, GeniConnection,
    geni_history::{CHANGED, Command, Entry, Receipt, TURN_LIMIT, UNAVAILABLE, View},
};
use zeroize::Zeroizing;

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

struct Store {
    vault: Vault,
    record: Record,
    book: Book,
}

impl Store {
    fn open(geni: &Geni, context: &str) -> Result<(Self, GeniConnection)> {
        let active = geni.connection()?;
        ensure!(active.context.as_deref() == Some(context), "{CHANGED}");
        let owner = account(&geni.root, &active)?;
        let vault = Vault::new(&geni.root)?;
        let record = Record::GeniHistory(Sha256::digest(owner.as_bytes()));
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
            },
            active,
        ))
    }

    fn revision(&self, context: &str) -> Result<String> {
        digest(("geni-chat-v1", context, &self.book))
    }

    fn save(&mut self) -> Result<()> {
        if self.book.turns.len() > TURN_LIMIT {
            self.book.turns.drain(..self.book.turns.len() - TURN_LIMIT);
        }
        loop {
            let data = Zeroizing::new(serde_json::to_string(&self.book)?);
            if data.len() <= LIMIT {
                return self
                    .vault
                    .save(self.record, &data)
                    .map_err(|_| anyhow::anyhow!("Could not save this conversation."));
            }
            ensure!(
                self.book.turns.len() > 1,
                "This answer is too large to save."
            );
            self.book.turns.remove(0);
        }
    }
}

impl Geni {
    pub(crate) fn history(&self, context: &str, command: Command) -> Result<View> {
        let (mut store, _) = Store::open(self, context)?;
        let mut at = store.revision(context)?;
        let changed = match command {
            Command::Open { known } => known.as_ref() != Some(&at),
            Command::Clear { at: wanted } => {
                ensure!(wanted == at, "{CHANGED}");
                // A fresh generation rejects delayed replies, even for an
                // empty chat. Nothing here closes an agent or a shell.
                store.book.turns.clear();
                store.book.generation = new_context()?;
                store.save()?;
                // Without its source entries a suggestion is already
                // unresolvable, even if the memory store is read-only.
                let _ = super::memory::requests::cleared(&self.root, &store.book.owner);
                at = store.revision(context)?;
                true
            }
        };
        Ok(View {
            at,
            turns: changed.then_some(store.book.turns),
        })
    }
}

pub(super) struct Pending {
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
    ) -> Result<(Self, Vec<GeniChatMessage>)> {
        let (store, active) = Store::open(geni, context)?;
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
        Ok((
            Self {
                revision: at.to_owned(),
                owner: store.book.owner,
                context: context.to_owned(),
                generation: store.book.generation,
                question: question.to_owned(),
                previous_shortcut: super::memory::shortcuts::previous(&store.book.turns, question),
                signal: super::memory::requests::Signal::prepare(&geni.root, &active, question)
                    .ok()
                    .flatten(),
                model: active.display_model().map(str::to_owned),
                id: new_context()?,
                started,
            },
            messages,
        ))
    }

    pub(super) fn record(&self, geni: &Geni, answer: &str) -> Result<Option<Receipt>> {
        let (mut store, _) = Store::open(geni, &self.context)?;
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
        Ok(Some(Receipt {
            id: self.id.clone(),
            at: self.started,
            revision: (contiguous && total == store.book.turns.len())
                .then(|| store.revision(&self.context))
                .transpose()?,
        }))
    }
}
