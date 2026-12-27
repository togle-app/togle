//! Sessions that work together on a real host, with a pretend agent in a real
//! terminal and an empty data folder. The tools are called as the server of
//! the tools calls them.
use super::{
    super::tests::{Desk, keys, rehearse},
    *,
};
use crate::{local, server::Host, workspace::Workspace};
use std::{
    fs,
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::{Duration, Instant},
};
use togle_session::{
    Action, GroupChange, Reply,
    collab::{EMPTY, STEPS, TOO_LONG},
    team::{Child, Link, Request as Team, Response as Told, Settings},
};

const TEST: &str = "server::geni_sessions::partners::tests::sessions_work_only_as_a_person_allowed";

#[test]
fn sessions_work_only_as_a_person_allowed() -> Result<()> {
    rehearse(TEST, |root| {
        crate::cli::tools::offer(root, Path::new("togle-partner-test"))?;
        let mut desk = Desk::new(root)?;
        nothing_works_until_a_person_allows_it(&mut desk);
        let (one, two) = a_right_says_what_works(&mut desk);
        a_message_arrives_once(&mut desk, one, two);
        nothing_is_typed_that_is_not_noted(&mut desk, one, two);
        an_answer_goes_back_and_nowhere_else(&mut desk, one, two);
        a_right_that_ends_takes_the_message_along(&mut desk, one, two);
        read_only_for_all_stops_messages(&mut desk, one, two);
        a_geni_session_uses_its_links_and_no_more(&mut desk, one);
        a_coordinator_link_and_an_independent_reverse_grant(&mut desk);
        reading_through_the_tool_does_not_start_the_count_again(&mut desk, one, two);
        new_agents_start_without_the_tools(&mut desk, one, two);
        a_deleted_session_is_like_none(&mut desk, one, two)?;
        a_new_host_knows_what_was_sent(desk, root)?;
        fs::write(root.join("completed"), b"")?;
        Ok(())
    })
}

pub(super) fn tool(desk: &mut Desk, me: u64, call: Call) -> Answer {
    let answer = desk.host.tool(me, call);
    answer.unwrap_or_else(|error| Answer::Refused {
        text: error.to_string(),
    })
}

pub(super) fn send(desk: &mut Desk, me: u64, to: u64, text: &str, id: &str) -> Answer {
    let call = Call::SendMessage {
        session: name(&Key::here(to)),
        text: text.into(),
        id: id.into(),
    };
    tool(desk, me, call)
}

pub(super) fn reply(desk: &mut Desk, me: u64, message: &str, text: &str, id: &str) -> Answer {
    let call = Call::Reply {
        message: message.into(),
        text: text.into(),
        id: id.into(),
        only_receipt: false,
    };
    tool(desk, me, call)
}

pub(super) fn seen(desk: &mut Desk, me: u64) -> Vec<Seen> {
    match tool(desk, me, Call::ListSessions {}) {
        Answer::Sessions { sessions, .. } => sessions,
        other => panic!("Expected sessions, got {other:?}"),
    }
}

pub(super) fn no(answer: Answer) -> String {
    match answer {
        Answer::Refused { text } => text,
        other => panic!("Expected a refusal, got {other:?}"),
    }
}

pub(super) fn gone(answer: Answer) -> Sent {
    match answer {
        Answer::Sent(sent) => sent,
        other => panic!("Expected a message, got {other:?}"),
    }
}

pub(super) fn mail(desk: &mut Desk, me: u64) -> (Vec<Sent>, Vec<Got>) {
    match tool(desk, me, Call::CheckMessages { cursor: None }) {
        Answer::Messages { sent, received, .. } => (sent, received),
        other => panic!("Expected messages, got {other:?}"),
    }
}

/// What became of a message, as its sender learns it.
pub(super) fn receipt(desk: &mut Desk, me: u64, message: &str) -> Receipt {
    let (sent, _) = mail(desk, me);
    let sent = sent.into_iter().find(|sent| sent.message == message);
    sent.expect("The message").receipt
}

/// The host asks every queue once a second to go on. A message that arrives
/// while a prompt is drawn again waits for that.
pub(super) fn queues_go_on(desk: &Desk) {
    for journal in desk.host.cli.values() {
        journal.pass_on();
    }
}

