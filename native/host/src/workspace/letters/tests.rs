use super::*;
use crate::workspace::inbox::tests::{fixture, publish, target};
#[cfg(feature = "geni-api")]
use togle_session::InboxRole;

const DAY: i64 = 86_400;

fn update(ws: &Workspace, job: u64, index: usize) -> InboxUpdateRef {
    target(ws, job, Some(index)).update.unwrap()
}

fn items(ws: &Workspace, job: u64) -> Vec<InboxItem> {
    let ServiceRows::Inbox { items } = ws.service_report(job).remove(0).rows else {
        panic!("expected Inbox")
    };
    items
}

#[test]
fn a_letter_waits_for_its_time_or_is_done_and_never_both() -> Result<()> {
    let (root, mut ws, job) = fixture()?;
    publish(&mut ws, job, &[("a", "First"), ("", "No ID")])?;
    let now = crate::workspace::now();
    let until = now + DAY;
    let first = update(&ws, job, 0);
    assert!(ws.snooze_inbox(first, Some(now - 1), now).is_err());
    assert!(ws.snooze_inbox(first, Some(now + 2 * YEAR), now).is_err());
    let version = ws.snooze_inbox(first, Some(until), now)?;
    assert_eq!(version, first.version + 1);
    assert_eq!(items(&ws, job)[0].snoozed, Some(until));
    assert_eq!(ws.inbox_unread(), 1);

    // An older review can't change it. Asking for the same again is fine.
    assert!(ws.snooze_inbox(first, None, now).is_err());
    assert_eq!(ws.snooze_inbox(first, Some(until), now)?, version);
    ws.set_inbox_handled(update(&ws, job, 0), true)?;
    let done = &items(&ws, job)[0];
    assert!(done.handled && done.seen && done.snoozed.is_none());
    ws.snooze_inbox(update(&ws, job, 0), Some(until), now)?;
    let waits = &items(&ws, job)[0];
    assert!(!waits.handled && waits.snoozed == Some(until));

    // The next report keeps it while the letter says the same.
    let mut ws = Workspace::open(root.path())?;
    publish(&mut ws, job, &[("", "No ID"), ("a", "First")])?;
    let rows = items(&ws, job);
    assert!(rows[0].snoozed.is_none() && !rows[0].seen);
    assert!(rows[1].snoozed == Some(until) && rows[1].seen && !rows[1].handled);
    publish(&mut ws, job, &[("a", "A new request")])?;
    let changed = &items(&ws, job)[0];
    assert!(changed.snoozed.is_none() && !changed.seen && !changed.handled);
    publish(&mut ws, job, &[("a", "First")])?;
    assert!(items(&ws, job)[0].snoozed.is_none());
    Ok(())
}

#[test]
fn an_opened_letter_stays_open_to_every_review() -> Result<()> {
    let (_root, mut ws, job) = fixture()?;
    publish(&mut ws, job, &[("a", "First"), ("b", "Second")])?;
    let topic = target(&ws, job, Some(0));
    let before = ws.inbox_discussion(topic)?.revision;
    ws.see_inbox(update(&ws, job, 0))?;
    ws.see_inbox(update(&ws, job, 0))?;
    let rows = items(&ws, job);
    assert!(rows[0].seen && !rows[1].seen);
    assert_eq!(ws.inbox_discussion(topic)?.revision, before);
    assert_eq!(ws.inbox_unread(), 2);
    Ok(())
}

