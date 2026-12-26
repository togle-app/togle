use super::*;
use serde_json::{Value, json};
use togle_session::CliContinuation;

fn report(value: Value) -> DeviceChat {
    let mut report = json!({"task": "1", "conversation": "one", "activity": []});
    let fields = report.as_object_mut().unwrap();
    fields.extend(value.as_object().unwrap().clone());
    serde_json::from_value(report).unwrap()
}

fn press(action: DeviceAction) -> Press {
    Press::new("pc".into(), &report(json!({})), Job::Act(action), 4)
}

fn stop() -> DeviceAction {
    report(json!({"canStop": true, "turn": "2"})).stop(None)
}

fn message(id: &str) -> Press {
    press(DeviceAction::Send {
        id: id.into(),
        at: 1,
        text: "Go".into(),
        quote: None,
    })
}

fn choice(request: &str) -> Press {
    press(DeviceAction::Choice {
        request: request.into(),
        index: 1,
    })
}

fn sent(outbox: &mut Outbox, press: Press, problem: Option<&str>) {
    outbox.add(press);
    outbox.start().unwrap();
    outbox.answered(problem.map(str::to_owned));
}

#[test]
fn presses_go_in_their_order_and_only_to_their_conversation() {
    let mut outbox = Outbox::default();
    outbox.add(message("a"));
    outbox.add(press(stop()));
    let (open, moved) = (report(json!({})), report(json!({"conversation": "two"})));
    let next = outbox.next().unwrap();
    assert_eq!(next.message(), Some("a"));
    // One goes out even after its page was left.
    assert_eq!(next.may_go(Some(&open), false, 4), Go::Now);
    assert_eq!(next.may_go(None, false, 4), Go::Now);
    assert_eq!(next.may_go(Some(&moved), true, 4), Go::Never(CHANGED));
    assert_eq!(next.may_go(Some(&open), true, 6), Go::Never(NOT_SENT));
    outbox.start().unwrap();
    assert!(outbox.sends("a") && outbox.is_busy());
    assert_eq!(outbox.answered(None), Some(("a".into(), None)));
    assert!(!outbox.sends("a"));
    let next = outbox.next().unwrap();
    assert!(matches!(next.job, Job::Act(DeviceAction::Stop { .. })));
}

fn asks(task: &str, request: &str) -> DeviceTask {
    serde_json::from_value(json!({"key": task, "agent": "claude", "title": "Export", "folder": "",
        "state": "waiting", "pending": [{"id": request, "kind": "question", "question": "Which?"}]}))
    .unwrap()
}

/// An answer from a page that lists what the agents ask, once its computer
/// took it.
fn answered_on_a_list(outbox: &mut Outbox) {
    let action = DeviceAction::Choice {
        request: "7".into(),
        index: 0,
    };
    sent(
        outbox,
        Press::listed("pc".into(), "1".into(), action, 4),
        None,
    );
}

#[test]
fn an_answer_from_a_list_goes_to_its_request_in_whatever_conversation() {
    let action = DeviceAction::Choice {
        request: "7".into(),
        index: 0,
    };
    let press = Press::listed("pc".into(), "1".into(), action, 4);
    let open = report(json!({"conversation": "two"}));
    assert_eq!(press.may_go(Some(&open), true, 4), Go::Now);
    assert_eq!(press.may_go(None, true, 4), Go::Now);
    assert_eq!(press.may_go(None, true, 6), Go::Never(NOT_SENT));
}

