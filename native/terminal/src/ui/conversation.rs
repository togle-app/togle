//! The boxes that people write in. An agent has its own reply box. Ask Geni
//! and Inbox share one composer.
pub(crate) mod editor;
pub(crate) mod keys;
mod reply;
use egui::Rect;
pub use reply::{ReplyBox, TalkKey, Turn};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageAction {
    Attach,
    Send,
    /// Stop the agent and send this first.
    Interrupt,
    Stop,
    /// Bring the last queued message back.
    Recall,
    /// Start or stop speaking into the reply.
    Talk,
}

#[derive(Clone, Copy, Debug)]
pub struct ComposerResponse {
    pub changed: bool,
    pub action: Option<MessageAction>,
    pub rect: Rect,
}

impl Default for ComposerResponse {
    fn default() -> Self {
        Self {
            changed: false,
            action: None,
            rect: Rect::NOTHING,
        }
    }
}
