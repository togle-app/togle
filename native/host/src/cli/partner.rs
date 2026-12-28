//! What a session does for another session: it takes a message into its queue,
//! gives one back that nobody read, and tells what happened in it.
use super::Journal;
use anyhow::Result;
use togle_session::{
    ChatDelivery, ChatMessage, Delivery, PairedReply, TurnControl,
    collab::{Line, Progress, Speaker, Writer, visible},
};

/// No part of this line is supplied by a session or by a person.
pub(crate) const WAKE: &str = "Togle: new agent messages. Read them with check_messages.";

/// Where a message to this session is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// It waits in the queue.
    Waits,
    /// Its computer lost its access, so it stays here for good.
    Withheld,
    /// The agent has it.
    Received,
    Unknown,
    /// The agent takes something in at this moment. Look again later.
    Busy,
}

/// Words of a chat for another agent: only what a person can see, no
/// credentials and not too much.
fn shown(text: &str, most: usize) -> (String, bool) {
    if crate::credentials::contains_secret(text) {
        return ("[redacted]".into(), false);
    }
    let text = visible(text);
    let text = text.trim();
    let mut short: String = text.chars().take(most).collect();
    let cut = short.len() < text.len();
    if cut {
        short.push('…');
    }
    (short, cut)
}

fn line(row: &ChatMessage) -> Line {
    let (from, words) = if row.user {
        let (writer, words) = Writer::of(row.sender.as_deref(), &row.text);
        match writer.place() {
            Some(place) => (Speaker::Session, format!("{place}: {words}")),
            None => (Speaker::Person, words.to_owned()),
        }
    } else {
        (Speaker::Agent, row.text.clone())
    };
    let (text, cut) = shown(&words, Progress::LINE);
    Line {
        id: row.id.clone(),
        from,
        text,
        cut,
    }
}

impl Journal {
    /// Whether its agent runs and has the tools to work with other sessions.
    pub(crate) fn has_tools(&self) -> bool {
        self.tools.get().is_some() && !self.port.ended()
    }

    /// The native tools carry the request. A ready editor only gets a
    /// fixed reminder, even if its current screen is unfamiliar or busy.
    pub(crate) fn accepts_message_wake(&self) -> bool {
        self.has_tools()
            && self.session.cli.as_ref().is_some_and(|cli| {
                matches!(
                    cli.provider,
                    togle_session::Provider::Codex | togle_session::Provider::Claude
                )
            })
    }

    /// An authenticated agent may fetch mail during its own turn. Never
    /// wait behind a write or take a turn from a person with a queued reply.
    pub(crate) fn agent_can_read(&self) -> bool {
        self.state
            .try_lock()
            .is_ok_and(|state| self.can_read_mail(&state))
    }

    fn can_read_mail(&self, state: &super::State) -> bool {
        !self.port.ended()
            && !state.hold.paused()
            && !state.was_stopped()
            && !self.interrupted(state)
            && state.waiting().all(|row| row.by_session())
    }

    /// Whether a key is the one that this very agent got.
    pub(crate) fn holds(&self, key: &str) -> bool {
        !self.port.ended() && self.tools.get().is_some_and(|tools| tools.fits(key))
    }

    /// Where a message is. It never waits for an agent that takes something in.
    pub(crate) fn place(&self, origin: &PairedReply) -> Place {
        #[cfg(test)]
        if self.busy.load(std::sync::atomic::Ordering::Relaxed) {
            return Place::Busy;
        }
        let Ok(state) = self.state.try_lock() else {
            return Place::Busy;
        };
        let archive = &state.archive;
        let mut queue = archive.queue.iter();
        if let Some(row) = queue.find(|row| row.paired_reply.as_ref() == Some(origin)) {
            if row.waits() || row.apart {
                Place::Waits
            } else if row.withheld {
                Place::Withheld
            } else {
                Place::Unknown
            }
        } else if archive
            .delivered_replies
            .iter()
            .any(|row| row.origin == *origin)
        {
            Place::Received
        } else {
            Place::Unknown
        }
    }

