//! The direct chats: the questions that someone asked each account's agent,
//! and the ones for the coordinators of the Inbox and the Calendar. They stay
//! apart from the conversations of Geni, of projects and of items.
//! Answers are made again from what the agents report, so only the questions
//! are kept.
use super::Area;
use super::scope::{Recipient, Sources, recipients};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How long a chat of a device without history lasts.
pub const TEMPORARY: i64 = 20 * 60;
/// How many questions such a chat keeps.
const WINDOW: usize = 6;
const LONGEST: usize = 2000;
/// How many questions a coordinator keeps for each of its contexts.
const KEPT: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub id: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    pub area: Area,
    pub turns: Vec<Turn>,
    /// Unix seconds. None is kept.
    pub expires: Option<i64>,
}

impl Chat {
    fn live(&self, now: i64) -> bool {
        self.expires.is_none_or(|expires| now < expires)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chats {
    /// By [`Recipient::chat_key`].
    pub chats: BTreeMap<String, Chat>,
    /// The questions to the coordinators, by the key of the
    /// [`Context`](super::scope::Context). No agent of an account reads them.
    #[serde(default)]
    pub talks: BTreeMap<String, Vec<String>>,
}

impl Chats {
    /// The questions of this agent, while it can answer.
    pub fn turns(&self, recipient: &Recipient, now: i64) -> &[Turn] {
        match self.chats.get(recipient.chat_key()) {
            Some(chat) if recipient.ready() && chat.live(now) => &chat.turns,
            _ => &[],
        }
    }

    /// Adds a question, unless the agent that the ticket named is not there as
    /// it was, or the question is empty, too long or a repeat.
    pub fn post(
        &mut self,
        sources: &Sources,
        area: Area,
        ticket: &str,
        id: &str,
        text: &str,
        now: i64,
    ) -> bool {
        let Some(recipient) = recipients(sources, area)
            .into_iter()
            .find(|one| one.ticket == ticket && one.ready())
        else {
            return false;
        };
        let text = text.trim();
        if id.is_empty() || text.is_empty() || text.chars().count() > LONGEST {
            return false;
        }
        let key = recipient.chat_key().to_owned();
        let kept = self.chats.get(&key).filter(|chat| chat.live(now));
        let mut turns = kept.map_or_else(Vec::new, |chat| chat.turns.clone());
        if turns.iter().any(|turn| turn.id == id) {
            return false;
        }
        if recipient.temporary && turns.len() >= WINDOW {
            turns.drain(..turns.len() + 1 - WINDOW);
        }
        turns.push(Turn {
            id: id.to_owned(),
            text: text.to_owned(),
        });
        let expires = recipient.temporary.then_some(now + TEMPORARY);
        self.chats.insert(
            key,
            Chat {
                area,
                turns,
                expires,
            },
        );
        true
    }

    /// The questions of a coordinator in this context.
    pub fn talk(&self, key: &str) -> &[String] {
        self.talks.get(key).map_or(&[], Vec::as_slice)
    }

    /// Adds a question to the coordinator of this context.
    pub fn say(&mut self, key: &str, words: &str) {
        let words = words.trim();
        if words.is_empty() {
            return;
        }
        let talk = self.talks.entry(key.to_owned()).or_default();
        if talk.len() >= KEPT {
            talk.drain(..talk.len() + 1 - KEPT);
        }
        talk.push(words.chars().take(LONGEST).collect());
    }

    /// Drops the chats that have run out, and the temporary ones whose agent
    /// is not there as it was.
    pub fn sweep(&mut self, sources: &Sources, now: i64) {
        let ready: Vec<Recipient> = Area::ALL
            .iter()
            .flat_map(|&area| recipients(sources, area))
            .filter(Recipient::ready)
            .collect();
        self.chats.retain(|key, chat| {
            chat.expires.is_none_or(|expires| {
                now < expires && ready.iter().any(|one| one.chat_key() == key)
            })
        });
    }
}

#[cfg(test)]
mod tests;
