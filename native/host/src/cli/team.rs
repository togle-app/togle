//! What a Geni session has to know about one of its agents.
use super::{Journal, messages::Typed, prompt::Prompt};
use anyhow::Result;
use togle_session::{FromDevice, PairedReply};

/// What became of a question to an agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// The agent has not finished with it.
    Waits,
    Said(String),
    /// Its turn is over without a word.
    Nothing,
}

/// What became of a message to an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arrival {
    Waits,
    Received,
    /// Something was typed, and nobody knows whether the agent has it.
    Unsure,
}

impl Journal {
    /// Asks this agent as the person who leads it. The paired devices that the
    /// person asked from need their right until the agent has it.
    pub(crate) fn ask(
        &self,
        text: String,
        origin: PairedReply,
        devices: Vec<FromDevice>,
    ) -> Result<()> {
        self.reply_for(devices, text, origin).map(|_| ())
    }

    /// The last words of the turn that a message started. `None` when this
    /// agent has no record of it.
    pub(crate) fn heard(&self, origin: &PairedReply) -> Option<Heard> {
        if self.waits(origin)? {
            return Some(Heard::Waits);
        }
        let mut state = self.state.lock().unwrap();
        let rests = !matches!(
            state.status(&self.port).1,
            Prompt::Working | Prompt::Waiting
        );
        let archive = &state.archive;
        let replies = &archive.delivered_replies;
        let id = &replies.iter().find(|row| row.origin == *origin)?.message;
        let at = archive.messages.iter().position(|row| row.id == *id)?;
        let after = &archive.messages[at + 1..];
        let turn = after.iter().position(|row| row.user);
        let words = after[..turn.unwrap_or(after.len())]
            .iter()
            .rev()
            .find(|row| !archive.progress.tentative(&row.id) && !row.text.trim().is_empty());
        let over = rests || turn.is_some();
        Some(match words {
            Some(row) if over => Heard::Said(row.text.trim().to_owned()),
            None if over => Heard::Nothing,
            _ => Heard::Waits,
        })
    }

    /// The last whole message that the agent wrote.
    pub(crate) fn last_words(&self) -> Option<String> {
        let state = self.state.try_lock().ok()?;
        let archive = &state.archive;
        let row = archive.messages.iter().rev().find(|row| {
            !row.user && !archive.progress.tentative(&row.id) && !row.text.trim().is_empty()
        })?;
        Some(row.text.trim().to_owned())
    }

    /// What a person asked it first.
    pub(crate) fn first_words(&self) -> Option<String> {
        let state = self.state.try_lock().ok()?;
        let rows = state.archive.messages.iter();
        let mut rows = rows.filter(|row| !row.text.trim().is_empty());
        let row = rows.find(|row| row.by_person())?;
        Some(row.text.trim().to_owned())
    }

    /// Ends the record of an agent that started only as part of a form that
    /// could not be saved.
    pub(crate) fn erase(self) {
        let path = self.state.lock().ok().map(|state| state.path.clone());
        drop(self);
        if let Some(path) = path {
            // A file that stays does no harm.
            let _ = std::fs::remove_file(path);
        }
    }

    /// `result` is what sending it said.
    pub(crate) fn arrival(
        &self,
        origin: &PairedReply,
        result: Result<()>,
    ) -> std::result::Result<Arrival, anyhow::Error> {
        match (self.waits(origin), result) {
            (Some(true), _) => Ok(Arrival::Waits),
            (Some(false), _) => Ok(Arrival::Received),
            (None, Err(error)) if !error.is::<Typed>() => Err(error),
            (None, _) => Ok(Arrival::Unsure),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::scripted::{Cli, Mode};
    use togle_session::ChatMessage;

    fn origin(request: &str) -> PairedReply {
        PairedReply {
            device: "geni-session".into(),
            membership: 4,
            request: request.into(),
        }
    }

    fn says(cli: &Cli, words: &str) {
        let mut state = cli.journal.state.lock().unwrap();
        let id = format!("said-{}", state.archive.messages.len());
        state.archive.messages.push(ChatMessage {
            meta: Default::default(),
            id,
            user: false,
            text: words.into(),
            images: Vec::new(),
            sender: None,
        });
    }

    #[test]
    fn the_answer_is_the_last_word_of_that_turn() {
        let cli = Cli::new(Mode::Idle);
        let journal = &cli.journal;
        assert_eq!(journal.heard(&origin("a")), None);
        journal
            .ask("What is ready?".into(), origin("a"), Vec::new())
            .unwrap();
        cli.until(|script| script.sent.len() == 1);
        says(&cli, "I read the reports first.");
        assert_eq!(journal.heard(&origin("a")), Some(Heard::Waits));
        says(&cli, "Staging passed. ");
        cli.act(|script| script.mode = Mode::Idle);
        let answer = Heard::Said("Staging passed.".into());
        assert_eq!(journal.heard(&origin("a")), Some(answer.clone()));
        // The next question changes nothing about the first answer.
        journal
            .ask("And the notes?".into(), origin("b"), Vec::new())
            .unwrap();
        cli.until(|script| script.sent.len() == 2);
        assert_eq!(journal.heard(&origin("a")), Some(answer));
        assert_eq!(journal.heard(&origin("b")), Some(Heard::Waits));
        cli.act(|script| script.mode = Mode::Idle);
        assert_eq!(journal.heard(&origin("b")), Some(Heard::Nothing));
    }

    #[test]
    fn a_message_arrives_when_the_turn_ends() {
        let cli = Cli::new(Mode::Asking);
        let journal = &cli.journal;
        let result = journal.ask("Go on with the notes.".into(), origin("a"), Vec::new());
        assert!(matches!(
            journal.arrival(&origin("a"), result),
            Ok(Arrival::Waits)
        ));
        assert!(cli.sent().is_empty(), "It answers no question.");
        cli.act(|script| script.mode = Mode::Idle);
        cli.later(5);
        cli.until(|script| script.sent.len() == 1);
        assert!(matches!(
            journal.arrival(&origin("a"), Ok(())),
            Ok(Arrival::Received)
        ));
        assert_eq!(cli.sent(), ["Go on with the notes."]);
    }

    #[test]
    fn nobody_sends_a_message_again_when_its_arrival_is_unsure() {
        let cli = Cli::new(Mode::Idle);
        let journal = &cli.journal;
        let typed = Err(anyhow::Error::new(Typed::from("Check the terminal")));
        assert!(matches!(
            journal.arrival(&origin("a"), typed),
            Ok(Arrival::Unsure)
        ));
        let refused = Err(anyhow::anyhow!("The queue is full"));
        assert!(journal.arrival(&origin("a"), refused).is_err());
        // The host starts again and has no record of it.
        assert!(matches!(
            journal.arrival(&origin("b"), Ok(())),
            Ok(Arrival::Unsure)
        ));
    }
}