#[test]
fn a_list_shows_whether_the_agent_took_the_answer() {
    let mut outbox = Outbox::default();
    answered_on_a_list(&mut outbox);
    let rows = [asks("1", "7")];
    // Right after the answer the list can still have the question.
    outbox.listed("pc", &rows, None);
    outbox.listed("vps", &[], None);
    assert!(outbox.answers("pc", "1", "7") && !outbox.answers("pc", "1", "8"));
    outbox.listed("pc", &[asks("1", "8")], None);
    assert!(!outbox.answers("pc", "1", "7"));
    assert!(outbox.trouble_in("pc", "1", Some("7")).is_none());

    answered_on_a_list(&mut outbox);
    let State::Taken(at) = &mut outbox.presses[0].state else {
        panic!("the computer took it");
    };
    *at = at.checked_sub(SETTLES).unwrap();
    // The open conversation says itself what became of it.
    outbox.listed("pc", &rows, Some("1"));
    assert!(outbox.answers("pc", "1", "7"));
    outbox.listed("pc", &rows, None);
    assert!(!outbox.answers("pc", "1", "7"));
    assert_eq!(outbox.trouble_in("pc", "1", Some("7")), Some(STILL_ASKS));
    assert!(outbox.trouble_in("pc", "1", None).is_none());
}

/// The list and the conversation name only the request. Its command shows on
/// the computer.
#[test]
fn a_refused_command_that_shows_only_there_stays_until_the_agent_goes_on() {
    let refusal = json!({"request": "7", "why": "hidden", "token": "t".repeat(43)});
    let mut row = asks("1", "7");
    row.pending.clear();
    row.refusal = serde_json::from_value(refusal.clone()).unwrap();
    let refuse = || DeviceAction::Decide {
        request: "7".into(),
        approval: "t".repeat(43),
        allow: false,
    };
    let mut outbox = Outbox::default();
    sent(
        &mut outbox,
        Press::listed("pc".into(), "1".into(), refuse(), 4),
        None,
    );
    outbox.listed("pc", std::slice::from_ref(&row), None);
    assert_eq!(outbox.of("pc", "1").decision("7"), Some((false, true)));
    let still = report(json!({"state": "waiting", "pending": [], "native_refusal": refusal}));
    outbox.follow("pc", &still);
    assert_eq!(outbox.of("pc", "1").decision("7"), Some((false, true)));
    outbox.follow("pc", &report(json!({"state": "working", "pending": []})));
    assert!(outbox.of("pc", "1").decision("7").is_none());

    sent(
        &mut outbox,
        Press::listed("pc".into(), "1".into(), refuse(), 4),
        None,
    );
    row.refusal = None;
    outbox.listed("pc", &[row], None);
    assert!(outbox.of("pc", "1").decision("7").is_none());
}

#[test]
fn only_a_message_waits_longer_than_the_person() {
    let old = |mut press: Press| {
        press.at = Instant::now().checked_sub(LASTS).unwrap();
        press
    };
    assert_eq!(old(message("a")).may_go(None, true, 4), Go::Now);
    let stop = old(press(stop()));
    assert_eq!(stop.may_go(None, true, 4), Go::Never(LATE));
}

#[test]
fn a_text_answer_expires_when_the_card_changes_or_the_person_leaves() {
    let current = |token: &str, send| {
        report(json!({
        "canSend":send, "pending":[{"id":"7","kind":"question","question":"Which one?",
        "nativeAnswer":token.repeat(43)}]}))
    };
    let answer = togle_session::QuestionAnswer {
        request: "7".into(),
        token: togle_session::SecretText("a".repeat(43)),
        text: "Use the first one".into(),
    };
    let press = press(DeviceAction::Answer(answer));
    let chat = current("a", true);
    assert_eq!(press.may_go(Some(&chat), true, 4), Go::Now);
    assert_eq!(press.may_go(Some(&chat), false, 4), Go::Later);
    assert_eq!(
        press.may_go(Some(&current("b", true)), true, 4),
        Go::Never(CHANGED)
    );
    assert_eq!(
        press.may_go(Some(&current("a", false)), true, 4),
        Go::Never(CHANGED)
    );
    assert_eq!(press.may_go(None, true, 4), Go::Never(NOT_SENT));
    let mut outbox = Outbox::default();
    outbox.add(press);
    outbox.leave("pc", &chat.task);
    assert!(outbox.next().is_none());
}

