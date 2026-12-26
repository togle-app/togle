//! A question on its way to the model. The host gives its answer only to the
//! connection that asked, so all of it goes out over the line of the panel.
//! No frame waits while the host works.
use super::{Action, Client, Duration, Errand, Geni, Instant, Reply, talks::About};
use togle_session::geni_work::Progress;

/// How soon the panel looks for the answer again.
const AGAIN: Duration = Duration::from_millis(150);

pub(super) struct Pending {
    /// The name that the host gave the question. None until it took it.
    pub ticket: Option<u64>,
    /// The question that goes out, or a look for its answer.
    pub sent: Option<Errand>,
    pub looked: Option<Instant>,
    pub stop: Stop,
    /// The conversation that asked.
    pub about: Option<About>,
    pub message: String,
    /// Someone wrote the message into the box.
    pub typed: bool,
    pub model: Option<String>,
    pub context: Option<String>,
    pub navigate: bool,
    pub progress: Option<Progress>,
    /// A look at how far the answer is.
    pub watches: Option<Errand>,
    pub watch_at: Option<Instant>,
    pub watch: bool,
}

/// Whether someone stopped the answer.
#[derive(Default)]
pub(super) enum Stop {
    #[default]
    No,
    Wanted,
    Sent(Errand),
}

impl Pending {
    pub fn stops(&self) -> bool {
        !matches!(self.stop, Stop::No)
    }

    /// What the window says until the host tells more.
    pub fn says(&self) -> Option<&'static str> {
        match self.ticket {
            _ if self.stops() => Some("Stopping"),
            None => Some("Sending"),
            Some(_) => None,
        }
    }
}

impl Geni {
    /// Words that come back stand before what someone writes already.
    pub(super) fn put_before(&mut self, words: &str) {
        self.draft.put_before(words);
        self.skills.edited(&self.draft.text);
    }

    /// Does this in the conversation it belongs to. Someone can look at
    /// another one meanwhile.
    pub(super) fn in_talk(&mut self, about: Option<About>, work: impl FnOnce(&mut Self)) {
        let front = self.talks.front().cloned();
        self.turn_to(about);
        work(self);
        self.turn_to(front);
    }

    /// The host took the question, or says why it did not.
    pub(super) fn settle_question(&mut self, client: &Client) {
        let new = self.pending.as_mut().filter(|one| one.ticket.is_none());
        let Some(pending) = new else {
            return;
        };
        let sent = pending.sent.as_ref();
        let Some(reply) = sent.and_then(|sent| sent.take(client)) else {
            return;
        };
        pending.sent = None;
        let (error, refused) = match reply {
            Ok(Reply::GeniTicket(ticket)) => {
                pending.ticket = Some(ticket);
                return;
            }
            Ok(Reply::Error(error)) => (error, true),
            _ => (
                "Could not start the AI request. Try again.".to_owned(),
                false,
            ),
        };
        let Some(pending) = self.pending.take() else {
            return;
        };
        self.in_talk(pending.about.clone(), |geni| {
            if refused {
                geni.connection_read.again();
                geni.messages.refresh();
            }
            geni.failed_question(pending, error);
        });
    }

    /// The final answer, or None while the model still works on it.
    pub(super) fn look_for_answer(
        &mut self,
        client: &mut Client,
    ) -> Option<std::io::Result<Reply>> {
        let pending = self.pending.as_mut()?;
        let ticket = pending.ticket?;
        let due = pending.looked.is_none_or(|at| at.elapsed() >= AGAIN);
        if pending.sent.is_none() && due && !pending.stops() {
            pending.looked = Some(Instant::now());
            let look = self.line.look(client, Action::GeniAnswer { ticket });
            pending.sent = Some(look);
        }
        let result = pending.sent.as_ref()?.take(client)?;
        pending.sent = None;
        if matches!(result, Ok(Reply::GeniPending)) {
            return None;
        }
        // The host can have done something with the answer.
        client.changed();
        Some(result)
    }

    /// The question returns to the box, so someone can change it.
    pub(super) fn stop_answer(&mut self, client: &mut Client) {
        if let Some(pending) = self.pending.as_mut().filter(|one| !one.stops()) {
            pending.stop = Stop::Wanted;
            self.settle_stop(client);
        }
    }

