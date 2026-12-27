//! The voice thread's own connection to the host. The microphone belongs to
//! the connection that opened it, so the window can hide, reload its lists or
//! wait for something else without ending a sentence.
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;
use togle_native_host::Client;
use togle_session::voice::{DictationStatus, VoiceCommand, VoiceReply};
use togle_session::{Action, Reply};

/// Often enough for the wave in the bar.
const LISTENING: Duration = Duration::from_millis(50);

/// What the host said, in the order of the questions.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// The answer to one command.
    Reply(VoiceReply),
    /// How the dictation is getting on.
    Status(DictationStatus),
    /// It refused a command.
    Refused(String),
    /// The dictation can't go on: the connection is gone or was refused.
    Lost(String),
    /// The host is older than voice typing, or was built without it.
    Unsupported,
}

pub enum Problem {
    Refused(String),
    Gone(String),
    Unsupported,
}

/// The way to the host, or a pretend one in a test.
pub trait Link {
    fn call(&mut self, command: VoiceCommand) -> Result<VoiceReply, Problem>;
}

pub struct Host {
    endpoint: PathBuf,
    client: Option<Client>,
}

impl Host {
    pub fn new(endpoint: PathBuf) -> Self {
        Self {
            endpoint,
            client: None,
        }
    }

    /// Takes the connection out. A call that fails on its way leaves none
    /// behind then, and the host closes the microphone.
    fn client(&mut self) -> Result<Client, Problem> {
        if let Some(client) = self.client.take() {
            return Ok(client);
        }
        let gone = |error: std::io::Error| Problem::Gone(error.to_string());
        let mut client = Client::connect(&self.endpoint).map_err(gone)?;
        match client.call(Action::HostInfo).map_err(gone)? {
            Reply::HostInfo { .. } => {}
            Reply::Error(error) => return Err(Problem::Gone(error)),
            _ => return Err(Problem::Unsupported),
        }
        // An older host ends the connection on an action it doesn't know.
        if !client.supports_voice() {
            return Err(Problem::Unsupported);
        }
        Ok(client)
    }
}

impl Link for Host {
    fn call(&mut self, command: VoiceCommand) -> Result<VoiceReply, Problem> {
        let mut client = self.client()?;
        let answer = client.call(Action::Voice(command));
        if answer.is_ok() {
            self.client = Some(client);
        }
        match answer {
            Ok(Reply::Voice(reply)) => Ok(*reply),
            Ok(Reply::Error(error)) => Err(Problem::Refused(error)),
            Ok(_) => Err(Problem::Unsupported),
            Err(error) => Err(Problem::Gone(error.to_string())),
        }
    }
}