#[test]
fn a_saved_session_opens_only_with_the_offer_that_someone_read() {
    let conversation = "c".repeat(64);
    let offer = |token: &str| {
        report(json!({
            "conversation": conversation, "state": "stopped", "working": false,
            "canSend": false, "pending": [],
            "native_continue": {"conversation": conversation, "token": token.repeat(43)}
        }))
    };
    let read = offer("t");
    let action = DeviceAction::Continue(read.continue_offer().unwrap().clone());
    let press = Press::new("pc".into(), &read, Job::Act(action), 4);
    assert_eq!(press.may_go(Some(&read), true, 4), Go::Now);
    assert_eq!(press.may_go(Some(&read), false, 4), Go::Later);
    assert_eq!(press.may_go(Some(&offer("u")), true, 4), Go::Never(CHANGED));
    let open = report(json!({"conversation": conversation, "state": "idle"}));
    assert_eq!(press.may_go(Some(&open), true, 4), Go::Never(CHANGED));
    assert_eq!(press.may_go(None, true, 4), Go::Never(NOT_SENT));
    let _: &CliContinuation = read.continue_offer().unwrap();
}

#[test]
fn a_lost_computer_never_gets_a_press_later() {
    let mut outbox = Outbox::default();
    outbox.add(message("a"));
    outbox.add(message("b"));
    outbox.add(choice("ask"));
    outbox.start();
    let problems = [
        ("a", UNCONFIRMED, Again::Unconfirmed),
        ("b", NOT_SENT, Again::Unsent),
    ];
    let problems = problems.map(|(id, problem, again)| Unsent {
        id: id.into(),
        problem: problem.into(),
        again,
    });
    assert!(outbox.lost("vps").is_empty());
    assert_eq!(outbox.lost("pc"), problems);
    assert!(outbox.next().is_none() && !outbox.is_busy());
    let here = outbox.of("pc", "1");
    let text = "The computer did not confirm the decision.";
    assert_eq!(here.trouble(Some("ask")), Some(text));
    assert!(here.trouble(None).is_none() && here.answer("ask").is_none());
    assert!(outbox.of("vps", "1").trouble(Some("ask")).is_none());
    outbox.calm();
    assert!(outbox.of("pc", "1").trouble(Some("ask")).is_none());
}

#[test]
fn a_kept_reply_goes_to_its_session_without_an_open_page() {
    let mut reply = OutgoingReply {
        host: "pc".into(),
        task: "thread/one".into(),
        id: "a".repeat(24),
        queued: true,
        ..OutgoingReply::default()
    };
    assert!(Press::kept(&reply, 4).is_none(), "nobody knows its session");
    reply.session = Some("1".into());
    assert!(
        Press::kept(&reply, 4).is_none(),
        "its first time comes first"
    );
    reply.at = Some(7);
    let press = Press::kept(&reply, 4).unwrap();
    assert_eq!(press.task, "1");
    assert_eq!(press.conversation.as_deref(), Some("one"));
    assert_eq!(press.may_go(None, false, 4), Go::Now);
    assert_eq!(press.may_go(Some(&report(json!({}))), false, 4), Go::Now);
    let mut outbox = Outbox::default();
    outbox.complain("pc", "1", "Nothing runs.".into());
    outbox.follow_up(press);
    assert_eq!(outbox.of("pc", "1").trouble(None), Some("Nothing runs."));
    assert!(outbox.sends(&reply.id));
    // The conversation there is another one now.
    let unsent = outbox.refuse_next(CHANGED).unwrap();
    assert_eq!(unsent.again, Again::Never);
}

#[test]
fn a_refusal_shows_the_words_of_the_computer() {
    let mut outbox = Outbox::default();
    sent(&mut outbox, press(stop()), Some("Nothing runs."));
    let here = outbox.of("pc", "1");
    assert_eq!(here.trouble(None), Some("Nothing runs."));
    assert!(!here.stopping());
    outbox.add(message("a"));
    assert!(outbox.of("pc", "1").trouble(None).is_none());
    outbox.start();
    let refused = outbox.answered(Some("The message queue is full.".into()));
    let words = Some("The message queue is full.".into());
    assert_eq!(refused, Some(("a".into(), words)));
}

