//! Preserve a Chat send's ID, pictures and receipt when the provider saves
//! its corresponding human entry. A matching record consumes at most one
//! outstanding card, so asking the same thing twice still shows two turns.
use super::{
    Archive, Cursor, Deserialize, Serialize,
    turn::{Phase, Update},
};
use togle_session::{ChatMessage, ChatSteps, agent_work::LiveStep};

const MAX_MESSAGES: usize = 512;
const MAX_HISTORY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Default, Serialize, Deserialize)]
pub(in crate::cli) struct Progress {
    pub(super) cursor: Cursor,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    trimmed: bool,
    /// Records of the agent that begin before this place are not in memory.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(super) from: u64,
    posted: Vec<Posted>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tentative: Vec<String>,
    #[serde(default, skip_serializing_if = "ChatSteps::is_empty")]
    work: ChatSteps,
    /// What waits in the agent's own queue, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    queued: Vec<Queued>,
}

/// A message that Togle typed into the CLI, until its record shows up.
#[derive(Clone, Serialize, Deserialize)]
struct Posted {
    id: String,
    at: u64,
}

/// Words that the agent takes in at its next step.
#[derive(Clone, Serialize, Deserialize)]
pub(in crate::cli) struct Queued {
    pub text: String,
    pub at: u64,
}

const MOST_QUEUED: usize = 30;

fn is_zero(value: &u64) -> bool {
    *value == 0
}

impl Progress {
    pub(in crate::cli) fn usage(&self) -> togle_session::Usage {
        self.cursor.usage.snapshot()
    }

    /// Whether earlier records still have to be counted.
    pub(in crate::cli) fn counting(&self) -> bool {
        self.cursor.usage.earlier().is_some()
    }

    /// A progress-only read can advance the in-memory cursor without
    /// copying and rewriting the entire saved conversation. An unresolved
    /// Claude card or a new count always needs the normal merge.
    pub(super) fn live_only(&self, incoming: &[Message]) -> Option<Update> {
        let mut update = Update::default();
        for message in incoming {
            if !self.tentative.is_empty()
                || message.phase != Phase::Progress
                || !message.steps.is_empty()
            {
                return None;
            }
            update.progress(message, None);
        }
        Some(update)
    }

    /// Whether Chat shows only the newest part of the conversation.
    pub(in crate::cli) fn has_older(&self, cards: &[ChatMessage]) -> bool {
        self.older(cards).is_some()
    }

    /// Where the part before the first card ends, when the agent has one.
    pub(super) fn older(&self, cards: &[ChatMessage]) -> Option<u64> {
        if self.from > 0 {
            return Some(self.from);
        }
        let first = cards.first().filter(|_| self.trimmed)?;
        first.id.strip_prefix("cli-")?.parse().ok()
    }

    #[cfg(feature = "geni-api")]
    pub(in crate::cli) fn has_opening(&self) -> bool {
        !self.trimmed && self.from == 0 && !self.cursor.paginated && !self.cursor.skip
    }

    /// These are provisional PTY cards, not history imported from another run.
    pub(in crate::cli) fn unattached(&self, cards: &[ChatMessage]) -> bool {
        self.cursor == Cursor::default()
            && !self.trimmed
            && self.from == 0
            && self.queued.is_empty()
            && self.tentative.is_empty()
            && self.posted.len() == cards.len()
            && self
                .posted
                .iter()
                .zip(cards)
                .all(|(post, card)| post.id == card.id && Some(post.at) == card.meta.at)
    }

    pub(in crate::cli) fn empty(&self) -> bool {
        self.cursor.key.is_empty()
            && !self.trimmed
            && self.posted.is_empty()
            && self.tentative.is_empty()
            && self.work.is_empty()
            && self.queued.is_empty()
    }

    pub(in crate::cli) fn tentative(&self, id: &str) -> bool {
        self.tentative.iter().any(|other| other == id)
    }

    pub(in crate::cli) fn sent(&mut self, id: String, at: u64) {
        self.tentative.clear();
        self.work = ChatSteps::default();
        self.posted.push(Posted { id, at });
    }

    /// The agent works on. These words join its turn.
    pub(in crate::cli) fn joined(&mut self, id: String, at: u64) {
        self.posted.push(Posted { id, at });
    }

    pub(in crate::cli) fn queued(&self) -> &[Queued] {
        &self.queued
    }

    /// The program ended, or it waits at its prompt. Its queue is empty.
    pub(in crate::cli) fn forget_queue(&mut self) {
        self.queued.clear();
    }

