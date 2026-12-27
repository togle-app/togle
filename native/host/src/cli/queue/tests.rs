use super::super::scripted::{Cli, Mode};
use super::*;
use togle_session::Quote;

impl Cli {
    fn say(&self, text: &str) -> Result<()> {
        self.journal.send_or_wait(text.into(), None, None, false)
    }

    fn control(&self, control: TurnControl) -> Result<Option<Draft>> {
        self.journal.control(control)
    }
}

#[test]
fn update_confirmation_rechecks_the_live_prompt() {
    for mode in [Mode::Working, Mode::Asking] {
        let cli = Cli::new(Mode::Idle);
        cli.journal.check_update_idle().unwrap();
        // The screen changes after review, without a Chat or List poll.
        cli.program.act(|script| script.mode = mode);
        assert!(cli.journal.check_update_idle().is_err());
        cli.act(|script| script.mode = Mode::Idle);
        cli.journal.check_update_idle().unwrap();
        cli.program.act(|script| script.typed = "unfinished".into());
        assert!(cli.journal.check_update_idle().is_err());
        assert!(cli.sent().is_empty());
    }
}

#[test]
fn an_async_question_blocks_an_update_even_at_an_empty_prompt() {
    use serde_json::json;
    use togle_session::codex_questions::Questions;
    let cli = Cli::new(Mode::Idle);
    let mut questions = Questions::default();
    let input = json!({"questions":[{"title":"Which folder?"}]});
    questions.record(
        &json!({"type":"response_item","payload":{
            "type":"function_call","name":"request_user_input_async","call_id":"call_one",
            "arguments":input.to_string()}}),
        "main",
    );
    cli.requests.codex(questions.pending());
    let reason = cli.journal.check_update_idle().unwrap_err();
    assert!(reason.to_string().contains("waiting for an answer"));
    assert!(cli.requests.asks());
    cli.requests.codex(&[]);
    cli.journal.check_update_idle().unwrap();
}

#[test]
fn update_review_preserves_the_queue_drafts_and_in_progress_writes() {
    let cli = Cli::new(Mode::Asking);
    cli.say("Keep this message").unwrap();
    cli.act(|script| script.mode = Mode::Idle);
    let journal = &cli.journal;
    let reason = journal.check_update_idle().unwrap_err();
    assert!(reason.to_string().contains("queued messages"));
    assert_eq!(cli.queued(), ["Keep this message"]);
    cli.control(TurnControl::RemoveAll).unwrap();
    journal.check_update_idle().unwrap();
    let quote = Quote::from_visible_text("Earlier reply");
    let draft = journal.draft(String::new(), quote, 0).unwrap();
    let reason = journal.check_update_idle().unwrap_err();
    assert!(reason.to_string().contains("unsent draft"));
    let draft = journal.draft("Unsent".into(), None, draft.version).unwrap();
    assert!(journal.check_update_idle().is_err());
    journal.draft(String::new(), None, draft.version).unwrap();
    journal.check_update_idle().unwrap();
    let _writing = journal.state.lock().unwrap();
    assert!(journal.check_update_idle().is_err());
}

#[test]
fn an_agent_at_its_prompt_gets_a_message_at_once() {
    let cli = Cli::new(Mode::Idle);
    assert!(!cli.journal.chat().queue.holds);
    cli.say("Review the export").unwrap();
    cli.until(|script| script.sent == ["Review the export"]);
    let chat = cli.journal.chat();
    assert!(chat.queued.is_empty() && chat.working);
    assert_eq!(chat.messages.len(), 1);
    assert!(!chat.messages[0].meta.delivered());
}