#[test]
fn a_taken_press_shows_until_a_report_has_its_effect() {
    let mut outbox = Outbox::default();
    sent(&mut outbox, choice("ask"), None);
    let remove = DeviceAction::RemoveQueued {
        revision: "r".into(),
        index: 2,
    };
    sent(&mut outbox, press(remove), None);
    sent(&mut outbox, press(stop()), None);
    let here = outbox.of("pc", "1");
    assert_eq!(here.answer("ask"), Some((1, true)));
    assert_eq!(here.queue(), Some(("r", Some(2))));
    assert!(here.stopping() && !outbox.is_busy());
    let question = json!([{"id": "ask", "kind": "question"}]);
    outbox.follow("vps", &report(json!({"state": "idle"})));
    assert!(outbox.of("pc", "1").queue().is_some());
    outbox.follow(
        "pc",
        &report(json!({"state": "working", "pending": question})),
    );
    let here = outbox.of("pc", "1");
    assert!(here.queue().is_none() && here.stopping());
    assert_eq!(here.answer("ask"), Some((1, true)));
    outbox.follow("pc", &report(json!({"state": "idle", "pending": []})));
    let here = outbox.of("pc", "1");
    assert!(here.answer("ask").is_none() && !here.stopping());
}

#[test]
fn a_decision_says_what_it_was_and_whether_it_arrived() {
    let mut outbox = Outbox::default();
    outbox.add(press(DeviceAction::Decide {
        request: "ask".into(),
        approval: "k".into(),
        allow: false,
    }));
    assert_eq!(outbox.of("pc", "1").decision("ask"), Some((false, false)));
    outbox.start();
    outbox.answered(None);
    assert_eq!(outbox.of("pc", "1").decision("ask"), Some((false, true)));
    assert!(outbox.of("pc", "1").decision("other").is_none());
}

#[test]
fn leaving_a_conversation_keeps_what_someone_pressed_right_before() {
    let mut outbox = Outbox::default();
    let picture = Job::Picture {
        draft: ChatDraft::default(),
        instance: Arc::new(()),
    };
    outbox.add(message("a"));
    outbox.add(Press::new("pc".into(), &report(json!({})), picture, 4));
    assert!(outbox.of("pc", "1").attaches());
    outbox.leave("pc", "2");
    assert!(outbox.of("pc", "1").attaches());
    outbox.leave("pc", "1");
    assert!(outbox.sends("a") && !outbox.of("pc", "1").attaches());
    // While the app is away, only the one on its way goes on.
    outbox.add(message("b"));
    outbox.start();
    let unsent = outbox.away();
    assert_eq!(unsent.len(), 1);
    assert!(unsent[0].id == "b" && outbox.sends("a"));
}

#[test]
fn yolo_changes_until_the_list_of_sessions_shows_it() {
    let mut outbox = Outbox::default();
    let change = || {
        press(DeviceAction::Yolo {
            enabled: true,
            token: [b'a'; 43],
        })
    };
    let (host, task) = (change().host, change().task);
    outbox.add(change());
    assert_eq!(outbox.of(&host, &task).yolo(), Some(false));
    assert_eq!(outbox.of("other", &task).yolo(), None);
    outbox.start();
    assert!(outbox.answered(None).is_none());
    // The conversation says nothing about it.
    outbox.follow(&host, &report(json!({})));
    assert_eq!(outbox.of(&host, &task).yolo(), Some(true));
    outbox.listed("other", &[], None);
    assert_eq!(outbox.of(&host, &task).yolo(), Some(true));
    outbox.listed(&host, &[], None);
    assert_eq!(outbox.of(&host, &task).yolo(), None);
    // A refusal has a sheet of its own.
    outbox.add(change());
    outbox.start();
    outbox.answered(Some("The setting changed.".into()));
    let presses = outbox.of(&host, &task);
    assert_eq!(presses.yolo_trouble(), Some("The setting changed."));
    assert_eq!(presses.trouble(None), None);
    outbox.calm();
    assert_eq!(outbox.of(&host, &task).yolo_trouble(), None);
}
