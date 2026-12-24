use super::*;
use serde_json::{Value, json};
use std::io::Write;

fn source(file: &tempfile::NamedTempFile) -> Source {
    Source {
        file: file.path().to_owned(),
        created: SystemTime::UNIX_EPOCH,
        thread: "main".into(),
        profile: "work".into(),
        pid: 42,
        started: 100_000,
    }
}

fn row(payload: Value) -> Value {
    json!({"type":"response_item","timestamp":"1970-01-01T00:01:42Z","payload":payload})
}

#[test]
fn only_the_exact_message_shown_as_a_card_is_hidden_from_the_snapshot() -> Result<()> {
    let mut file = tempfile::NamedTempFile::new()?;
    ask(&mut file, "call_77")?;
    let text = "Choose a machine\n- Desktop\n- Phone";
    let event = json!({"type":"event_msg","timestamp":"1970-01-01T00:01:42.015Z",
        "payload":{"type":"item_completed","thread_id":"main","item":{
            "type":"AgentMessage","id":"call_77","phase":"final_answer","delivery":"async",
            "questions":[{"title":"Choose a machine","options":["Desktop","Phone"]}],
            "content":[{"type":"Text","text":text}]}}});
    writeln!(file, "{event}")?;
    let mut watch = Watch::new(source(&file));
    assert!(watch.refresh()?);
    let mut chat: Chat = serde_json::from_value(json!({
        "ready":false,"working":true,"disconnected":false,"pending":[],
        "draft":{"version":0,"text":""},"queued":[],"messages":[
            {"at":102014,"id":"earlier","user":false,"text":text},
            {"at":102015,"id":"question","user":false,"text":text},
            {"at":102015,"id":"user","user":true,"text":text},
            {"at":102015,"id":"other","user":false,"text":"Something else"}
        ]
    }))?;
    let original = chat.messages.clone();
    watch.turns.hide_question_copies(&mut chat);
    assert_eq!(chat.messages.len(), 4);
    watch.present(&mut chat.pending);
    assert_eq!(chat.pending.len(), 1);
    let mut with_steps = chat.clone();
    with_steps.messages[1].meta.steps.commands = 6;
    watch.turns.hide_question_copies(&mut with_steps);
    assert_eq!(with_steps.messages.len(), 4);
    let step = &with_steps.messages[1];
    assert_eq!(step.id, "question");
    assert!(step.text.is_empty());
    assert_eq!(step.meta.steps.commands, 6);
    watch.turns.hide_question_copies(&mut chat);
    assert_eq!(
        chat.messages
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        ["earlier", "user", "other"]
    );
    chat.messages = original;
    let reply = watch.cards[0].1.reply("Desktop");
    writeln!(
        file,
        "{}",
        row(json!({"type":"message","role":"user",
        "content":[{"type":"input_text","text":reply}]}))
    )?;
    assert!(watch.refresh()?);
    assert!(watch.cards.is_empty());
    watch.turns.hide_question_copies(&mut chat);
    assert_eq!(chat.messages.len(), 4);
    Ok(())
}

fn ask(file: &mut tempfile::NamedTempFile, id: &str) -> Result<()> {
    writeln!(
        file,
        "{}",
        row(json!({
            "type":"function_call","name":"request_user_input_async","call_id":id,
            "arguments":r#"{"questions":[{"title":"Choose a machine","options":["Desktop","Phone"]}]}"#
        }))
    )?;
    writeln!(
        file,
        "{}",
        row(json!({
            "type":"function_call_output","call_id":id,"output":r#"{"accepted":true}"#
        }))
    )?;
    Ok(())
}

#[test]
fn a_card_is_bound_to_the_live_owner_and_can_only_be_sent_once() -> Result<()> {
    let mut file = tempfile::NamedTempFile::new()?;
    ask(&mut file, "one")?;
    let mut watch = Watch::new(source(&file));
    assert!(watch.refresh()?);
    let (id, q) = watch.cards[0].clone();
    let item = q.id();
    assert!(ours(id, &[(item.clone(), "Desktop".into())]));
    assert!(!ours(3, &[(item.clone(), "Desktop".into())]));
    // A badge in a list is not an offer to answer.
    assert!(watch.prepare(&source(&file), id, &item, "Desktop").is_err());
    let mut requests = Vec::new();
    watch.present(&mut requests);
    assert_eq!(requests[0].id, id);
    let mut replaced = source(&file);
    replaced.started += 1;
    assert!(watch.prepare(&replaced, id, &item, "Desktop").is_err());
    replaced = source(&file);
    replaced.profile = "other".into();
    assert!(watch.prepare(&replaced, id, &item, "Desktop").is_err());
    assert!(
        watch
            .prepare(&source(&file), id, "else", "Desktop")
            .is_err()
    );
    assert!(watch.prepare(&source(&file), id, &item, "\x1b").is_err());
    assert_eq!(
        watch.prepare(&source(&file), id, &item, "Phone")?,
        q.reply("Phone")
    );
    assert!(watch.prepare(&source(&file), id, &item, "Phone").is_err());
    assert!(watch.refresh()?);
    assert!(watch.unanswered().next().is_none());
    Ok(())
}

#[test]
fn a_reply_in_flight_or_a_replaced_question_cannot_accept_a_stale_press() -> Result<()> {
    let mut file = tempfile::NamedTempFile::new()?;
    ask(&mut file, "one")?;
    let mut watch = Watch::new(source(&file));
    assert!(watch.refresh()?);
    watch.present(&mut vec![]);
    let (id, q) = watch.cards[0].clone();
    writeln!(
        file,
        "{}",
        row(json!({"type":"message","role":"user",
        "content":[{"type":"input_text","text":"Keep going"}]}))
    )?;
    assert!(watch.refresh()?);
    assert_eq!(watch.unanswered().next().unwrap().0, id);
    let reply = row(json!({"type":"message","role":"user",
        "content":[{"type":"input_text","text":q.reply("Desktop")}]}));
    write!(file, "{reply}")?;
    assert!(watch.prepare(&source(&file), id, &q.id(), "Phone").is_err());
    assert_eq!(watch.unanswered().count(), 1);
    writeln!(file)?;
    ask(&mut file, "two")?;
    assert!(watch.prepare(&source(&file), id, &q.id(), "Phone").is_err());
    let (next, other) = watch.unanswered().next().unwrap();
    assert_ne!(*next, id);
    assert_eq!(other.title, q.title);
    Ok(())
}
