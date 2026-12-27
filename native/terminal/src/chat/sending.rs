//! The messages that left the reply box and that the host did not take yet.
use super::post::Words;
use togle_session::{Chat, Delivery, ImageAttachment, QueuedMessage, quote::reply_words};

pub(super) struct Sending {
    pub row: QueuedMessage,
    /// It answers a question. Some agents never record what someone chose.
    pub answer: bool,
    /// The last message before it.
    pub after: Option<String>,
    /// It waits for the end of the turn, over the reply box.
    pub waits: bool,
    /// The host took it. The next look at the conversation has it.
    pub taken: bool,
    /// What the host's queue had before it.
    known: Vec<u64>,
}

impl Sending {
    pub fn new(id: u64, words: &Words, answer: bool, view: Option<&Chat>) -> Self {
        let images: Vec<ImageAttachment> = view
            .filter(|_| !answer)
            .map_or_else(Vec::new, |view| view.draft.images.clone());
        let row = QueuedMessage {
            id,
            text: reply_words(words.quote.as_ref(), &words.text),
            state: Delivery::Sending,
            legacy_receipt: None,
            images,
            paired_reply: None,
            sender: None,
            devices: Vec::new(),
            withheld: false,
            apart: false,
        };
        let last = view.and_then(|view| view.messages.last());
        Self {
            row,
            answer,
            after: last.map(|row| row.id.clone()),
            waits: !answer && view.is_some_and(|view| view.queue.holds),
            taken: false,
            known: view.map_or_else(Vec::new, |view| {
                view.queued.iter().map(|row| row.id).collect()
            }),
        }
    }

    /// The agent's record has it already.
    fn recorded(&self, view: &Chat) -> bool {
        let mut rows = view.messages.iter();
        if let Some(after) = &self.after
            && !rows.any(|row| row.id == *after)
        {
            return false;
        }
        let text = self.row.text.trim();
        !text.is_empty() && rows.any(|row| row.by_person() && row.text.contains(text))
    }
}

/// Those that `view` does not show by itself. The host lists a message while
/// it types it, and it answers only after that.
pub(super) fn unseen<'a>(rows: &'a [Sending], view: &Chat) -> Vec<&'a QueuedMessage> {
    let mut seen = Vec::new();
    let mut unseen = Vec::new();
    for sending in rows {
        let listed = view.queued.iter().find(|row| {
            !sending.known.contains(&row.id)
                && !seen.contains(&row.id)
                && row.text == sending.row.text
        });
        match listed {
            Some(row) => seen.push(row.id),
            None if sending.recorded(view) => {}
            None => unseen.push(&sending.row),
        }
    }
    unseen
}