    /// The cards that Togle drew for what waits in the agent's own queue.
    pub(in crate::cli) fn queued_cards<'a>(&self, messages: &'a [ChatMessage]) -> Vec<&'a str> {
        let mut cards = Vec::new();
        let posted = |id: &str| self.posted.iter().any(|post| post.id == id);
        for waiting in &self.queued {
            let card = messages.iter().find(|card| {
                card.user
                    && posted(&card.id)
                    && !cards.contains(&card.id.as_str())
                    && same_words(&card.text, &waiting.text)
            });
            cards.extend(card.map(|card| card.id.as_str()));
        }
        cards
    }

    fn unqueue(&mut self, text: &str) -> Option<Queued> {
        let waiting = |row: &Queued| same_words(&row.text, text);
        let index = self.queued.iter().position(waiting)?;
        Some(self.queued.remove(index))
    }

    /// Words went into the queue, or left it unsaid. Returns false for
    /// everything else.
    fn change_queue(&mut self, message: &Message, pending: &mut Vec<ChatMessage>) -> bool {
        match message.phase {
            Phase::Queued => {
                self.queued.push(Queued {
                    text: message.text.clone(),
                    at: message.at,
                });
                let over = self.queued.len().saturating_sub(MOST_QUEUED);
                self.queued.drain(..over);
            }
            Phase::Withdrawn => {
                let gone = if message.user {
                    self.unqueue(&message.text).into_iter().collect()
                } else {
                    std::mem::take(&mut self.queued)
                };
                // They are in the agent's prompt again, where a person can
                // change them.
                for words in gone {
                    let sent = pending
                        .iter()
                        .position(|card| same_words(&card.text, &words.text));
                    if let Some(index) = sent {
                        let card = pending.remove(index);
                        self.posted.retain(|post| post.id != card.id);
                    }
                }
            }
            _ => return false,
        }
        true
    }
}

/// The agent keeps what its screen got. A program can change the spaces and
/// line breaks of a long message, but no letter.
fn same_words(one: &str, other: &str) -> bool {
    let letters = |text| str::chars(text).filter(|c| !c.is_whitespace());
    letters(one).eq(letters(other))
}

#[derive(Debug)]
pub(super) struct Message {
    pub phase: Phase,
    /// Live only. No tool payload or name can become a saved message.
    pub step: Option<LiveStep>,
    pub steps: ChatSteps,
    pub user: bool,
    pub text: String,
    pub images: usize,
    /// Local references to verified user records. No paths or inline bytes.
    pub attachments: Vec<togle_session::ImageAttachment>,
    pub at: u64,
    // Preserve the provider's timestamp, including how much precision it
    // actually supplied. An explicit .000 is still millisecond precision.
    pub whole_seconds: bool,
    pub position: u64,
    pub source_id: Option<String>,
}

impl Message {
    pub(super) fn new(user: bool, mut text: String, mut images: usize) -> Option<Self> {
        text.retain(|ch| matches!(ch, '\n' | '\t') || !ch.is_control());
        let mut body = text.trim();
        if user {
            // These are private, host-local paths inserted by prompt::paste.
            // Only the existing Chat attachment may supply its image bytes.
            while let Some(rest) = body.strip_prefix("Use this attached image: \"")
                && let Some((_, next)) = rest.split_once("\".")
            {
                body = next.trim_start();
                images += 1;
            }
        }
        if body.is_empty() && images == 0 {
            return None;
        }
        let text = crate::chat_history::display::local(body);
        Some(Self {
            phase: Phase::Final,
            step: None,
            steps: ChatSteps::default(),
            user,
            text,
            images,
            attachments: Vec::new(),
            at: 0,
            whole_seconds: false,
            position: 0,
            source_id: None,
        })
    }

    pub(super) fn with_steps(mut self, steps: ChatSteps) -> Self {
        self.steps = steps;
        self
    }

    fn matches(&self, message: &ChatMessage, post: &Posted) -> bool {
        self.user
            && message.user
            && message.id == post.id
            && (self.at == 0
                || self.at.saturating_add(200) >= post.at
                || (self.whole_seconds && self.at / 1000 == post.at / 1000))
            && self.images == message.images.len()
            && same_words(&self.text, &message.text)
    }

    pub(super) fn card_id(&self) -> String {
        format!("cli-{}", self.position)
    }

    fn into_chat(self) -> ChatMessage {
        let id = self.card_id();
        let text = if self.images == 0 || !self.attachments.is_empty() {
            self.text
        } else {
            let label = match self.images {
                1 => "Image".into(),
                n => format!("{n} images"),
            };
            format!("[{label}]\n{}", self.text).trim_end().to_owned()
        };
        ChatMessage {
            meta: togle_session::ChatMeta::saved(self.at, self.user),
            id,
            user: self.user,
            text,
            images: self.attachments,
            sender: None,
        }
    }
}