/// Runs until the voice thread is gone. While someone dictates it also asks
/// how it goes.
pub fn run(link: &mut dyn Link, orders: &Receiver<VoiceCommand>, say: &dyn Fn(Said)) {
    let mut dictation = None;
    loop {
        let order = match dictation {
            None => match orders.recv() {
                Ok(order) => order,
                Err(_) => return,
            },
            Some(id) => match orders.recv_timeout(LISTENING) {
                Ok(order) => order,
                Err(RecvTimeoutError::Timeout) => VoiceCommand::Dictation { id },
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };
        match order {
            VoiceCommand::Dictate { id, .. } => dictation = Some(id),
            VoiceCommand::Cancel { .. } => dictation = None,
            _ => {}
        }
        let about_dictation = matches!(
            order,
            VoiceCommand::Dictate { .. }
                | VoiceCommand::Finish { .. }
                | VoiceCommand::AsHeard { .. }
                | VoiceCommand::Dictation { .. }
        );
        // Without this thread the bar would listen to nobody from then on.
        let answer = catch_unwind(AssertUnwindSafe(|| link.call(order)));
        let answer = answer.unwrap_or_else(|_| Err(Problem::Gone("The call failed.".into())));
        match answer {
            Ok(VoiceReply::Dictation(status)) => {
                if !status.phase.active() {
                    dictation = None;
                }
                say(Said::Status(status));
            }
            Ok(reply) => say(Said::Reply(reply)),
            Err(Problem::Refused(reason)) if about_dictation => {
                dictation = None;
                say(Said::Lost(reason));
            }
            Err(Problem::Refused(reason)) => say(Said::Refused(reason)),
            Err(Problem::Unsupported) => {
                dictation = None;
                say(Said::Unsupported);
            }
            Err(Problem::Gone(reason)) => {
                if dictation.take().is_some() || about_dictation {
                    say(Said::Lost(
                        "Togle stopped answering. Try dictation again.".into(),
                    ));
                } else {
                    say(Said::Refused(reason));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::sync::mpsc;
    use togle_session::voice::DictationPhase;

    struct Pretend(VecDeque<Result<VoiceReply, Problem>>, Vec<String>);

    impl Link for Pretend {
        fn call(&mut self, command: VoiceCommand) -> Result<VoiceReply, Problem> {
            self.1.push(format!("{command:?}"));
            self.0.pop_front().unwrap_or(Ok(VoiceReply::Done))
        }
    }

    fn status(phase: DictationPhase) -> Result<VoiceReply, Problem> {
        Ok(VoiceReply::Dictation(DictationStatus {
            phase,
            ..DictationStatus::gone(4)
        }))
    }

    #[test]
    fn it_asks_how_a_dictation_goes_until_the_words_are_there() {
        let (send, orders) = mpsc::channel();
        let mut link = Pretend(
            VecDeque::from([
                status(DictationPhase::Opening),
                status(DictationPhase::Listening),
                status(DictationPhase::Hearing),
                status(DictationPhase::Ready),
            ]),
            Vec::new(),
        );
        send.send(VoiceCommand::Dictate {
            id: 4,
            picture: false,
        })
        .unwrap();
        let said = RefCell::new(Vec::new());
        let sender = RefCell::new(Some(send));
        run(&mut link, &orders, &|what| {
            let done =
                matches!(&what, Said::Status(status) if status.phase == DictationPhase::Ready);
            said.borrow_mut().push(what);
            if done {
                // Nothing asks any more once the words are there.
                sender.borrow_mut().take();
            }
        });
        assert_eq!(said.borrow().len(), 4);
        assert_eq!(link.1.len(), 4);
        assert!(link.1[1].starts_with("Dictation"));
    }

    /// Fails with every dictation.
    struct Fails;

    impl Link for Fails {
        fn call(&mut self, command: VoiceCommand) -> Result<VoiceReply, Problem> {
            assert!(!matches!(command, VoiceCommand::Dictate { .. }), "made up");
            Ok(VoiceReply::Done)
        }
    }

    #[test]
    fn a_call_that_fails_ends_the_dictation_and_later_commands_go_on() {
        let (send, orders) = mpsc::channel();
        let dictate = || VoiceCommand::Dictate {
            id: 4,
            picture: false,
        };
        for command in [dictate(), VoiceCommand::Read, dictate()] {
            send.send(command).unwrap();
        }
        drop(send);
        let said = RefCell::new(Vec::new());
        run(&mut Fails, &orders, &|what| said.borrow_mut().push(what));
        let said = said.into_inner();
        let lost = |said: &Said| matches!(said, Said::Lost(_));
        assert!(lost(&said[0]) && lost(&said[2]), "{said:?}");
        assert_eq!(said[1], Said::Reply(VoiceReply::Done));
        assert_eq!(said.len(), 3);
    }

    #[test]
    fn a_broken_connection_ends_the_dictation_and_later_commands_go_on() {
        let (send, orders) = mpsc::channel();
        let mut link = Pretend(
            VecDeque::from([
                Err(Problem::Gone("closed".into())),
                Err(Problem::Refused(
                    "Those speech settings are not valid".into(),
                )),
            ]),
            Vec::new(),
        );
        send.send(VoiceCommand::Dictate {
            id: 4,
            picture: false,
        })
        .unwrap();
        send.send(VoiceCommand::Read).unwrap();
        drop(send);
        let said = RefCell::new(Vec::new());
        run(&mut link, &orders, &|what| said.borrow_mut().push(what));
        let said = said.into_inner();
        assert!(matches!(&said[0], Said::Lost(reason) if reason.contains("stopped answering")));
        assert!(matches!(&said[1], Said::Refused(reason) if reason.contains("not valid")));
        assert_eq!(said.len(), 2);
    }
}
