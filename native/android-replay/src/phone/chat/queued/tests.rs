use super::*;
use serde_json::{Value, json};
use togle_native_reach::DeviceTasks;

const NOW: u64 = 1_790_000_000_000;

fn reply(host: &str, session: &str, id: &str) -> OutgoingReply {
    OutgoingReply {
        host: host.into(),
        task: format!("thread/{session}"),
        session: Some(session.into()),
        id: id.into(),
        queued: true,
        ..OutgoingReply::default()
    }
}

fn ids(replies: &[OutgoingReply]) -> Vec<&str> {
    replies.iter().map(|reply| reply.id.as_str()).collect()
}

fn list(rows: Value) -> DeviceTasks {
    serde_json::from_value(json!({"tasks": rows})).unwrap()
}

fn row(key: &str) -> Value {
    json!({
        "key": key, "title": "CLI", "folder": "project", "agent": "codex",
        "state": "idle", "canRead": true, "canSend": true, "mine": true
    })
}

fn agents(report: DeviceTasks) -> Agents {
    let devices = [("pc".to_owned(), "PC".to_owned())];
    let mut agents = Agents::default();
    agents.configure(&devices, &devices, true);
    agents.receive("pc", &report);
    agents
}

#[test]
fn each_device_gets_its_replies_one_after_the_other() {
    let mut replies = vec![
        reply("pc", "1", "a"),
        reply("pc", "2", "b"),
        reply("vps", "1", "c"),
    ];
    // The first one waits for its session, so the second one waits as well.
    let one = |ready: &'static [&'static str]| {
        move |reply: &OutgoingReply| {
            if ready.contains(&reply.id.as_str()) {
                Takes::Now
            } else {
                Takes::Later
            }
        }
    };
    assert_eq!(next(&mut replies, NOW, one(&["b"])), (None, false));
    assert_eq!(next(&mut replies, NOW, one(&["b", "c"])), (Some(2), false));
    assert_eq!(next(&mut replies, NOW, one(&["a", "b"])), (Some(0), false));
    // A sent message that waits for a word from its computer is not one.
    replies[0].queued = false;
    assert_eq!(next(&mut replies, NOW, one(&["b"])), (Some(1), false));
}

#[test]
fn a_reply_that_can_never_go_says_why_and_lets_the_next_one_pass() {
    let mut replies = vec![
        reply("pc", "1", "a"),
        reply("pc", "2", "b"),
        reply("pc", "3", "c"),
    ];
    replies[0].at = Some(NOW - LASTS);
    let takes = |reply: &OutgoingReply| match reply.id.as_str() {
        "b" => Takes::Never,
        _ => Takes::Now,
    };
    assert_eq!(next(&mut replies, NOW, takes), (Some(2), true));
    assert_eq!(replies[0].failed.as_deref(), Some(EXPIRED));
    assert_eq!(replies[1].failed.as_deref(), Some(LEFT));
    // They stay as they are until someone removes them.
    assert_eq!(next(&mut replies, NOW, takes), (Some(2), false));
}

#[test]
fn only_a_session_that_still_takes_replies_gets_one() {
    let now = Instant::now();
    let mut contact = Contact::default();
    let mut away = row("3");
    away["canSend"] = json!(false);
    let mut elsewhere = row("4");
    elsewhere["nativeElsewhere"] = json!(true);
    let mut known = agents(list(json!([row("1"), away, elsewhere])));
    let check = |known: &Agents, contact: &Contact, chat: Option<&DeviceChat>, session: &str| {
        takes(known, contact, chat, &reply("pc", session, "a"), now)
    };
    assert_eq!(check(&known, &contact, None, "1"), Takes::Now);
    for gone in ["2", "3", "4"] {
        assert_eq!(check(&known, &contact, None, gone), Takes::Never, "{gone}");
    }
    known.unavailable("pc");
    for unknown in ["1", "2"] {
        assert_eq!(check(&known, &contact, None, unknown), Takes::Later);
    }

    // The page of a conversation reads it more often than the list.
    let chat = |can_send: bool| -> DeviceChat {
        let mut chat = DeviceChat::unread("1");
        chat.can_send = Some(can_send);
        chat
    };
    contact.with("pc", "1");
    let open = chat(true);
    assert_eq!(check(&known, &contact, Some(&open), "1"), Takes::Now);
    assert_eq!(check(&known, &contact, None, "1"), Takes::Later);
    let closed = chat(false);
    assert_eq!(check(&known, &contact, Some(&closed), "1"), Takes::Never);
    contact.remembered();
    for kept in [&open, &closed] {
        assert_eq!(check(&known, &contact, Some(kept), "1"), Takes::Later);
    }
    contact.away();
    assert_eq!(check(&known, &contact, Some(&open), "1"), Takes::Later);
    contact.unshared();
    assert_eq!(check(&known, &contact, None, "1"), Takes::Never);
}

#[test]
fn a_reply_that_may_be_there_goes_before_the_ones_that_never_left() {
    let mut replies = vec![
        reply("pc", "1", "a"),
        reply("vps", "1", "b"),
        reply("pc", "1", "c"),
        reply("pc", "1", "d"),
    ];
    replies[2].at = Some(NOW);
    replies[3].at = Some(NOW + 1);
    move_up(&mut replies, 2);
    assert_eq!(ids(&replies), ["c", "a", "b", "d"]);
    move_up(&mut replies, 3);
    assert_eq!(ids(&replies), ["c", "d", "a", "b"]);
    // Nothing else waits for that device.
    let mut alone = vec![reply("vps", "1", "b"), reply("pc", "1", "c")];
    alone[1].at = Some(NOW);
    move_up(&mut alone, 1);
    assert_eq!(ids(&alone), ["b", "c"]);
}

#[test]
fn a_failed_try_gives_only_its_own_device_a_pause() {
    let mut queue = Queue::default();
    let now = Instant::now();
    assert!(!queue.rests("pc", now));
    queue.rest("pc");
    assert!(queue.rests("pc", now) && !queue.rests("vps", now));
    assert!(!queue.rests("pc", now + RESTS * 2));
    queue.sent = Some(("pc".into(), "thread/one".into(), now));
    assert!(queue.says_sent("pc", "thread/one"));
    assert!(!queue.says_sent("pc", "thread/two") && !queue.says_sent("vps", "thread/one"));
}

#[test]
fn the_card_says_how_a_reply_stands() {
    let mut waits = reply("pc", "1", "a");
    waits.draft.text = "Go on".into();
    assert_eq!(
        queued_card(&waits, "PC", false).state,
        QueuedState::Waiting("PC")
    );
    assert_eq!(queued_card(&waits, "PC", true).state, QueuedState::Sending);
    let long = "Too long. ".repeat(60);
    waits.failed = Some(reason(long));
    let card = queued_card(&waits, "PC", true);
    let QueuedState::Failed(problem) = card.state else {
        panic!("it failed");
    };
    assert_eq!((card.text, problem.chars().count()), ("Go on", REASON));
}