#[test]
fn a_reply_belongs_to_its_letter_and_no_device_overwrites_another() -> Result<()> {
    let (root, mut ws, job) = fixture()?;
    publish(&mut ws, job, &[("a", "First"), ("b", "Second")])?;
    let topic = target(&ws, job, Some(0));
    let note = |ws: &Workspace, topic| ws.inbox_discussion(topic).unwrap().note.unwrap();
    let write = |ws: &mut Workspace, version, text: &str, at| {
        ws.write_inbox_reply(target(ws, job, Some(0)), version, text.into(), at)
    };
    let revision = ws.inbox_discussion(topic)?.revision;
    assert_eq!(note(&ws, topic), InboxNote::default());
    write(&mut ws, 0, "Friday works.", 100)?;
    let first = note(&ws, topic);
    assert_eq!((&*first.reply, first.version), ("Friday works.", 100));
    // A reply is no turn of the conversation.
    assert_eq!(ws.inbox_discussion(topic)?.revision, revision);
    assert_eq!(note(&ws, target(&ws, job, Some(1))), InboxNote::default());
    assert_eq!(items(&ws, job)[0].reply.as_deref(), Some("Friday works."));
    assert_eq!(items(&ws, job)[1].reply, None);

    // The phone still shows the version before.
    write(&mut ws, first.version, "Friday works for me.", 100)?;
    assert_eq!(note(&ws, topic).version, 101);
    assert!(write(&mut ws, first.version, "Monday is better.", 103).is_err());
    assert!(write(&mut ws, 0, "Monday is better.", 103).is_err());
    assert_eq!(note(&ws, topic).reply, "Friday works for me.");
    // The same words twice are no conflict.
    write(&mut ws, 0, "Friday works for me.", 104)?;
    let long = "a".repeat(REPLY_LIMIT + 1);
    assert!(write(&mut ws, 101, &long, 104).is_err());

    // It outlives a restart, a report and an answer to it.
    let mut ws = Workspace::open(root.path())?;
    publish(&mut ws, job, &[("a", "Later")])?;
    let topic = target(&ws, job, Some(0));
    assert_eq!(note(&ws, topic).reply, "Friday works for me.");
    // Someone took it away, and an old window can't bring it back.
    write(&mut ws, 101, "", 105)?;
    assert_eq!(note(&ws, topic).reply, "");
    assert_eq!(items(&ws, job)[0].reply, None);
    assert!(write(&mut ws, 101, "Friday works for me.", 106).is_err());
    let source = target(&ws, job, None);
    assert!(
        ws.write_inbox_reply(source, 0, "Hello".into(), 107)
            .is_err()
    );
    Ok(())
}

#[test]
fn a_reply_to_a_letter_without_an_id_goes_along_to_the_next_report() -> Result<()> {
    let (_root, mut ws, job) = fixture()?;
    let replies = |ws: &Workspace| -> Vec<_> {
        let items = items(ws, job).into_iter();
        items.map(|item| item.reply.unwrap_or_default()).collect()
    };
    publish(&mut ws, job, &[("", "Call back"), ("a", "First")])?;
    ws.write_inbox_reply(target(&ws, job, Some(0)), 0, "At four.".into(), 100)?;
    publish(&mut ws, job, &[("a", "First"), ("", "Call back")])?;
    assert_eq!(replies(&ws), ["", "At four."]);
    let topic = target(&ws, job, Some(1));
    let note = ws.inbox_discussion(topic)?.note.unwrap();
    ws.write_inbox_reply(topic, note.version, "At five.".into(), 101)?;

    // Nobody can tell which of two letters it belongs to, and other words are
    // another letter.
    publish(&mut ws, job, &[("", "Call back"), ("", "Call back")])?;
    assert_eq!(replies(&ws), ["", ""]);
    publish(&mut ws, job, &[("", "Call back"), ("", "Send the plan")])?;
    ws.write_inbox_reply(target(&ws, job, Some(1)), 0, "Here it is.".into(), 102)?;
    publish(&mut ws, job, &[("", "Send the budget"), ("", "Call back")])?;
    assert_eq!(replies(&ws), ["", ""]);
    Ok(())
}

#[test]
fn a_reply_with_words_stays_and_old_empty_ones_go() {
    let mut notes = Notes::default();
    let count = 3 * MAX_EMPTY as i64;
    for at in 0..count {
        notes.write(format!("letter {at}"), 1, "Hello".into(), at + 10);
    }
    assert_eq!(notes.replies.len(), 3 * MAX_EMPTY);
    assert_eq!(notes.reply("letter 0"), Some("Hello"));
    for at in 1..count {
        notes.write(format!("letter {at}"), 2, String::new(), at + 900);
    }
    assert_eq!(notes.reply("letter 0"), Some("Hello"));
    assert!(!notes.replies.contains_key("letter 1"));
    assert!(notes.replies.len() <= MAX_EMPTY + 2);
}

#[test]
fn an_agent_that_is_gone_takes_its_marks_and_replies() -> Result<()> {
    let (_root, mut ws, job) = fixture()?;
    publish(&mut ws, job, &[("a", "First")])?;
    let topic = target(&ws, job, Some(0));
    ws.write_inbox_reply(topic, 0, "Friday works.".into(), 100)?;
    ws.see_inbox(update(&ws, job, 0))?;
    ws.remove_job(job, topic.version)?;
    let kept = serde_json::to_value(&ws.records.inbox.notes)?;
    assert_eq!(kept, serde_json::json!({}));
    Ok(())
}

#[test]
fn a_task_takes_the_reviewed_title_and_its_letter_names_it() -> Result<()> {
    let (_root, mut ws, job) = fixture()?;
    publish(&mut ws, job, &[("a", "First"), ("b", "Second")])?;
    let topic = target(&ws, job, Some(0));
    let view = ws.inbox_discussion(topic)?;
    let link = view.link.as_deref();
    assert_eq!(link, Some("https://mail.google.com/mail/a"));
    let made = ws.create_inbox_task(topic, &view.revision, Some("  Answer   Maya "))?;
    assert_eq!(ws.tasks()[0].title, "Answer Maya");
    let rows = items(&ws, job);
    assert_eq!((rows[0].task, rows[1].task), (made.task, None));
    let version = ws.tasks()[0].version;
    ws.remove_task(made.task.unwrap(), version, None)?;
    assert_eq!(items(&ws, job)[0].task, None);
    Ok(())
}