#[track_caller]
fn until_received(desk: &mut Desk, me: u64, message: &str) {
    let started = Instant::now();
    while receipt(desk, me, message) != Receipt::Received {
        assert!(started.elapsed() < Duration::from_secs(20), "Not received");
        queues_go_on(desk);
        thread::sleep(Duration::from_millis(40));
    }
}

fn allow(desk: &mut Desk, from: u64, to: u64, right: Option<Right>) -> Response {
    desk.host.session_partners(Request::Allow {
        from: Key::here(from),
        to: Key::here(to),
        right,
    })
}

fn open(desk: &mut Desk, session: u64) -> View {
    match desk.host.session_partners(Request::Open {
        session,
        browse: None,
    }) {
        Response::Open { view } => *view,
        other => panic!("Expected a view, got {other:?}"),
    }
}

/// What the agent wrote down: every whole line that came in. It can still be
/// about to write the next one, so a test that needs a line waits with `wrote`.
#[track_caller]
pub(super) fn log(desk: &Desk, id: u64) -> String {
    let row = desk.host.cli[&id].live();
    let home = local::home(Provider::Codex, &desk.work.id).unwrap();
    let path = home.join(format!("fixture-{}.txt", row.pid));
    // The PTY can be idle before the synthetic process opens its record.
    let started = Instant::now();
    loop {
        match fs::read_to_string(&path) {
            Ok(mut text) => {
                // The agent writes while the test reads.
                text.truncate(text.rfind('\n').map_or(0, |end| end + 1));
                return text;
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && started.elapsed() < Duration::from_secs(15) =>
            {
                thread::sleep(Duration::from_millis(25));
            }
            Err(error) => panic!("Expected an agent record: {error}"),
        }
    }
}

/// Waits until the agent has written these words down. The host counts a
/// message as received when the terminal has it. The agent reads it and writes
/// it down a moment later.
#[track_caller]
pub(super) fn wrote(desk: &Desk, id: u64, words: &str) -> String {
    let started = Instant::now();
    loop {
        let text = log(desk, id);
        if text.contains(words) {
            return text;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "The agent never wrote “{words}”: {text}"
        );
        queues_go_on(desk);
        thread::sleep(Duration::from_millis(25));
    }
}

/// Everything that an agent got until now. Nothing waits in its queue, and all
/// that its terminal had before the last line is in the record before it.
#[track_caller]
pub(super) fn everything(desk: &mut Desk, id: u64) -> String {
    static LINE: AtomicU32 = AtomicU32::new(1);
    desk.rests(id);
    let queued = desk.host.cli[&id].chat().queued;
    assert!(queued.is_empty(), "Something still waits: {queued:?}");
    let line = format!("line {}.", LINE.fetch_add(1, Ordering::Relaxed));
    desk.types(id, &line);
    wrote(desk, id, &line)
}

fn agent(desk: &mut Desk) -> u64 {
    let work = desk.work.clone();
    let id = desk.agent(&work);
    desk.rests(id);
    id
}

fn nothing_works_until_a_person_allows_it(desk: &mut Desk) {
    let (one, two) = (agent(desk), agent(desk));
    assert!(desk.host.cli[&one].has_tools());
    assert!(seen(desk, one).is_empty());
    let unknown = no(send(desk, one, two, "Hello", "a"));
    assert_eq!(unknown, UNKNOWN);
    assert_eq!(no(send(desk, one, 9_999, "Hello", "a")), unknown);
    let progress = |to: u64| Call::ReadProgress {
        session: name(&Key::here(to)),
        cursor: None,
    };
    assert_eq!(no(tool(desk, one, progress(two))), UNKNOWN);
    assert_eq!(no(tool(desk, one, progress(9_999))), UNKNOWN);
    assert_eq!(no(send(desk, one, one, "Hello", "a")), SELF);
    // The window offers the other one and says that nothing is allowed.
    let view = open(desk, one);
    assert!(view.tools && !view.no_tools && view.partners.is_empty());
    let others: Vec<_> = view
        .others
        .iter()
        .map(|row| row.party.key.session)
        .collect();
    assert_eq!(others, [two]);
    // A key that no running agent has opens nothing.
    let answer = desk
        .host
        .session_tool(&SecretText("0".repeat(64)), Call::ListSessions {});
    assert_eq!(no(answer), NO_KEY);
    // An agent of another account is no different. The person sees whose it is.
    let personal = desk.personal.clone();
    let other = desk.agent(&personal);
    desk.rests(other);
    assert_eq!(no(send(desk, one, other, "Hello", "a")), UNKNOWN);
    let view = open(desk, one);
    let mut accounts: Vec<_> = view.others.iter().map(|row| row.account.clone()).collect();
    accounts.sort();
    assert_eq!(accounts, [Some("Personal".into()), Some("Work".into())]);
    // Nothing that the window sends allows what is not there.
    for (from, to) in [(one, 9_999), (9_999, one), (one, one)] {
        let answer = allow(desk, from, to, Some(Right::Send));
        assert!(matches!(answer, Response::Refused { .. }), "{answer:?}");
    }
    assert!(desk.host.leading.partners.book.grants().unwrap().is_empty());
    for id in [one, two, other] {
        desk.host.cli.remove(&id);
    }
}

fn a_right_says_what_works(desk: &mut Desk) -> (u64, u64) {
    let (one, two) = (agent(desk), agent(desk));
    assert_eq!(allow(desk, one, two, Some(Right::Read)), Response::Done);
    let sessions = seen(desk, one);
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, name(&Key::here(two)));
    assert_eq!(
        (sessions[0].may, sessions[0].can_reply),
        (Right::Read, true)
    );
    assert!(seen(desk, two).is_empty(), "It holds in one direction.");
    desk.types(two, "The export works again");
    wrote(desk, two, "The export works again");
    let progress = Call::ReadProgress {
        session: name(&Key::here(two)),
        cursor: None,
    };
    assert!(matches!(tool(desk, one, progress), Answer::Progress(_)));
    assert_eq!(no(send(desk, one, two, "Hello", "a")), READ_ONLY);
    assert_eq!(allow(desk, one, two, Some(Right::Send)), Response::Done);
    assert_eq!(seen(desk, one)[0].may, Right::Send);
    let view = open(desk, two);
    assert_eq!(view.partners.len(), 1);
    assert_eq!(view.partners[0].lets, Some(Right::Send));
    assert_eq!(view.partners[0].may, None);
    (one, two)
}