#[test]
fn a_reserved_followup_holds_only_its_session_and_releases_after_failure() {
    let cli = Cli::new(Mode::Working);
    let outgoing = cli.journal.outgoing().unwrap();
    assert!(cli.journal.outgoing().is_err());
    // Simulate the editor holding state during the echo/Enter exchange.
    // Reads of the sidebar and the other pane must still return.
    {
        let _editor = cli.journal.state.lock().unwrap();
        assert!(cli.journal.live().working);
        assert!(cli.journal.chat().working);
        assert!(cli.journal.thread().is_none());
        assert!(cli.journal.attention().is_none());
        let other = Cli::new(Mode::Working);
        other
            .journal
            .outgoing()
            .unwrap()
            .send("On another terminal".into(), None, None, false)
            .unwrap();
        other.until(|s| s.sent == ["On another terminal"]);
    }
    assert!(
        outgoing
            .send("Stale draft".into(), Some(42), None, false)
            .is_err()
    );
    assert!(cli.sent().is_empty());
    cli.journal
        .outgoing()
        .unwrap()
        .send("Use the right session".into(), None, None, false)
        .unwrap();
    cli.until(|s| s.sent == ["Use the right session"]);
    assert_eq!(cli.journal.state.lock().unwrap().archive.messages.len(), 1);
}

#[test]
fn reserving_a_followup_never_confirms_or_hides_an_existing_prompt() {
    let cli = Cli::new(Mode::Asking);
    cli.stays();
    let notice = cli.journal.attention().unwrap();
    let sending = cli.journal.outgoing().unwrap();
    assert_eq!(cli.journal.attention(), Some(notice));
    let chat = cli.journal.chat();
    assert!(chat.asks.is_some() && !chat.ready && !chat.queue.accepts);
    assert!(cli.sent().is_empty());
    drop(sending);
    assert_eq!(cli.journal.attention(), Some(notice));
}

#[test]
fn a_working_agent_gets_a_message_through_its_box() {
    let cli = Cli::new(Mode::Working);
    let text = "Use the new names.\n\nKeep the old ones as aliases.";
    cli.say(text).unwrap();
    cli.until(|script| script.sent == [text]);
    assert!(cli.queued().is_empty());
    // One or two letters could answer a question that comes up meanwhile.
    cli.say("ok").unwrap();
    assert_eq!(cli.queued(), ["ok"]);
    cli.later(2);
    assert_eq!(cli.sent().len(), 1);
    cli.act(|script| script.mode = Mode::Idle);
    cli.later(2);
    cli.until(|script| script.sent.len() == 2);
    assert_eq!(cli.sent()[1], "ok");
}

#[test]
fn enter_never_answers_a_question_that_came_up_while_typing() {
    let cli = Cli::new(Mode::Working);
    cli.act(|script| script.asks_next = true);
    let error = cli.say("Delete the old folder too").unwrap_err();
    assert!(error.is::<super::super::messages::Typed>());
    assert!(cli.sent().is_empty());
    cli.stays();
    let chat = cli.journal.chat();
    assert!(chat.queued.is_empty() && chat.messages.is_empty());
    assert!(chat.asks.is_some());
}

#[test]
fn a_box_that_does_not_show_the_words_gets_no_enter() {
    let cli = Cli::new(Mode::Working);
    cli.act(|script| script.blind = true);
    let error = cli.say("Rename the module").unwrap_err();
    assert!(error.is::<super::super::messages::Typed>());
    assert!(cli.sent().is_empty());
}

#[test]
fn messages_wait_for_an_answer_and_go_in_together() {
    let cli = Cli::new(Mode::Working);
    cli.act(|script| script.mode = Mode::Asking);
    assert!(cli.journal.chat().queue.holds);
    cli.say("First").unwrap();
    cli.later(2);
    assert!(cli.sent().is_empty());
    cli.act(|script| script.mode = Mode::Idle);
    // A new message does not overtake the ones that wait.
    cli.say("Second").unwrap();
    assert_eq!(cli.queued(), ["First", "Second"]);
    // The prompt can show for a moment between two steps.
    cli.journal.pass_on();
    assert!(cli.sent().is_empty());
    cli.later(2);
    cli.until(|script| script.sent == ["First\n\nSecond"]);
    assert_eq!(cli.journal.chat().messages.len(), 1);
}

