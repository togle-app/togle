//! What someone sent from this window, until the agent's record shows it.
use super::{Thread, spoken};
use crate::chat::sending::Sending;
use std::time::{Duration, Instant};
use togle_native_terminal::{pages::tasks::Spoken, ui::Ticks};
use togle_session::{Chat, ChatMessage, QueuedMessage};

/// How long a reply shows that its host neither holds nor records.
const SHOWN: Duration = Duration::from_secs(20);
/// So many of them are remembered.
const MOST: usize = 20;

#[derive(Default)]
pub(crate) struct Echoes {
    sent: Vec<Echo>,
    /// The words that leave for the terminal of the earlier app in this frame.
    leaving: Option<String>,
}

struct Echo {
    /// The last message before it.
    after: Option<String>,
    text: String,
    at: Instant,
    /// It answers a question. Some agents never record what someone chose.
    answer: bool,
}

impl Echoes {
    /// These words are on their way to the terminal of the earlier app.
    #[cfg(any(windows, test))]
    pub(super) fn hold(&mut self, words: Option<String>) {
        self.leaving = words;
    }

    /// `view` is the conversation unless something went wrong. Returns
    /// whether the words are on their way.
    pub(super) fn settle(&mut self, view: Option<&Chat>) -> bool {
        let Some((words, view)) = self.leaving.take().zip(view) else {
            return false;
        };
        let after = view.messages.last().map(|row| row.id.clone());
        // A reply for later stands over the reply box.
        if !view.queue.holds {
            self.add(after, &words, false);
        }
        true
    }

    /// The host took these. Its record can need a moment longer.
    pub(super) fn arrive(&mut self, sent: impl Iterator<Item = Sending>) {
        for sending in sent {
            self.add(sending.after, &sending.row.text, sending.answer);
        }
    }

    fn add(&mut self, after: Option<String>, words: &str, answer: bool) {
        let words = words.trim();
        if words.is_empty() {
            return;
        }
        self.sent.push(Echo {
            after,
            text: words.to_owned(),
            at: Instant::now(),
            answer,
        });
        let over = self.sent.len().saturating_sub(MOST);
        self.sent.drain(..over);
    }

    /// Drops what the agent's record or the queue shows by itself.
    pub(super) fn keep(&mut self, thread: Thread<'_>) {
        let queued = &thread.view.queued;
        self.sent
            .retain(|echo| echo.shows(thread.messages(), queued));
    }

    /// Those that were sent after this message.
    pub(super) fn after<'a>(&'a self, id: Option<&str>) -> impl Iterator<Item = Spoken<'a>> {
        let id = id.map(str::to_owned);
        let rows = self.sent.iter().enumerate();
        let rows = rows.filter(move |(_, echo)| echo.after == id);
        rows.map(|(index, echo)| spoken(format!("sent {index}"), &echo.text, echo.ticks()))
    }

    /// A reply that its host has not shown yet.
    pub(super) fn waits(&self) -> bool {
        self.sent.iter().any(|echo| !echo.answer)
    }
}

impl Echo {
    fn ticks(&self) -> Ticks {
        if self.answer {
            Ticks::Taken
        } else {
            Ticks::Waiting
        }
    }

    fn shows<'a>(
        &self,
        mut messages: impl Iterator<Item = &'a ChatMessage>,
        queued: &[QueuedMessage],
    ) -> bool {
        // Without the message before it, nobody knows where it belongs.
        if let Some(after) = &self.after
            && !messages.any(|row| row.id == *after)
        {
            return false;
        }
        let recorded = messages.any(|row| row.user && row.text.contains(&self.text));
        let held = queued.iter().any(|row| row.text.contains(&self.text));
        !recorded && !held && (self.answer || self.at.elapsed() < SHOWN)
    }
}