fn a_message_arrives_once(desk: &mut Desk, one: u64, two: u64) {
    desk.rests(two);
    let first = gone(send(desk, one, two, "Is the export ready?", "export-1"));
    until_received(desk, one, &first.message);
    let again = gone(send(desk, one, two, "Is the export ready?", "export-1"));
    assert_eq!(again.message, first.message);
    assert_eq!(again.receipt, Receipt::Received);
    assert_eq!(no(send(desk, one, two, "Another one", "export-1")), USED);
    assert_eq!(no(send(desk, one, two, "Hello", "")), BAD_ID);
    assert_eq!(no(send(desk, one, two, "  ", "b")), EMPTY);
    assert_eq!(no(send(desk, one, two, &"a".repeat(3_001), "b")), TOO_LONG);
    let text = everything(desk, two);
    assert_eq!(text.matches("Is the export ready?").count(), 1, "{text}");
    assert!(
        text.contains("An agent wrote it, not the person."),
        "{text}"
    );
    // Only the two of them know about it.
    let three = agent(desk);
    let (sent, received) = mail(desk, three);
    assert!(sent.is_empty() && received.is_empty());
    assert_eq!(
        no(reply(desk, three, &first.message, "Me too", "c")),
        UNKNOWN_MESSAGE
    );
    desk.host.cli.remove(&three);
}