#[test]
fn stop_presses_the_key_once_and_keeps_what_waits() {
    let cli = Cli::new(Mode::Idle);
    assert!(cli.control(TurnControl::Stop).is_err());
    assert_eq!(cli.see(|script| script.stops), 0);
    cli.act(|script| {
        script.mode = Mode::Working;
        script.stubborn = true;
    });
    cli.say("ok").unwrap();
    cli.control(TurnControl::Stop).unwrap();
    cli.until(|script| script.stops == 1);
    assert!(cli.journal.chat().queue.stopping);
    // A second Escape opens another menu of the program.
    cli.control(TurnControl::Stop).unwrap();
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(cli.see(|script| script.stops), 1);
    cli.act(|script| script.mode = Mode::Idle);
    cli.later(2);
    let chat = cli.journal.chat();
    assert!(chat.queue.paused && !chat.queue.stopping && cli.sent().is_empty());
    cli.control(TurnControl::Send).unwrap();
    cli.until(|script| script.sent == ["ok"]);
    assert!(!cli.journal.chat().queue.paused);
}

#[cfg(feature = "reach-setup")]
#[test]
fn a_late_stop_from_another_device_leaves_the_next_turn_alone() {
    let cli = Cli::new(Mode::Working);
    let turn = || cli.journal.chat().queue.turn.unwrap();
    let first = turn();
    cli.act(|script| script.mode = Mode::Idle);
    cli.act(|script| script.mode = Mode::Working);
    let second = turn();
    assert_ne!(first, second);
    let late = |turn: Option<&str>, asked| {
        let refused = cli.journal.stop_turn(turn, asked).unwrap_err();
        assert_eq!(refused.to_string(), super::super::turns::OVER);
    };
    late(Some(&first), u64::MAX);
    // An earlier version names no turn. It pressed before this one began.
    late(None, second.parse::<u64>().unwrap() - 1);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(cli.see(|script| script.stops), 0);

    cli.journal.stop_turn(Some(&second), 0).unwrap();
    cli.until(|script| script.stops == 1 && script.mode == Mode::Idle);
    // Another press came after the first one ended the turn.
    cli.journal.stop_turn(Some(&second), 0).unwrap();
    cli.later(3);
    assert!(cli.journal.stop_turn(Some(&second), 0).is_err());
    assert_eq!(cli.see(|script| script.stops), 1);
}

#[cfg(feature = "reach-setup")]
#[test]
fn a_device_with_an_earlier_version_still_stops_the_turn_it_sees() {
    let cli = Cli::new(Mode::Working);
    let now = super::super::transcript::now();
    cli.journal.stop_turn(None, now).unwrap();
    cli.until(|script| script.stops == 1);
}

#[test]
fn an_interrupting_message_goes_in_first_and_alone() {
    let cli = Cli::new(Mode::Working);
    cli.say("ok").unwrap();
    let journal = &cli.journal;
    journal
        .send_or_wait("Do this instead".into(), None, None, true)
        .unwrap();
    cli.until(|script| script.stops == 1 && script.mode == Mode::Idle);
    journal.pass_on();
    cli.until(|script| script.sent == ["Do this instead"]);
    assert_eq!(cli.queued(), ["ok"]);
    cli.act(|script| script.mode = Mode::Idle);
    cli.later(2);
    cli.until(|script| script.sent.len() == 2);
}

#[test]
fn an_agent_that_does_not_stop_gets_nothing() {
    let cli = Cli::new(Mode::Working);
    cli.act(|script| script.stubborn = true);
    let journal = &cli.journal;
    journal
        .send_or_wait("Do this instead".into(), None, None, true)
        .unwrap();
    cli.until(|script| script.stops == 1);
    cli.later(9);
    let queue = journal.chat().queue;
    assert!(queue.paused);
    assert!(queue.note.unwrap().contains("has not stopped yet"));
    assert_eq!(cli.queued(), ["Do this instead"]);
    assert!(cli.sent().is_empty());
}

#[test]
fn someone_who_stops_the_agent_in_its_terminal_stops_the_queue() {
    let cli = Cli::new(Mode::Working);
    cli.say("ok").unwrap();
    cli.escape_in_terminal();
    cli.act(|script| script.mode = Mode::Idle);
    cli.later(2);
    cli.later(2);
    assert!(cli.sent().is_empty());
    assert!(cli.journal.chat().queue.paused);
    // The next words let it go on.
    cli.say("Go on").unwrap();
    cli.later(2);
    cli.until(|script| script.sent == ["ok\n\nGo on"]);
}

