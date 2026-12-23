//! Most tools do not emit a message. Claude may write the assistant's
//! words first, then a tool or stop reason in a separate JSONL record.
//! Keep that distinction across reads and restarts. No command, result,
//! tool argument or reasoning text can become a progress line here.
use super::merge::Message;
use crate::chat_history::display;
use togle_session::{ChatMessage, agent_work::LiveStep};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    /// A saved user input, a completed answer, or an end-of-turn marker.
    Final,
    /// A Claude text block whose stop reason is not available yet.
    Pending,
    /// Informational words from the agent while work continues.
    Progress,
    /// Words of a person that wait in the agent's own queue.
    Queued,
    /// Words that left that queue unsaid. Without any, all of them did.
    Withdrawn,
}

impl Message {
    pub(super) fn phase(mut self, phase: Phase) -> Self {
        self.phase = phase;
        self
    }

    pub(super) fn marker(phase: Phase) -> Self {
        Self {
            user: false,
            text: String::new(),
            images: 0,
            attachments: Vec::new(),
            at: 0,
            whole_seconds: false,
            position: 0,
            source_id: None,
            phase,
            step: None,
            steps: Default::default(),
        }
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) enum Update {
    #[default]
    Unchanged,
    Clear,
    Line(String),
    Step(LiveStep),
}

impl Update {
    pub(super) fn apply(self, line: &mut Option<String>) {
        match self {
            Self::Unchanged => {}
            Self::Clear => *line = None,
            Self::Line(text) => *line = Some(text),
            Self::Step(step) => *line = Some(step.label().into()),
        }
    }

    /// A single read may contain both a public update and several calls.
    /// Keep the agent's words visible for this refresh. With no words,
    /// take the most recent activity.
    pub(super) fn progress(&mut self, message: &Message, previous: Option<&str>) {
        if !message.text.is_empty() {
            *self = Self::Line(display::progress(&message.text));
        } else if let Some(words) = previous {
            *self = Self::Line(display::progress(words));
        } else if let Some(step) = message.step
            && !matches!(self, Self::Line(_))
        {
            *self = Self::Step(step);
        }
    }

    /// Return true only for a card that belongs in saved history.
    pub(super) fn record(
        &mut self,
        message: &Message,
        tentative: &mut Vec<String>,
        cards: &mut Vec<ChatMessage>,
    ) -> bool {
        match message.phase {
            Phase::Progress => {
                let previous = cards.last().filter(|row| tentative.last() == Some(&row.id));
                self.progress(message, previous.map(|row| row.text.as_str()));
                if !tentative.is_empty() {
                    cards.retain(|row| !tentative.contains(&row.id));
                    tentative.clear();
                }
                false
            }
            Phase::Pending => {
                *self = Self::Line(display::progress(&message.text));
                tentative.push(message.card_id());
                true
            }
            Phase::Final => {
                *self = Self::Clear;
                tentative.clear();
                !message.text.is_empty() || message.images != 0
            }
            Phase::Queued | Phase::Withdrawn => false,
        }
    }
}