    /// The host can drop a question only once it has it.
    pub(super) fn settle_stop(&mut self, client: &mut Client) {
        let Some(pending) = self.pending.as_mut() else {
            return;
        };
        if matches!(pending.stop, Stop::Wanted)
            && let Some(ticket) = pending.ticket
        {
            let cancel = self.line.ask(client, Action::GeniCancel { ticket });
            pending.stop = Stop::Sent(cancel);
        }
        let Stop::Sent(cancel) = &pending.stop else {
            return;
        };
        let Some(reply) = cancel.take(client) else {
            return;
        };
        pending.stop = Stop::No;
        let about = pending.about.clone();
        let stopped = matches!(reply, Ok(Reply::Ok));
        let pending = stopped.then(|| self.pending.take()).flatten();
        self.in_talk(about, |geni| match pending {
            Some(pending) if geni.draft.is_empty() => geni.draft.text = pending.message,
            // Someone writes the next question already.
            Some(pending) if pending.typed => geni.put_before(&pending.message),
            Some(_) => {}
            None => geni.prompt_error = Some("Could not stop the answer. Try again.".into()),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up_host::Held;

    const WORDS: &str = "Show my agenda";

    /// The panel right after someone sent a question.
    fn asked(client: &mut Client) -> Geni {
        let mut geni = Geni {
            open: true,
            ..Geni::default()
        };
        let ask = Action::AskGeni {
            history: None,
            messages: Vec::new(),
            context: None,
        };
        geni.pending = Some(Pending {
            ticket: None,
            sent: Some(geni.line.ask(client, ask)),
            looked: None,
            stop: Stop::No,
            about: None,
            message: WORDS.into(),
            typed: true,
            model: None,
            context: None,
            navigate: true,
            progress: None,
            watches: None,
            watch_at: None,
            watch: false,
        });
        geni
    }

    fn host() -> Held {
        Held::start(|action| {
            Some(match action {
                Action::AskGeni { .. } => Reply::GeniTicket(7),
                Action::GeniAnswer { ticket: 7 } => Reply::GeniPending,
                Action::GeniCancel { ticket: 7 } => Reply::Ok,
                other => panic!("unexpected {other:?}"),
            })
        })
    }

    fn says(geni: &Geni) -> Option<&'static str> {
        geni.pending.as_ref().and_then(Pending::says)
    }

    #[test]
    fn a_question_goes_out_once_and_holds_no_frame() {
        let host = host();
        let (mut client, _window) = host.client();
        let mut geni = asked(&mut client);
        for _ in 0..20 {
            assert!(geni.poll_reply(&mut client, "").is_none());
            assert_eq!(says(&geni), Some("Sending"));
        }
        host.hold(false);
        Held::until(|| {
            geni.poll_reply(&mut client, "");
            (host.asked().len() == 3).then_some(())
        });
        assert!(geni.pending.is_some() && says(&geni).is_none());
        assert_eq!(host.asked(), ["AskGeni", "GeniAnswer", "GeniAnswer"]);
    }

    #[test]
    fn a_stop_waits_for_the_question_and_gives_the_words_back() {
        let host = host();
        let (mut client, _window) = host.client();
        let mut geni = asked(&mut client);
        for _ in 0..20 {
            geni.stop_answer(&mut client);
            geni.poll_reply(&mut client, "");
            assert_eq!(says(&geni), Some("Stopping"));
        }
        host.hold(false);
        Held::until(|| {
            geni.poll_reply(&mut client, "");
            geni.pending.is_none().then_some(())
        });
        assert_eq!(geni.draft.text, WORDS);
        assert_eq!(host.asked(), ["AskGeni", "GeniCancel"]);
    }

    #[test]
    fn a_stopped_question_stands_before_what_someone_writes_meanwhile() {
        let host = host();
        let (mut client, _window) = host.client();
        let mut geni = asked(&mut client);
        geni.stop_answer(&mut client);
        geni.draft.text = "And tomorrow?".into();
        host.hold(false);
        Held::until(|| {
            geni.poll_reply(&mut client, "");
            geni.pending.is_none().then_some(())
        });
        assert_eq!(geni.draft.text, format!("{WORDS}\n\nAnd tomorrow?"));
    }

    /// The host has the question already, and goes away while someone writes the
    /// next one.
    #[test]
    fn a_question_comes_back_when_the_host_restarts_before_its_answer() {
        let host = host();
        let (mut client, _window) = host.client();
        for context in [None, Some("another account".to_owned())] {
            let mut geni = asked(&mut client);
            host.hold(false);
            Held::until(|| {
                geni.poll_reply(&mut client, "");
                geni.pending.as_ref()?.ticket
            });
            let changed = context.is_some();
            geni.pending.as_mut().unwrap().context = context;
            geni.draft.text = "And tomorrow?".into();
            geni.host_reconnected();
            assert!(geni.pending.is_none() && geni.prompt_error.is_some());
            // Words for another account need a review first.
            assert_eq!(geni.draft.needs_review(), changed);
            geni.draft.reveal();
            geni.draft.restore();
            assert_eq!(geni.draft.text, format!("{WORDS}\n\nAnd tomorrow?"));
        }
    }

    #[test]
    fn a_refused_question_never_replaces_what_someone_writes_meanwhile() {
        let host = Held::start(|_| Some(Reply::Error("Geni is turned off.".into())));
        let (mut client, _window) = host.client();
        let mut geni = asked(&mut client);
        geni.poll_reply(&mut client, "");
        geni.draft.text = "And tomorrow?".into();
        host.hold(false);
        Held::until(|| {
            geni.poll_reply(&mut client, "");
            geni.pending.is_none().then_some(())
        });
        assert_eq!(geni.draft.text, format!("{WORDS}\n\nAnd tomorrow?"));
        assert_eq!(geni.prompt_error.as_deref(), Some("Geni is turned off."));
        assert_eq!(host.asked(), ["AskGeni"]);
    }
}