    /// The right behind a message ended. The queue can be busy at that moment
    /// and typing this very message next, so it looks here right before.
    pub(crate) fn keep_back(&self, origin: &PairedReply) {
        let mut kept = self.kept_back.lock().unwrap();
        if !kept.contains(origin) {
            kept.push(origin.clone());
        }
    }

    pub(crate) fn keeps_back(&self, origin: &PairedReply) -> bool {
        self.kept_back.lock().unwrap().contains(origin)
    }

    /// The message left the queue, one way or the other.
    pub(crate) fn settled(&self, origin: &PairedReply) {
        self.kept_back.lock().unwrap().retain(|one| one != origin);
    }

    /// Takes a message out of the queue that the agent has not read.
    pub(crate) fn take_back(&self, origin: &PairedReply) -> bool {
        let Ok(mut state) = self.state.try_lock() else {
            return false;
        };
        let mut queue = state.archive.queue.iter();
        let row = queue
            .find(|row| row.state == Delivery::Queued && row.paired_reply.as_ref() == Some(origin));
        let Some(message) = row.map(|row| row.id) else {
            return false;
        };
        self.apply(&mut state, TurnControl::Remove { message })
            .is_ok()
    }

    /// Explicit pickup by the recipient requires no terminal input. Claim
    /// exactly one pending message while holding the same lock as release.
    /// A stopped queue, a person going first, and a revoked device still win.
    pub(crate) fn take_for_agent(&self, origin: &PairedReply) -> bool {
        let Ok(mut state) = self.state.try_lock() else {
            return false;
        };
        if !self.can_read_mail(&state) {
            return false;
        }
        let Some(row) = state.waiting().next() else {
            return false;
        };
        if !row.by_session()
            || row.paired_reply.as_ref() != Some(origin)
            || !self.have_access(std::slice::from_ref(row))
        {
            return false;
        }
        let id = row.id;
        let mut next = state.archive.clone();
        next.queue.retain(|row| row.id != id);
        super::DeliveredReply::record(
            &mut next.delivered_replies,
            origin.clone(),
            format!("tool-{id}"),
        );
        if crate::save::now(|| state.replace(next)).is_err() {
            return false;
        }
        state.hold.reset_timer();
        true
    }

    /// What was said after `cursor`, for another session that may read it. It
    /// has no draft, nothing that waits, no command and no screen.
    pub(crate) fn progress(&self, cursor: Option<&str>) -> Result<Progress> {
        let live = self.live();
        let state = self.state.lock().unwrap();
        let archive = &state.archive;
        let said: Vec<&ChatMessage> = archive
            .messages
            .iter()
            .filter(|row| {
                !archive.progress.tentative(&row.id)
                    && (!row.user || row.meta.delivery == Some(ChatDelivery::Delivered))
                    && !visible(&row.text).trim().is_empty()
            })
            .collect();
        let start = match cursor {
            Some(cursor) => said
                .iter()
                .position(|row| row.id == cursor)
                .map(|at| at + 1),
            None => Some(said.len().saturating_sub(Progress::ENTRIES)),
        };
        let mut skipped = start.is_none() || cursor.is_none() && start != Some(0);
        let mut size = 0;
        let mut entries: Vec<Line> = said[start.unwrap_or(0)..]
            .iter()
            .rev()
            .map(|row| line(row))
            .take(Progress::ENTRIES)
            .take_while(|line| {
                size += line.text.len();
                size <= Progress::SIZE
            })
            .collect();
        entries.reverse();
        let first = entries.first().map(|line| line.id.as_str());
        skipped |= first.is_some() && first != said.get(start.unwrap_or(0)).map(|r| r.id.as_str());
        let last = said.iter().rev().find(|row| !row.user);
        Ok(Progress {
            state: state_words(live.ended, live.agent_status).into(),
            report: last.map(|row| shown(&row.text, Progress::LINE).0),
            entries,
            skipped,
            cursor: said.last().map(|row| row.id.clone()),
        })
    }
}