#[test]
fn a_restarted_host_asks_before_it_sends_what_waited() {
    let cli = Cli::new(Mode::Working);
    cli.say("ok").unwrap();
    let cli = cli.restarted();
    assert_eq!(cli.queued(), ["ok"]);
    cli.later(2);
    assert!(cli.sent().is_empty() && cli.journal.chat().queue.paused);
    cli.control(TurnControl::RemoveAll).unwrap();
    assert!(cli.queued().is_empty());
}

#[test]
fn a_waiting_message_goes_back_into_an_empty_draft() {
    let cli = Cli::new(Mode::Working);
    cli.act(|script| script.mode = Mode::Asking);
    let quote = Quote::from_visible_text("Which one?");
    let journal = &cli.journal;
    journal
        .send_or_wait("The blue one".into(), None, quote.clone(), false)
        .unwrap();
    let message = journal.chat().queued[0].id;
    let draft = cli.control(TurnControl::Edit { message }).unwrap().unwrap();
    assert_eq!((draft.text.as_str(), draft.quote), ("The blue one", quote));
    assert!(cli.queued().is_empty());
    cli.say("Another").unwrap();
    let message = journal.chat().queued[0].id;
    // The first one is still in the draft.
    assert!(cli.control(TurnControl::Edit { message }).is_err());
    cli.control(TurnControl::Remove { message }).unwrap();
    assert!(cli.control(TurnControl::Remove { message }).is_err());
}

#[test]
fn a_full_queue_takes_no_more() {
    let cli = Cli::new(Mode::Working);
    cli.act(|script| script.mode = Mode::Asking);
    for index in 0..MOST {
        assert!(cli.journal.chat().queue.accepts);
        cli.say(&format!("Message {index}")).unwrap();
    }
    assert!(!cli.journal.chat().queue.accepts);
    let error = cli.say("One more").unwrap_err();
    assert_eq!(error.to_string(), PairedQueue::FULL);
    assert_eq!(cli.queued().len(), MOST);
}

#[cfg(feature = "reach-setup")]
#[test]
fn another_device_hears_what_became_of_its_message() {
    let origin = |request: &str| PairedReply {
        device: "phone".into(),
        membership: 1,
        request: request.into(),
    };
    let cli = Cli::new(Mode::Working);
    let journal = &cli.journal;
    let send = |text: &str, id: &str| journal.reply(text.into(), None, origin(id), None);
    assert!(!send("Use the new names", "a").unwrap());
    cli.until(|script| script.sent.len() == 1);
    cli.act(|script| script.mode = Mode::Asking);
    assert!(send("And the docs", "b").unwrap());
    assert!(send("Then the tests", "c").unwrap());
    let waits = ["a", "b", "c", "d"].map(|id| journal.waits(&origin(id)));
    assert_eq!(waits, [Some(false), Some(true), Some(true), None]);

    let queue = journal.paired_queue().unwrap();
    assert!(queue.valid() && !queue.can_send);
    assert_eq!(queue.messages, ["And the docs", "Then the tests"]);
    journal
        .change_paired_queue(&queue.revision, Some(0))
        .unwrap();
    // It named a list that has changed since.
    assert!(
        journal
            .change_paired_queue(&queue.revision, Some(0))
            .is_err()
    );
    assert_eq!(cli.queued(), ["Then the tests"]);
    assert_eq!(journal.waits(&origin("b")), None);

    cli.act(|script| script.mode = Mode::Idle);
    let queue = journal.paired_queue().unwrap();
    assert!(queue.can_send);
    journal.change_paired_queue(&queue.revision, None).unwrap();
    cli.until(|script| script.sent.len() == 2);
    assert_eq!(journal.waits(&origin("c")), Some(false));
    assert!(journal.paired_queue().is_none());
}

#[test]
fn an_ended_program_takes_nothing() {
    let cli = Cli::new(Mode::Working);
    cli.end();
    assert!(cli.say("Too late").is_err());
    let chat = cli.journal.chat();
    assert!(chat.disconnected && !chat.can_interrupt && !chat.queue.accepts);
}

fn from_device(device: &str, request: &str) -> PairedReply {
    PairedReply {
        device: device.into(),
        membership: 1,
        request: request.into(),
    }
}