fn an_answer_goes_back_and_nowhere_else(desk: &mut Desk, one: u64, two: u64) {
    let asked = gone(send(desk, one, two, "Which tests failed?", "tests-1"));
    until_received(desk, one, &asked.message);
    // It may answer without a right of its own, and write nothing else.
    assert_eq!(no(send(desk, two, one, "Hello", "a")), UNKNOWN);
    let answer = gone(reply(desk, two, &asked.message, "Two of them.", "r-1"));
    until_received(desk, two, &answer.message);
    let (_, received) = mail(desk, one);
    let got = received.last().unwrap();
    assert_eq!(got.answers.as_deref(), Some("tests-1"));
    assert!(!got.new && got.text == "Two of them.");
    let again = gone(reply(desk, two, &asked.message, "Two of them.", "r-1"));
    assert_eq!(again.message, answer.message);
    // The agent writes its record a moment after it took the message.
    let started = Instant::now();
    while !log(desk, one).contains("Two of them.") {
        assert!(started.elapsed() < Duration::from_secs(20), "Not written");
        thread::sleep(Duration::from_millis(40));
    }
    desk.rests(one);
    // A receipt wakes nobody. It is there when the other one looks.
    wrote(desk, one, "Two of them.");
    let before = everything(desk, one);
    let thanks = gone(reply(desk, two, &asked.message, "Thanks!", "r-2"));
    assert_eq!(thanks.receipt, Receipt::Waiting);
    let (_, received) = mail(desk, one);
    let got = received.last().unwrap();
    assert!(got.new && got.only_receipt);
    assert_eq!(receipt(desk, two, &thanks.message), Receipt::Received);
    assert_eq!(
        no(reply(desk, one, &thanks.message, "Fine", "r")),
        NO_ANSWER
    );
    assert_eq!(log(desk, one), before);
    assert!(!everything(desk, one).contains("Thanks!"));
    gone(reply(desk, two, &asked.message, "A third one.", "r-3"));
    assert_eq!(
        no(reply(desk, two, &asked.message, "And more.", "r-4")),
        ANSWERED
    );
    desk.rests(one);
}

/// The messages with their senders and counts cannot be saved meanwhile.
pub(super) fn unsaved<T>(desk: &mut Desk, exercise: impl FnOnce(&mut Desk) -> T) -> T {
    let file = desk.host.leading.partners.book.file();
    let aside = file.with_extension("aside");
    fs::rename(&file, &aside).unwrap();
    fs::create_dir(&file).unwrap();
    let result = exercise(desk);
    fs::remove_dir(&file).unwrap();
    fs::rename(&aside, &file).unwrap();
    result
}

/// The sender, the receipt and the count are on the disk before an agent gets
/// a word. A host that ends in between has counted the message.
fn nothing_is_typed_that_is_not_noted(desk: &mut Desk, one: u64, two: u64) {
    desk.rests(two);
    let counted = |desk: &mut Desk| {
        let book = &mut desk.host.leading.partners.book;
        book.next_step(&Key::here(one), &Key::here(two)).unwrap().0
    };
    let before = counted(desk);
    let refused = unsaved(desk, |desk| {
        no(send(desk, one, two, "Nobody noted this", "noted-1"))
    });
    assert!(!refused.is_empty());
    assert!(!everything(desk, two).contains("Nobody noted this"));
    assert_eq!(counted(desk), before);
    // It never went out, so the same id works now.
    let sent = gone(send(desk, one, two, "This one is noted", "noted-1"));
    until_received(desk, one, &sent.message);
    wrote(desk, two, "This one is noted");
    let saved = Book::new(desk.host.leading.partners.book.root())
        .next_step(&Key::here(one), &Key::here(two))
        .unwrap();
    assert_eq!(saved.0, before + 1);
}