#[cfg(feature = "geni-api")]
#[test]
fn an_answer_still_arrives_after_someone_marked_the_letter() -> Result<()> {
    let (_root, mut ws, job) = fixture()?;
    publish(&mut ws, job, &[("a", "First")])?;
    let topic = target(&ws, job, Some(0));
    let revision = ws.inbox_discussion(topic)?.revision;
    let question = ws.inbox_question(topic, revision, "What is new?".into(), false)?;
    let now = crate::workspace::now();
    ws.snooze_inbox(update(&ws, job, 0), Some(now + DAY), now)?;
    ws.finish_inbox_question(&question, "Nothing yet.".into(), now)?;
    let topic = target(&ws, job, Some(0));
    let turns = ws.inbox_discussion(topic)?.turns;
    assert_eq!(turns.last().unwrap().text, "Nothing yet.");
    // The same question can't end twice.
    let again = ws.finish_inbox_question(&question, "Nothing yet.".into(), now);
    assert!(again.is_err());
    Ok(())
}

#[cfg(feature = "geni-api")]
#[test]
fn clearing_needs_a_look_at_the_newest_turns_and_keeps_the_reports() -> Result<()> {
    let (_root, mut ws, job) = fixture()?;
    publish(&mut ws, job, &[("a", "First")])?;
    let topic = target(&ws, job, Some(0));
    let ask = |ws: &mut Workspace, words: &str, draft| {
        let revision = ws.inbox_discussion(topic)?.revision;
        let question = ws.inbox_question(topic, revision, words.into(), draft)?;
        ws.finish_inbox_question(&question, format!("About {words}"), 200)
    };
    ask(&mut ws, "the date", false)?;
    ws.write_inbox_reply(topic, 0, "Friday works.".into(), 100)?;
    // The agent sees the reply only when it writes one.
    let sees = |draft| {
        let revision = ws.inbox_discussion(topic).unwrap().revision;
        let question = ws.inbox_question(topic, revision, "Shorter".into(), draft);
        let messages = question.unwrap().messages;
        messages
            .iter()
            .any(|one| one.text.ends_with("Friday works."))
    };
    assert_eq!((sees(false), sees(true)), (false, true));
    let reviewed = ws.inbox_discussion(topic)?.revision;
    ask(&mut ws, "a reply", true)?;
    assert!(ws.clear_inbox_discussion(topic, &reviewed).is_err());
    let reviewed = ws.inbox_discussion(topic)?;
    assert_eq!(reviewed.turns.len(), 6);
    let left = ws.clear_inbox_discussion(topic, &reviewed.revision)?;
    let roles: Vec<_> = left.turns.iter().map(|turn| turn.role).collect();
    assert_eq!(roles, [InboxRole::Update, InboxRole::Draft]);
    assert_eq!(left.note.unwrap().reply, "Friday works.");
    Ok(())
}

#[test]
fn a_long_conversation_about_a_letter_stays_complete() -> Result<()> {
    let (root, mut ws, job) = fixture()?;
    for index in 0..150 {
        publish(&mut ws, job, &[("a", &format!("Reply {index}"))])?;
    }
    let mut ws = {
        drop(ws);
        Workspace::open(root.path())?
    };
    let topic = target(&ws, job, Some(0));
    let view = ws.inbox_discussion(topic)?;
    let last = |turn: &togle_session::InboxTurn| turn.text.lines().last().unwrap().to_owned();
    let mut all: Vec<_> = view.turns.iter().map(last).collect();
    assert!(all.len() <= 60);
    let mut before = view.earlier;
    while let Some(place) = before {
        let page = ws.earlier_inbox_turns(topic, &place, usize::MAX)?;
        assert!(!page.turns.is_empty());
        let turns = page.turns.iter().map(last);
        all.splice(..0, turns.collect::<Vec<_>>());
        before = page.earlier;
    }
    all.retain(|text| text.starts_with("Reply"));
    let expected: Vec<_> = (0..150).map(|index| format!("Reply {index}")).collect();
    assert_eq!(all, expected);

    // An agent that goes takes its history along.
    ws.remove_job(job, topic.version)?;
    let left = ws.archive.counts("inbox/")?;
    assert!(left.is_empty(), "{left:?}");
    Ok(())
}