fn withheld(cli: &Cli) -> Vec<String> {
    let rows = cli.journal.chat().queued.into_iter();
    rows.filter(|row| row.withheld)
        .map(|row| row.text)
        .collect()
}

#[cfg(any(feature = "geni-api", feature = "reach-setup"))]
#[test]
fn what_a_device_without_access_wrote_stays_here() {
    let cli = Cli::new(Mode::Working);
    cli.act(|script| script.mode = Mode::Asking);
    let journal = &cli.journal;
    let origin = from_device("phone", "a");
    assert!(
        journal
            .reply("Delete the old export".into(), None, origin.clone(), None)
            .unwrap()
    );
    let tablet = from_device("tablet", "b");
    journal
        .reply("Run the tests".into(), None, tablet, None)
        .unwrap();
    cli.say("Then the docs").unwrap();
    // Its access ends while the agent asks something.
    cli.program.act(|script| script.lost = vec!["phone".into()]);
    cli.act(|script| script.mode = Mode::Idle);
    cli.later(2);
    // Everyone else is heard, as before.
    cli.until(|script| script.sent == ["Run the tests\n\nThen the docs"]);
    assert_eq!(withheld(&cli), ["Delete the old export"]);
    assert_eq!(journal.waits(&origin), None);
    assert!(!journal.chat().queue.paused && journal.chat().queue.accepts);

    // Its access comes back. The old words still need a person.
    cli.program.act(|script| script.lost.clear());
    cli.later(5);
    assert!(cli.control(TurnControl::Send).is_err());
    cli.control(TurnControl::RemoveAll).unwrap();
    assert_eq!(cli.sent().len(), 1);
    assert_eq!(withheld(&cli), ["Delete the old export"]);
    // New ones go in at once.
    let again = from_device("phone", "c");
    assert!(
        !journal
            .reply("Name the file".into(), None, again, None)
            .unwrap()
    );
    cli.until(|script| script.sent.len() == 2);

    // A person can make the words their own, or remove them.
    let message = journal.chat().queued[0].id;
    let draft = cli.control(TurnControl::Edit { message }).unwrap().unwrap();
    assert_eq!(draft.text, "Delete the old export");
    assert!(cli.queued().is_empty());
}

#[cfg(any(feature = "geni-api", feature = "reach-setup"))]
#[test]
fn a_restart_does_not_give_a_device_its_access_back() {
    let cli = Cli::new(Mode::Asking);
    let origin = from_device("phone", "a");
    cli.journal
        .reply("Delete the old export".into(), None, origin, None)
        .unwrap();
    cli.say("Then the docs").unwrap();
    let cli = cli.restarted();
    cli.program.act(|script| script.lost = vec!["phone".into()]);
    cli.later(2);
    assert!(cli.sent().is_empty() && cli.journal.chat().queue.paused);
    // A person sends what waits. That is no yes for the removed device.
    cli.control(TurnControl::Send).unwrap();
    cli.until(|script| script.sent == ["Then the docs"]);
    let cli = cli.restarted();
    cli.later(5);
    assert!(cli.sent().is_empty() && !cli.journal.chat().queue.paused);
    assert_eq!(withheld(&cli), ["Delete the old export"]);
}

#[test]
fn every_device_behind_a_message_needs_its_right() {
    let cli = Cli::new(Mode::Asking);
    let devices = ["laptop", "phone"].map(|device| FromDevice {
        device: device.into(),
        membership: 1,
    });
    let say = |text: &str| {
        cli.journal
            .send_for(devices.to_vec(), text.into(), false)
            .unwrap();
    };
    say("Prepare a change.");
    cli.program.act(|script| script.lost = vec!["phone".into()]);
    cli.act(|script| script.mode = Mode::Idle);
    cli.later(2);
    assert!(cli.sent().is_empty());
    assert_eq!(withheld(&cli), ["Prepare a change."]);
    // Someone with access goes on with it. Then it goes in like any other.
    cli.journal.hand_on("Prepare a change.", &[]).unwrap();
    cli.later(2);
    cli.until(|script| script.sent == ["Prepare a change."]);
}