fn a_right_that_ends_takes_the_message_along(desk: &mut Desk, one: u64, two: u64) {
    // A question of the agent takes the place of its prompt.
    desk.types(two, "trust");
    desk.asks(two);
    let waits = gone(send(desk, one, two, "Delete the branch", "late-1"));
    assert_eq!(waits.receipt, Receipt::Waiting);
    assert_eq!(allow(desk, one, two, None), Response::Done);
    assert_eq!(receipt(desk, one, &waits.message), Receipt::Withdrawn);
    assert_eq!(no(send(desk, one, two, "Hello", "late-2")), UNKNOWN);
    desk.types(two, "yes");
    wrote(desk, two, "confirmation yes");
    assert!(!everything(desk, two).contains("Delete the branch"));

    // The same when it is not running at that moment.
    assert_eq!(allow(desk, one, two, Some(Right::Send)), Response::Done);
    desk.types(two, "trust");
    desk.asks(two);
    let waits = gone(send(desk, one, two, "Delete the tag", "late-3"));
    assert_eq!(waits.receipt, Receipt::Waiting);
    let journal = desk.host.cli.remove(&two).unwrap();
    assert_eq!(allow(desk, one, two, None), Response::Done);
    assert_eq!(receipt(desk, one, &waits.message), Receipt::Withdrawn);
    desk.host.cli.insert(two, journal);
    desk.host.tick_partners();
    desk.types(two, "yes");
    assert!(!everything(desk, two).contains("Delete the tag"));

    // The agent takes something in while the right ends and comes back.
    assert_eq!(allow(desk, one, two, Some(Right::Send)), Response::Done);
    desk.types(two, "trust");
    desk.asks(two);
    let waits = gone(send(desk, one, two, "Delete the fork", "late-4"));
    assert_eq!(waits.receipt, Receipt::Waiting);
    let busy = |desk: &Desk, on| desk.host.cli[&two].busy.store(on, Ordering::Relaxed);
    busy(desk, true);
    assert_eq!(allow(desk, one, two, None), Response::Done);
    assert_eq!(allow(desk, one, two, Some(Right::Send)), Response::Done);
    assert_eq!(receipt(desk, one, &waits.message), Receipt::Waiting);
    busy(desk, false);
    let started = Instant::now();
    while receipt(desk, one, &waits.message) != Receipt::Withdrawn {
        assert!(started.elapsed() < Duration::from_secs(20), "Still there");
        thread::sleep(Duration::from_millis(20));
    }
    desk.types(two, "yes");
    queues_go_on(desk);
    assert!(!everything(desk, two).contains("Delete the fork"));

    // The other session can also read its mail while it waits.
    assert_eq!(allow(desk, one, two, Some(Right::Send)), Response::Done);
    desk.types(two, "trust");
    desk.asks(two);
    let waits = gone(send(desk, one, two, "Read this first", "mail-1"));
    let (_, received) = mail(desk, two);
    let got = received.last().unwrap();
    assert!(got.new && got.text == "Read this first");
    assert_eq!(receipt(desk, one, &waits.message), Receipt::Received);
    desk.types(two, "yes");
    assert!(!everything(desk, two).contains("Read this first"));
}

fn read_only_for_all_stops_messages(desk: &mut Desk, one: u64, two: u64) {
    let workers = |desk: &mut Desk, read_only| {
        let request = Team::Workers {
            read_only: Some(read_only),
        };
        assert_eq!(desk.ask(request), Told::Workers { read_only });
    };
    desk.types(two, "trust");
    desk.asks(two);
    let pending = gone(send(desk, one, two, "Wait for approval", "ro-pending"));
    assert_eq!(pending.receipt, Receipt::Waiting);
    // No background tick or tool read happens between these two choices.
    workers(desk, true);
    workers(desk, false);
    assert_eq!(receipt(desk, one, &pending.message), Receipt::Withdrawn);
    desk.types(two, "yes");
    assert!(!everything(desk, two).contains("Wait for approval"));
    workers(desk, true);
    assert_eq!(no(send(desk, one, two, "Hello", "ro-1")), READ_ONLY);
    assert_eq!(seen(desk, one)[0].may, Right::Read);
    assert!(open(desk, one).read_only);
    workers(desk, false);
    assert_eq!(seen(desk, one)[0].may, Right::Send);
}

