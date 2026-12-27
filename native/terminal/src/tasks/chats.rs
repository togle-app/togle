//! The conversations that someone opened on the page of a task. The last ones
//! stay, so a task shows its messages at once when someone comes back.
use crate::chat::{ChatPanel, Echoes, UnfinishedChatInput};
use std::collections::BTreeMap;
use togle_session::Session;

const KEPT: usize = 6;

pub(super) struct TaskChat {
    pub session: u64,
    pub panel: ChatPanel,
    /// What someone sent from here.
    pub sent: Echoes,
}

#[derive(Default)]
pub(super) struct Chats {
    /// The one that someone read last comes last.
    open: Vec<TaskChat>,
    /// What someone wrote in those that closed since.
    input: BTreeMap<u64, UnfinishedChatInput>,
}

impl Chats {
    /// Takes the conversation of an agent out for a frame.
    pub fn take(&mut self, session: &Session) -> TaskChat {
        let place = self.open.iter().position(|chat| chat.session == session.id);
        if let Some(place) = place {
            return self.open.remove(place);
        }
        let mut panel = ChatPanel::new(session.terminal_history());
        if let Some(input) = self.input.remove(&session.id) {
            panel.restore_unfinished_input(input);
        }
        TaskChat {
            session: session.id,
            panel,
            sent: Echoes::default(),
        }
    }

    pub fn keep(&mut self, chat: TaskChat) {
        self.open.push(chat);
        if self.open.len() <= KEPT {
            return;
        }
        // A dialog of one still brings its files there.
        let mut open = self.open.iter();
        let first = open.position(|chat| !chat.panel.chooses()).unwrap_or(0);
        let first = self.open.remove(first);
        if let Some(input) = first.panel.take_unfinished_input() {
            self.input.insert(first.session, input);
        }
    }

    /// The session that someone writes to and didn't send.
    pub fn unfinished(&self) -> Option<u64> {
        let mut open = self.open.iter().rev();
        let open = open.find(|chat| chat.panel.has_unfinished_input());
        open.map(|chat| chat.session).or_else(|| {
            let mut input = self.input.iter();
            let input = input.find(|(_, input)| input.stays());
            input.map(|(session, _)| *session)
        })
    }
}