#[test]
fn nothing_goes_in_while_nobody_can_tell_who_has_access() {
    let cli = Cli::new(Mode::Asking);
    let device = FromDevice {
        device: "phone".into(),
        membership: 1,
    };
    cli.journal
        .send_for(vec![device], "Run the tests".into(), false)
        .unwrap();
    cli.program.act(|script| script.unsure = true);
    cli.act(|script| script.mode = Mode::Idle);
    cli.later(5);
    assert!(cli.sent().is_empty() && withheld(&cli).is_empty());
    assert_eq!(cli.queued(), ["Run the tests"]);
    let note = cli.journal.chat().queue.note.unwrap();
    assert!(note.starts_with("Togle can’t check now"), "{note}");
    assert!(cli.control(TurnControl::Send).is_err());
    // The device had its access all the time.
    cli.program.act(|script| script.unsure = false);
    cli.later(2);
    cli.until(|script| script.sent == ["Run the tests"]);
    assert_eq!(cli.journal.chat().queue.note, None);
}

/// The device is in a group that this host does not use now. That can only
/// change with a new start.
#[cfg(feature = "reach-setup")]
#[test]
fn words_of_a_device_of_another_service_stand_beside_the_queue() {
    let cli = Cli::new(Mode::Asking);
    let origin = from_device("phone", "a");
    cli.journal
        .reply("Read the report".into(), None, origin.clone(), None)
        .unwrap();
    let cli = cli.restarted();
    cli.program
        .act(|script| script.apart = vec!["phone".into()]);
    assert!(cli.journal.chat().queue.paused);
    cli.journal.check_senders();
    let rows = cli.journal.chat().queued;
    assert!(rows.len() == 1 && rows[0].apart && !rows[0].waits());
    assert!(withheld(&cli).is_empty() && !cli.journal.chat().queue.paused);
    // A repeated message of the phone finds this one.
    assert_eq!(cli.journal.waits(&origin), Some(true));
    // Nothing behind it waits with it, and nobody writes it down again.
    cli.say("Then the docs").unwrap();
    cli.until(|script| script.sent == ["Then the docs"]);
    let saved = || std::fs::read(cli.program.root.path().join("7.json")).unwrap();
    let before = saved();
    cli.journal.check_senders();
    assert!(saved() == before, "The host wrote the same again");
    cli.later(5);
    assert_eq!(cli.sent(), ["Then the docs"]);

    // The host starts with the group of the phone. The words wait like all
    // others that it finds then.
    let cli = cli.restarted();
    cli.journal.check_senders();
    let chat = cli.journal.chat();
    assert!(chat.queue.paused && chat.queued.len() == 1 && chat.queued[0].waits());
    cli.later(5);
    assert!(cli.sent().is_empty());
    cli.control(TurnControl::Send).unwrap();
    cli.until(|script| script.sent == ["Read the report"]);
}

#[cfg(feature = "reach-setup")]
#[test]
fn access_that_ends_while_words_are_on_their_way_in_keeps_them_here() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    // How often the phone still has access. Never, if someone removes it
    // before the thread begins. Once, if that happens while the host saves.
    for yes in [0, 1] {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let cli = Cli::for_devices(
            Mode::Asking,
            Box::new(move |rows| {
                let lost = count.fetch_add(1, Ordering::Relaxed) >= yes;
                let phone = |row: &&&QueuedMessage| lost && row.asked_by().next().is_some();
                Ok(crate::cli::Refused {
                    ended: rows.iter().filter(phone).map(|row| row.id).collect(),
                    ..Default::default()
                })
            }),
        );
        let origin = from_device("phone", "a");
        cli.journal
            .reply("Delete the old export".into(), None, origin, None)
            .unwrap();
        cli.act(|script| script.mode = Mode::Idle);
        let due = cli.journal.due_after(2).expect("the words are due");
        assert_eq!(asked.load(Ordering::Relaxed), 0);
        due.release();
        assert_eq!(asked.load(Ordering::Relaxed), yes + 1);
        cli.later(2);
        assert!(cli.see(|script| script.typed.is_empty() && script.sent.is_empty()));
        assert_eq!(withheld(&cli), ["Delete the old export"]);
        // The owner writes to the same agent as before.
        cli.say("Then the docs").unwrap();
        cli.until(|script| script.sent == ["Then the docs"]);
    }
}