fn a_geni_session_uses_its_links_and_no_more(desk: &mut Desk, one: u64) {
    let children: Vec<Child> = vec![
        desk.child("Fix the export", false),
        desk.child("Review the export", true),
    ];
    let response = desk.create("Friday release", &[], children);
    let lead = desk.saved(response);
    let view = desk.view(lead);
    let [writes, reads] = keys(&view)[..] else {
        panic!("Expected two children");
    };
    for id in [lead, writes, reads] {
        desk.rests(id);
    }
    let sessions = seen(desk, lead);
    let rights: Vec<_> = sessions.iter().map(|seen| seen.may).collect();
    assert_eq!(rights, [Right::Send, Right::Read]);
    assert_eq!(no(send(desk, lead, reads, "Hello", "g-0")), READ_ONLY);
    assert_eq!(no(send(desk, lead, one, "Hello", "g-0")), UNKNOWN);
    // A person can only change its links.
    let response = allow(desk, lead, one, Some(Right::Send));
    assert_eq!(
        response,
        Response::Refused {
            text: BY_LEAD.into()
        }
    );
    // What it sends waits for the person, as in its window.
    let review = Receipt::Held { why: Hold::Review };
    let held = gone(send(desk, lead, writes, "Run the checks", "g-1"));
    assert_eq!(held.receipt, review);
    let Response::Held { letters } = desk.host.session_partners(Request::Held) else {
        panic!("Expected what waits");
    };
    assert_eq!(letters.len(), 1);
    let decide = |message: &str, send| Request::Decide {
        message: message.into(),
        send,
    };
    let response = desk.host.session_partners(decide(&held.message, true));
    assert_eq!(response, Response::Done);
    until_received(desk, lead, &held.message);
    let twice = desk.host.session_partners(decide(&held.message, true));
    assert!(matches!(twice, Response::Refused { .. }));
    let held = gone(send(desk, lead, writes, "Delete everything", "g-2"));
    let response = desk.host.session_partners(decide(&held.message, false));
    assert_eq!(response, Response::Done);
    assert_eq!(
        receipt(desk, lead, &held.message),
        Receipt::Refused {
            text: NOT_SENT.into()
        }
    );
    assert!(!everything(desk, writes).contains("Delete everything"));
    // Its child answers without a grant.
    let (_, received) = mail(desk, writes);
    let asked = received.last().unwrap().message.clone();
    let answer = gone(reply(desk, writes, &asked, "All passed.", "g-3"));
    until_received(desk, writes, &answer.message);
    // Replying to a child still sends work on behalf of the coordinator.
    // Neither a direct reply nor a receipt flag can bypass its review.
    let follow = gone(reply(desk, lead, &answer.message, "Now publish", "g-5"));
    assert_eq!(follow.receipt, review);
    let silent = Call::Reply {
        message: answer.message,
        text: "Another instruction".into(),
        id: "g-6".into(),
        only_receipt: true,
    };
    assert_eq!(gone(tool(desk, lead, silent)).receipt, review);
    assert!(!everything(desk, writes).contains("Now publish"));
    // While it is paused it uses nobody.
    let revision = desk.view(lead).lead.revision;
    let pause = Team::Pause {
        lead,
        revision,
        paused: true,
    };
    assert_eq!(desk.ask(pause), Told::Done);
    assert!(seen(desk, lead).is_empty());
    assert_eq!(no(send(desk, lead, writes, "Hello", "g-4")), UNKNOWN);
    let late = desk.host.session_partners(decide(&follow.message, true));
    assert!(matches!(late, Response::Refused { .. }));
    assert_eq!(receipt(desk, lead, &follow.message), Receipt::Withdrawn);
    assert!(!everything(desk, writes).contains("Now publish"));
    let rows = open(desk, writes).partners;
    assert!(rows[0].by_lead && rows[0].lets == Some(Right::Send));
}

fn a_coordinator_link_and_an_independent_reverse_grant(desk: &mut Desk) {
    let lead = agent(desk);
    let child = agent(desk);
    for (from, to) in [(lead, child), (child, lead)] {
        assert_eq!(allow(desk, from, to, Some(Right::Send)), Response::Done);
    }
    let settings = Settings {
        name: "Export review".into(),
        purpose: "Check the export".into(),
        links: vec![Link {
            key: Key::here(child),
            read_only: true,
        }],
    };
    let converted = desk.ask(Team::Save {
        lead,
        revision: 0,
        settings,
        children: Vec::new(),
    });
    assert_eq!(desk.saved(converted), lead);
    let row = |desk: &mut Desk, id| {
        let rows = open(desk, id).partners;
        assert_eq!(rows.len(), 1);
        assert!(rows[0].by_lead);
        (rows[0].may, rows[0].lets)
    };
    let read = Some(Right::Read);
    let send = Some(Right::Send);
    assert_eq!(row(desk, lead), (read, send));
    assert_eq!(row(desk, child), (send, read));
    assert_eq!(allow(desk, child, lead, None), Response::Done);
    assert_eq!(row(desk, lead), (read, None));
    assert_eq!(row(desk, child), (None, read));
    assert!(seen(desk, child).is_empty());
    assert_eq!(seen(desk, lead)[0].may, Right::Read);
}