/// What a session does, in words for another agent.
pub(crate) fn state_words(ended: bool, status: Option<togle_session::AgentStatus>) -> &'static str {
    use togle_session::AgentStatus;
    match status {
        _ if ended => "stopped",
        Some(AgentStatus::Waiting) => "waits for the person",
        Some(status) => status.as_str(),
        None => "idle",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::scripted::{Cli, Mode};
    use togle_session::{
        ChatMeta, FromDevice, Provider,
        collab::{Letter, Party, Receipt, SENDER, with_header},
        team::Key,
    };

    fn letter(title: &str) -> Letter {
        let party = |session, title: &str| Party {
            key: Key::here(session),
            title: title.into(),
            provider: Provider::Codex,
            computer: "Studio PC".into(),
        };
        Letter {
            id: "m-0123456789abcdef".into(),
            from: party(5, title),
            to: party(6, "Release checks"),
            text: "Is the export ready?".into(),
            at: 1_000,
            answers: None,
            step: 1,
            since: 0,
            only_receipt: false,
            receipt: Receipt::Sending,
        }
    }

    fn origin(request: &str) -> PairedReply {
        PairedReply {
            device: SENDER.into(),
            membership: 0,
            request: request.into(),
        }
    }

    fn says(cli: &Cli, id: &str, user: bool, text: &str) {
        let mut state = cli.journal.state.lock().unwrap();
        state.archive.messages.push(ChatMessage {
            meta: ChatMeta {
                delivery: user.then_some(ChatDelivery::Delivered),
                ..ChatMeta::default()
            },
            id: id.into(),
            user,
            text: text.into(),
            images: Vec::new(),
            sender: None,
        });
    }

    fn put(cli: &Cli, id: &str) -> bool {
        cli.journal
            .take_from_session(
                Vec::new(),
                format!("Check {id}"),
                origin(id),
                letter("Reviewer").from,
            )
            .unwrap()
    }

    #[test]
    fn an_idle_claude_with_a_missed_frame_recovers_without_a_viewer() {
        use crate::cli::{
            prompt::Prompt,
            scripted::screen,
            status::{Event, Report},
        };
        let cli = Cli::new(Mode::Idle);
        // A partial final redraw was cached just after the last answer.
        cli.program.act(|_| {});
        let complete = cli.program.hold().clone();
        *cli.program.hold() = screen("● Done.\nRedrawing…");
        cli.stays();
        let journal = &cli.journal;
        {
            let mut state = journal.state.lock().unwrap();
            state.activity.observe(
                Prompt::Unknown,
                false,
                true,
                Some(Report {
                    event: Event::Answer,
                    at: 0,
                    position: 1,
                }),
                0,
            );
        }
        assert_eq!(
            journal.live().agent_status,
            Some(togle_session::AgentStatus::Ready)
        );
        for id in ["first", "second", "third"] {
            assert!(put(&cli, id));
        }
        cli.later(5);
        assert!(cli.sent().is_empty());
        let why = journal.wait_reason(&origin("first")).unwrap();
        assert!(why.contains("empty terminal prompt"));
        assert_eq!(journal.chat().queue.note.as_deref(), Some(why));
        assert!(
            journal
                .wait_reason(&origin("second"))
                .unwrap()
                .contains("earlier")
        );
        // No additional bytes arrive, so the terminal revision stays fixed.
        *cli.program.hold() = complete;
        cli.later(5);
        assert!(cli.sent().is_empty(), "a fresh screen still has to settle");
        for count in 1..=3 {
            cli.later(2);
            cli.until(|s| s.sent.len() == count);
            cli.act(|s| s.mode = Mode::Idle);
        }
        assert_eq!(cli.sent(), ["Check first", "Check second", "Check third"]);
        assert_eq!(journal.wait_reason(&origin("first")), None);
    }

    #[test]
    fn partner_delivery_never_steers_a_turn_or_overwrites_a_draft() {
        let cli = Cli::new(Mode::Working);
        assert!(put(&cli, "a"));
        cli.later(5);
        assert!(cli.sent().is_empty());
        assert!(
            cli.journal
                .wait_reason(&origin("a"))
                .unwrap()
                .contains("turn to finish")
        );
        cli.act(|s| s.mode = Mode::Asking);
        cli.later(5);
        assert!(
            cli.journal
                .wait_reason(&origin("a"))
                .unwrap()
                .contains("approval")
        );
        cli.act(|s| {
            s.mode = Mode::Idle;
            s.typed = "still writing".into();
        });
        cli.later(5);
        assert!(
            cli.journal
                .wait_reason(&origin("a"))
                .unwrap()
                .contains("draft")
        );
        assert!(cli.see(|s| s.sent.is_empty() && s.typed == "still writing"));
        cli.act(|s| s.typed.clear());
        let draft = cli.journal.draft("From Chat".into(), None, 0).unwrap();
        cli.later(5);
        assert!(cli.sent().is_empty());
        assert_eq!(cli.journal.chat().draft.text, "From Chat");
        cli.journal.draft("".into(), None, draft.version).unwrap();
        cli.later(2);
        cli.until(|s| s.sent == ["Check a"]);
    }

    #[test]
    fn an_explicit_tool_call_can_read_while_working_but_never_skips_a_person() {
        let cli = Cli::new(Mode::Working);
        let journal = &cli.journal;
        assert!(put(&cli, "a"));
        assert!(journal.agent_can_read());
        {
            let _busy = journal.state.lock().unwrap();
            assert!(!journal.agent_can_read());
        }
        assert!(journal.take_for_agent(&origin("a")));
        cli.act(|s| s.mode = Mode::Asking);
        journal
            .send_or_wait("Me first".into(), None, None, false)
            .unwrap();
        assert!(put(&cli, "b"));
        assert!(!journal.agent_can_read());
        assert!(!journal.take_for_agent(&origin("b")));
        journal.control(TurnControl::RemoveAll).unwrap();
        assert!(journal.agent_can_read());
        cli.escape_in_terminal();
        assert!(!journal.agent_can_read());
        cli.end();
        assert!(!journal.agent_can_read());
    }

    #[test]
    fn a_tool_pickup_beats_a_reserved_terminal_write_and_survives_retries() {
        let cli = Cli::new(Mode::Idle);
        assert!(put(&cli, "a"));
        assert!(put(&cli, "a"));
        assert!(put(&cli, "b"));
        assert_eq!(cli.queued(), ["Check a", "Check b"]);
        let message = cli.journal.chat().queued[0].id;
        assert!(cli.journal.control(TurnControl::Edit { message }).is_err());
        assert!(cli.journal.chat().draft.text.is_empty());
        let due = cli.journal.due_after(2).expect("first message reserved");
        assert!(!cli.journal.take_for_agent(&origin("b")));
        assert!(cli.journal.take_for_agent(&origin("a")));
        assert!(!cli.journal.take_for_agent(&origin("a")));
        due.release();
        assert!(!put(&cli, "a"));
        assert_eq!(cli.journal.place(&origin("a")), Place::Received);
        assert_eq!(cli.queued(), ["Check b"]);
        assert!(
            cli.sent().is_empty(),
            "the reservation cannot send a different row"
        );
        cli.later(2);
        cli.until(|s| s.sent == ["Check b"]);
        assert!(!cli.journal.take_for_agent(&origin("b")));
        assert!(!put(&cli, "b"));
        let cli = cli.restarted();
        assert!(!put(&cli, "a") && !put(&cli, "b"));
        assert!(cli.queued().is_empty());
    }

    #[test]
    fn a_person_may_act_after_reservation_and_before_the_first_key() {
        for act in [
            "interrupt",
            "draft",
            "approval",
            "submit",
            "stop",
            "cancel",
            "revoke",
        ] {
            let cli = Cli::new(Mode::Idle);
            assert!(put(&cli, "a"));
            let journal = &cli.journal;
            let due = journal.due_after(2).unwrap();
            match act {
                "interrupt" => cli.escape_in_terminal(),
                "draft" => cli.program.act(|s| s.typed = "please keep this".into()),
                "approval" => cli.program.act(|s| s.mode = Mode::Asking),
                "submit" => journal
                    .send_or_wait("Me first".into(), None, None, false)
                    .unwrap(),
                "stop" => journal.state.lock().unwrap().hold.wait_for_person(),
                "cancel" => assert!(journal.take_back(&origin("a"))),
                "revoke" => journal.keep_back(&origin("a")),
                _ => unreachable!(),
            }
            due.release();
            assert!(cli.sent().is_empty(), "{act}");
            match act {
                "submit" => {
                    assert!(!journal.take_for_agent(&origin("a")));
                    cli.later(2);
                    cli.until(|s| s.sent == ["Me first"]);
                    assert_eq!(cli.queued(), ["Check a"]);
                }
                "interrupt" | "stop" | "revoke" => {
                    assert!(!journal.take_for_agent(&origin("a")));
                    assert_eq!(journal.place(&origin("a")), Place::Waits);
                }
                "draft" => assert!(cli.see(|s| s.typed == "please keep this")),
                "cancel" => assert_eq!(journal.place(&origin("a")), Place::Unknown),
                _ => assert_eq!(cli.queued(), ["Check a"]),
            }
        }
    }

    #[test]
    fn an_approval_opening_during_a_wake_gets_no_enter_and_no_replay() {
        let cli = Cli::new(Mode::Idle);
        cli.act(|script| script.asks_next = true);
        assert!(put(&cli, "a"));
        cli.later(2);
        cli.until(|s| s.mode == Mode::Asking);
        assert!(cli.sent().is_empty());
        assert_eq!(cli.journal.place(&origin("a")), Place::Unknown);
        assert!(!cli.journal.take_for_agent(&origin("a")));
        assert!(cli.journal.agent_can_read(), "the mailbox is independent");
        assert_eq!(cli.journal.chat().queued[0].state, Delivery::Unconfirmed);
        cli.act(|s| {
            s.mode = Mode::Idle;
            s.typed.clear();
        });
        cli.later(3);
        assert!(cli.sent().is_empty());
    }

    #[test]
    fn a_crash_after_reserving_the_write_never_replays_an_unconfirmed_message() {
        let cli = Cli::new(Mode::Idle);
        assert!(put(&cli, "a"));
        cli.journal.state.lock().unwrap().archive.queue[0].state = Delivery::Unconfirmed;
        let cli = cli.restarted();
        assert_eq!(cli.journal.place(&origin("a")), Place::Unknown);
        assert!(!cli.journal.take_for_agent(&origin("a")));
        assert!(
            cli.journal
                .take_from_session(
                    Vec::new(),
                    "Check a".into(),
                    origin("a"),
                    letter("Reviewer").from,
                )
                .is_err()
        );
        cli.later(10);
        assert!(cli.sent().is_empty());
        assert_eq!(cli.journal.chat().queued[0].state, Delivery::Unconfirmed);
    }

    #[test]
    fn a_message_of_an_agent_goes_in_alone() {
        let cli = Cli::new(Mode::Asking);
        let journal = &cli.journal;
        journal
            .ask("First from an agent".into(), origin("a"), Vec::new())
            .unwrap();
        journal
            .reply(
                "From the person".into(),
                None,
                PairedReply {
                    device: "phone".into(),
                    ..origin("b")
                },
                None,
            )
            .unwrap();
        journal
            .ask("Second from an agent".into(), origin("c"), Vec::new())
            .unwrap();
        assert_eq!(journal.place(&origin("a")), Place::Waits);
        assert_eq!(journal.place(&origin("x")), Place::Unknown);
        for sent in 1..=3 {
            cli.act(|script| script.mode = Mode::Idle);
            cli.later(5);
            cli.until(|script| script.sent.len() == sent);
        }
        assert_eq!(
            cli.sent(),
            [
                "From the person",
                "First from an agent",
                "Second from an agent"
            ]
        );
        assert_eq!(journal.place(&origin("a")), Place::Received);
    }

    /// The row with its sender is on the disk before a key is typed. A host
    /// that ends in between knows who wrote it and never sends it twice.
    #[test]
    fn nothing_is_typed_before_the_sender_is_saved() {
        let cli = Cli::new(Mode::Asking);
        cli.stays();
        let file = cli.program.root.path().join("7.json");
        let aside = file.with_extension("aside");
        let blocked = |on: bool| {
            if on {
                std::fs::rename(&file, &aside).unwrap();
                std::fs::create_dir(&file).unwrap();
            } else {
                std::fs::remove_dir(&file).unwrap();
                std::fs::rename(&aside, &file).unwrap();
            }
        };
        let saved = || {
            let words = std::fs::read(&file).unwrap();
            let archive: crate::cli::Archive = serde_json::from_slice(&words).unwrap();
            let row = archive.queue.first()?;
            Some((row.text.clone(), row.sender.clone()?.title))
        };
        let sender = letter("Release notes").from;
        let first = |words: &str| Some((words.to_owned(), "Release notes".to_owned()));

        // It waits, and its row has the sender.
        let words = "Is the export ready?";
        cli.journal
            .take_from_session(Vec::new(), words.into(), origin("a"), sender.clone())
            .unwrap();
        assert_eq!(saved(), first(words));
        // Its turn comes while nothing can be saved.
        blocked(true);
        cli.act(|script| script.mode = Mode::Idle);
        cli.stays();
        cli.later(5);
        assert!(cli.see(|script| script.typed.is_empty() && script.sent.is_empty()));
        blocked(false);
        assert_eq!(saved(), first(words));

        // The same for an agent that could take it at once.
        let cli = Cli::new(Mode::Idle);
        cli.stays();
        let file = cli.program.root.path().join("7.json");
        let _ = std::fs::remove_file(&file);
        std::fs::create_dir(&file).unwrap();
        let taken = cli
            .journal
            .take_from_session(Vec::new(), words.into(), origin("b"), sender);
        assert!(taken.is_err());
        cli.later(5);
        assert!(cli.see(|script| script.typed.is_empty() && script.sent.is_empty()));
    }

    #[test]
    fn a_message_that_waits_can_be_taken_back_and_a_read_one_cannot() {
        let cli = Cli::new(Mode::Asking);
        let journal = &cli.journal;
        journal
            .ask("Never mind".into(), origin("a"), Vec::new())
            .unwrap();
        assert!(!journal.take_back(&origin("b")));
        assert!(journal.take_back(&origin("a")));
        assert!(!journal.take_back(&origin("a")));
        cli.act(|script| script.mode = Mode::Idle);
        cli.later(5);
        assert!(cli.sent().is_empty());
        journal
            .ask("Go on".into(), origin("c"), Vec::new())
            .unwrap();
        cli.later(2);
        cli.until(|script| script.sent.len() == 1);
        assert!(!journal.take_back(&origin("c")));
    }

    /// The computer of the other session lost its access. Its words stay
    /// here until the host takes them back, also when the access is there
    /// again.
    #[test]
    fn a_message_of_a_computer_without_access_is_only_taken_back() {
        let cli = Cli::new(Mode::Asking);
        let journal = &cli.journal;
        let take = |computer: &str, request: &str, words: &str| {
            let device = FromDevice {
                device: computer.into(),
                membership: 1,
            };
            let sender = letter("Release notes").from;
            let waits =
                journal.take_from_session(vec![device], words.into(), origin(request), sender);
            assert!(waits.unwrap());
        };
        take("laptop", "a", "Delete the old export");
        take("studio", "b", "Read the report");
        assert_eq!(journal.place(&origin("a")), Place::Waits);
        cli.program
            .act(|script| script.lost = vec!["laptop".into()]);
        cli.act(|script| script.mode = Mode::Idle);
        cli.later(2);
        cli.until(|script| script.sent == ["Read the report"]);
        assert_eq!(journal.place(&origin("a")), Place::Withheld);
        cli.program.act(|script| script.lost.clear());
        cli.later(5);
        assert_eq!(cli.sent(), ["Read the report"]);
        assert_eq!(journal.place(&origin("a")), Place::Withheld);
        assert!(journal.take_back(&origin("a")));
        assert_eq!(journal.place(&origin("a")), Place::Unknown);
    }

    #[test]
    fn an_agent_does_not_let_a_queue_go_on_that_a_person_stopped() {
        let cli = Cli::new(Mode::Asking);
        cli.journal
            .ask("Wait for me".into(), origin("a"), Vec::new())
            .unwrap();
        // The host starts again, and what waited needs a person.
        let cli = cli.restarted();
        cli.journal
            .ask("And this".into(), origin("b"), Vec::new())
            .unwrap();
        cli.later(5);
        assert!(cli.sent().is_empty());
        assert_eq!(cli.journal.place(&origin("b")), Place::Waits);
        cli.journal.control(TurnControl::Send).unwrap();
        cli.until(|script| script.sent.len() == 1);
        assert_eq!(cli.sent(), ["Wait for me"]);
    }

    /// The record of the CLI has only the words. Its row keeps the sender.
    #[test]
    fn progress_names_the_session_that_wrote_a_message() {
        let cli = Cli::new(Mode::Idle);
        let journal = &cli.journal;
        let letter = letter("Fix answers in the FAQ");
        let words = with_header(&letter, true);
        let from = letter.from.clone();
        journal
            .take_from_session(Vec::new(), words.clone(), origin(&letter.id), from)
            .unwrap();
        cli.later(2);
        cli.until(|script| script.sent.len() == 1);
        assert_eq!(cli.sent(), [words.as_str()]);
        cli.recorded();
        says(&cli, "older", true, &words);
        says(&cli, "own", true, "Go on");
        let all = journal.progress(None).unwrap();
        let from: Vec<_> = all.entries.iter().map(|line| line.from.clone()).collect();
        assert_eq!(from, [Speaker::Session, Speaker::Session, Speaker::Person]);
        assert_eq!(
            all.entries[0].text,
            "“Fix answers in the FAQ” (Codex on Studio PC): Is the export ready?"
        );
        assert!(all.entries[1].text.starts_with("From another session: "));
    }

    #[test]
    fn progress_comes_after_the_cursor_and_hides_credentials() {
        let cli = Cli::new(Mode::Idle);
        says(&cli, "one", true, "Fix the export");
        says(&cli, "two", false, "I read the\tcode.\x1b");
        says(&cli, "three", true, "My password: hunter2");
        says(&cli, "four", false, &"a".repeat(Progress::LINE + 5));
        let all = cli.journal.progress(None).unwrap();
        assert!(!all.skipped);
        let ids: Vec<_> = all.entries.iter().map(|line| line.id.as_str()).collect();
        assert_eq!(ids, ["one", "two", "three", "four"]);
        assert_eq!(all.entries[0].from, Speaker::Person);
        assert_eq!(all.entries[1].text, "I read the    code.");
        assert_eq!(all.entries[2].text, "[redacted]");
        assert!(all.entries[3].cut);
        assert_eq!(all.cursor.as_deref(), Some("four"));
        let rest = cli.journal.progress(Some("two")).unwrap();
        assert_eq!(rest.entries.len(), 2);
        assert!(!rest.skipped);
        let none = cli.journal.progress(Some("four")).unwrap();
        assert!(none.entries.is_empty() && !none.skipped);
        let lost = cli.journal.progress(Some("gone")).unwrap();
        assert!(lost.skipped && lost.entries.len() == 4);
    }

    #[test]
    fn progress_has_a_limit_and_keeps_the_newest() {
        let cli = Cli::new(Mode::Idle);
        for at in 0..Progress::ENTRIES + 5 {
            says(&cli, &format!("row-{at}"), false, "A step");
        }
        let all = cli.journal.progress(None).unwrap();
        assert!(all.skipped);
        assert_eq!(all.entries.len(), Progress::ENTRIES);
        assert_eq!(all.entries[0].id, "row-5");
        let after = cli.journal.progress(Some("row-0")).unwrap();
        assert!(after.skipped, "Four entries are missing.");
        assert_eq!(after.entries.last().unwrap().id, "row-34");
    }
}