impl Archive {
    /// Older PTY archives knew the cards they pasted but had no transcript cursor.
    /// Let each of those cards match once, without touching imported history.
    pub(in crate::cli) fn index_legacy_cards(&mut self) {
        if !self.progress.empty() || self.session.imported.is_some() {
            return;
        }
        for row in self.messages.iter().skip(self.copied_messages) {
            if row.user
                && row.meta.delivery.is_none()
                && row
                    .id
                    .strip_prefix("terminal-")
                    .is_some_and(|v| v.parse::<u64>().is_ok())
            {
                self.progress
                    .sent(row.id.clone(), row.meta.at.unwrap_or_default());
            }
        }
    }

    pub(super) fn merge(&mut self, incoming: Vec<Message>) -> Update {
        let mut update = Update::default();
        // A read can span several sends with delayed or equal timestamps.
        // Separate the provisional cards, then place each confirmed card
        // exactly where the CLI recorded it. Keep unsaved cards at the end.
        let posted = &self.progress.posted;
        let mut pending = if posted.is_empty() {
            Vec::new()
        } else {
            self.messages
                .extract_if(.., |card| posted.iter().any(|post| card.id == post.id))
                .collect::<Vec<_>>()
        };
        for message in incoming {
            if self.progress.change_queue(&message, &mut pending) {
                continue;
            }
            let waiting = message
                .user
                .then(|| self.progress.unqueue(&message.text))
                .flatten();
            // A provider can split one turn across multiple reads or stop
            // between the text and its final status. Keep only counters
            // across that boundary, never a synthetic answer or a new ID.
            let work = &mut self.progress.work;
            if message.user {
                *work = ChatSteps::default();
            } else {
                work.add(message.steps);
                if !message.text.is_empty()
                    && !work.is_empty()
                    && let Some(previous) = self.messages.last_mut()
                    && self.progress.tentative.last() == Some(&previous.id)
                {
                    previous.meta.steps = ChatSteps::default();
                }
            }
            let steps = if message.phase == Phase::Final {
                std::mem::take(work)
            } else {
                *work
            };
            if !update.record(&message, &mut self.progress.tentative, &mut self.messages) {
                continue;
            }
            let posted = &mut self.progress.posted;
            if message.user
                && let Some((index, card)) = posted.iter().enumerate().find_map(|(i, post)| {
                    pending
                        .iter()
                        .position(|card| message.matches(card, post))
                        .map(|position| (i, position))
                })
            {
                let post = posted.remove(index);
                // The agent takes messages in order. One that was sent before
                // this and never got a record stays at this place.
                let lost: Vec<_> = pending.drain(..card).collect();
                posted.retain(|post| lost.iter().all(|card| card.id != post.id));
                self.messages.extend(lost);
                let mut saved = pending.remove(0);
                saved.meta = togle_session::ChatMeta::saved(
                    if post.at == 0 { message.at } else { post.at },
                    true,
                );
                self.messages.push(saved);
            } else {
                let mut card = message.into_chat();
                card.meta.steps = steps;
                // The time when someone wrote it.
                card.meta.at = waiting.map(|row| row.at).or(card.meta.at);
                self.messages.push(card);
            }
        }
        self.messages.extend(pending);
        self.trim_history();
        update
    }

    pub(in crate::cli) fn push(&mut self, message: ChatMessage) {
        self.messages.push(message);
        self.trim_history();
    }

    fn trim_history(&mut self) {
        let preserved = self.copied_messages.min(self.messages.len());
        let mut bytes = 0;
        let retain = self.messages[preserved..]
            .iter()
            .rev()
            .take(MAX_MESSAGES)
            .take_while(|message| {
                bytes += message.text.len();
                bytes <= MAX_HISTORY_BYTES
            })
            .count();
        let end = self.messages.len() - retain;
        if end > preserved {
            self.progress.trimmed = true;
            // The record of the last card that goes is still in the agent's file.
            let last = self
                .messages
                .drain(preserved..end)
                .filter_map(|card| card.id.strip_prefix("cli-")?.parse::<u64>().ok())
                .next_back();
            if let Some(last) = last {
                self.progress.from = last + 1;
            }
            self.progress
                .tentative
                .retain(|id| self.messages.iter().any(|row| row.id == *id));
            self.progress
                .posted
                .retain(|post| self.messages.iter().any(|row| row.id == post.id));
        }
    }
}