/// Both agents ask something, so no message comes into a chat. They read each
/// one with `check_messages` and write a new message instead of an answer.
fn reading_through_the_tool_does_not_start_the_count_again(desk: &mut Desk, one: u64, two: u64) {
    for id in [one, two] {
        desk.rests(id);
        desk.types(id, "trust");
        desk.asks(id);
    }
    // A choice of the person begins it again.
    for (from, to) in [(one, two), (two, one)] {
        assert_eq!(allow(desk, from, to, Some(Right::Send)), Response::Done);
    }
    let held = Receipt::Held { why: Hold::Chain };
    let (mut from, mut to) = (one, two);
    for step in 1..=2 * STEPS {
        let sent = gone(send(desk, from, to, "And you?", &format!("poll-{step}")));
        assert_eq!(sent.receipt, Receipt::Waiting, "Message {step}");
        let (_, received) = mail(desk, to);
        assert!(received.last().unwrap().new);
        (from, to) = (to, from);
    }
    let mut stopped = Vec::new();
    for (from, to) in [(one, two), (two, one)] {
        let sent = gone(send(desk, from, to, "And you?", "poll-more"));
        assert_eq!(sent.receipt, held);
        stopped.push(sent.message);
    }
    // An answer to the first message is as far along.
    let mut letters = desk.host.leading.partners.book.letters().unwrap().iter();
    let first = letters.find(|kept| kept.own == "poll-1").unwrap();
    let first = first.letter.id.clone();
    let answer = gone(reply(desk, two, &first, "Once more", "poll-r"));
    assert_eq!(answer.receipt, held);
    stopped.push(answer.message);
    // A third session is another pair, and its person changes nothing here.
    let three = agent(desk);
    assert_eq!(allow(desk, one, three, Some(Right::Read)), Response::Done);
    desk.host.cli[&three].person_acts();
    let sent = gone(send(desk, one, two, "And you?", "poll-other"));
    assert_eq!(sent.receipt, held);
    stopped.push(sent.message);
    assert_eq!(allow(desk, one, three, None), Response::Done);
    desk.host.cli.remove(&three);
    for message in stopped {
        let decide = Request::Decide {
            message,
            send: false,
        };
        assert_eq!(desk.host.session_partners(decide), Response::Done);
    }
    // The person writes to one of the two.
    desk.host.cli[&two].person_acts();
    let sent = gone(send(desk, one, two, "And you?", "poll-again"));
    assert_eq!(sent.receipt, Receipt::Waiting);
    mail(desk, two);
    for id in [one, two] {
        desk.types(id, "yes");
        assert!(!everything(desk, id).contains("And you?"));
    }
}

/// The switch is for new agents. A session that runs keeps its tools.
fn new_agents_start_without_the_tools(desk: &mut Desk, one: u64, two: u64) {
    let tools = |desk: &mut Desk, on| desk.host.session_partners(Request::Tools { on });
    assert_eq!(tools(desk, None), Response::Tools { on: true });
    assert_eq!(tools(desk, Some(false)), Response::Tools { on: false });
    assert_eq!(tools(desk, None), Response::Tools { on: false });
    let late = agent(desk);
    assert!(!desk.host.cli[&late].has_tools());
    assert!(!open(desk, late).tools);
    desk.host.cli.remove(&late);
    assert!(open(desk, one).tools);
    assert_eq!(seen(desk, one)[0].id, name(&Key::here(two)));
    assert_eq!(tools(desk, Some(true)), Response::Tools { on: true });
}

fn a_deleted_session_is_like_none(desk: &mut Desk, one: u64, two: u64) -> Result<()> {
    desk.types(two, "trust");
    desk.asks(two);
    let waits = gone(send(desk, one, two, "Never read", "gone-1"));
    assert_eq!(waits.receipt, Receipt::Waiting);
    let asks = |desk: &mut Desk| match desk.host.request(0, Action::Attention) {
        Ok(Reply::Attention(rows)) => rows.iter().any(|row| row.id.session == two),
        other => panic!("Expected the questions, got {other:?}"),
    };
    assert!(asks(desk));
    let version = desk.host.groups.read()?.version;
    let change = GroupChange::Archive {
        session: two,
        archived: true,
    };
    let action = Action::ChangeAgentGroups { version, change };
    desk.host.request(0, action)?;
    assert!(!asks(desk), "An archived session asks for nothing.");
    assert_eq!(no(send(desk, one, two, "Hello", "gone-2")), UNKNOWN);
    desk.host.tick_partners();
    assert_eq!(receipt(desk, one, &waits.message), Receipt::Withdrawn);
    assert!(open(desk, one).partners.is_empty());
    Ok(())
}

fn a_new_host_knows_what_was_sent(mut desk: Desk, root: &Path) -> Result<()> {
    let (one, two) = (agent(&mut desk), agent(&mut desk));
    assert_eq!(
        allow(&mut desk, one, two, Some(Right::Send)),
        Response::Done
    );
    let read = gone(send(&mut desk, one, two, "Before the restart", "old-1"));
    until_received(&mut desk, one, &read.message);
    desk.types(two, "trust");
    desk.asks(two);
    let waits = gone(send(&mut desk, one, two, "It waited", "old-2"));
    assert_eq!(waits.receipt, Receipt::Waiting);
    let Desk { host, .. } = desk;
    drop(host);
    let mut host = Host::new(Workspace::open(root)?, root.to_owned())?;
    host.settle_letters()?;
    let letters = host.leading.partners.book.letters()?;
    let kept = |id: &str| {
        let kept = letters.iter().find(|kept| kept.letter.id == id).unwrap();
        kept.letter.receipt.clone()
    };
    assert_eq!(kept(&read.message), Receipt::Received);
    assert_eq!(kept(&waits.message), Receipt::Waiting);
    // The same id does not send it a second time.
    let call = |id: &str| Call::SendMessage {
        session: name(&Key::here(two)),
        text: "It waited".into(),
        id: id.into(),
    };
    let again = host.tool(one, call("old-2"))?;
    assert_eq!(gone(again).message, waits.message);
    let error = host.tool(one, call("new-1")).unwrap_err();
    assert_eq!(error.to_string(), STOPPED);
    Ok(())
}

#[test]
fn the_picker_finds_sessions_beyond_the_first_page_and_keeps_both_computers() {
    let mut found: Vec<_> = (1..=300)
        .rev()
        .map(|id| {
            (
                Party {
                    key: Key::here(id),
                    title: format!("Project {id:03}"),
                    provider: togle_session::Provider::Codex,
                    computer: "Desktop".into(),
                },
                "web".into(),
            )
        })
        .collect();
    let mut far = found[0].clone();
    far.0.key.host = Some("remote".into());
    far.0.computer = "Laptop".into();
    let remote = far.0.key.clone();
    found.extend([far.clone(), far]);
    let (first, more) = candidates(found.clone(), &[], &Browse::default());
    assert!(more);
    assert_eq!(first.len(), Browse::SIZE);
    assert_eq!(first[0].party.key, Key::here(1));

    let mut browse = Browse {
        page: 5,
        ..Browse::default()
    };
    let (last, more) = candidates(found.clone(), &[], &browse);
    assert!(!more);
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].party.key, remote);

    browse.page = 0;
    browse.filter = " project 300 ".into();
    let (both, more) = candidates(found.clone(), &[], &browse);
    assert_eq!(both.len(), 2);
    assert!(!more);
    let (one, _) = candidates(found.clone(), &last, &browse);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].party.key, Key::here(300));
    browse.filter = "laptop".into();
    assert_eq!(candidates(found.clone(), &[], &browse).0, last);
    browse.filter = "old name".into();
    browse.page = u32::MAX;
    browse.selected = Some(remote);
    assert_eq!(candidates(found, &[], &browse).0, last);
}
