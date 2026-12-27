use super::*;
use crate::devices::drafts::tests::Desk;
use togle_session::{PairedChatRequest, SharedSession};

/// The conversation of an agent that has a shell beside it.
fn desk() -> Desk {
    let mut desk = Desk::new();
    let paired = &mut desk.paired;
    paired.terminals.program = "codex".into();
    paired.terminals.computer = "Studio PC".into();
    paired.show_terminal = true;
    paired.sessions = vec![SharedSession {
        key: "7".into(),
        group: None,
        title: "The task".into(),
        agent: "codex".into(),
        profile_label: None,
        folder: "/project".into(),
        state: "running".into(),
        waiting: false,
        updated_at: 101,
        can_read: true,
        can_send: true,
        terminal: true,
        elsewhere: false,
        archived: false,
        mine: true,
    }];
    desk
}

fn talk(desk: &mut Desk) -> Talk<'_> {
    Talk {
        paired: &mut desk.paired,
        client: &mut desk.client,
    }
}

#[test]
fn an_output_waits_as_a_draft_and_goes_out_only_when_someone_sends_it() {
    let mut desk = desk();
    let ctx = desk.ctx.clone();
    talk(&mut desk).put(&ctx, "Look at this", false).unwrap();
    assert!(!desk.paired.show_terminal, "the draft is in sight");
    desk.settled();
    assert_eq!(desk.text(), "Look at this");
    assert_eq!(desk.log(), ["save Look at this"]);

    let mut to = talk(&mut desk);
    assert_eq!(to.place().unwrap().text, "Look at this");
    to.put(&ctx, "Look at this. Why?", true).unwrap();
    assert_eq!(to.handed(&ctx), Some(Handed::Open));
    desk.settled();
    assert_eq!(talk(&mut desk).handed(&ctx), Some(Handed::Open));
    desk.with(|book| book.arrived = true);
    desk.until("the end", |desk| !desk.paired.chat.sending);
    assert_eq!(talk(&mut desk).handed(&ctx), Some(Handed::Taken));
    let all = [
        "save Look at this",
        "save Look at this. Why?",
        "send Look at this. Why?",
    ];
    assert_eq!(desk.log(), all);
}

#[test]
fn an_output_that_did_not_go_out_stands_in_the_conversation() {
    let mut desk = desk();
    let ctx = desk.ctx.clone();
    desk.with(|book| book.refused = Some("The disk is full."));
    talk(&mut desk).put(&ctx, "Look at this", true).unwrap();
    desk.settled();
    assert!(desk.paired.show_terminal);
    assert_eq!(talk(&mut desk).handed(&ctx), None);
    assert!(!desk.paired.show_terminal, "the reason is in sight");
    assert_eq!(desk.text(), "Look at this");
    let notice = desk.paired.chat.notice.as_deref();
    assert_eq!(notice, Some("The disk is full."));
    assert!(desk.log().is_empty());
    // Someone looks at these words before another output joins them.
    let why = talk(&mut desk).place().unwrap_err().why;
    assert!(why.contains("Check your draft for Codex"), "{why}");
}

#[test]
fn an_output_goes_only_to_an_agent_that_this_computer_may_read() {
    let mut desk = desk();
    let refused = |desk: &mut Desk| {
        let refusal = talk(desk).place().unwrap_err();
        (format!("{} {}", refusal.title, refusal.why), refusal.soon)
    };
    desk.paired.sessions[0].can_read = false;
    let (why, soon) = refused(&mut desk);
    assert!(
        !soon && why.starts_with("Codex can’t take the output now. Studio PC doesn’t share"),
        "{why}"
    );
    desk.paired.sessions[0].can_read = true;
    desk.paired.terminals.program = "terminal".into();
    let (why, _) = refused(&mut desk);
    assert!(why.starts_with("This session has no agent."), "{why}");
    desk.paired.terminals.program = "aider".into();
    let (why, soon) = refused(&mut desk);
    assert!(!soon && why.starts_with("Togle can’t write a draft for aider."));
    desk.paired.terminals.program = "codex".into();
    desk.paired.notice = Some("Nobody answers.".into());
    let (why, soon) = refused(&mut desk);
    assert!(soon && why.contains("still reads the conversation"));
    desk.paired.notice = None;
    assert!(talk(&mut desk).place().is_ok());
}

/// The draft can wait while a message can't go out.
#[test]
fn an_agent_that_takes_no_message_still_gets_a_draft() {
    let mut desk = desk();
    let place = |desk: &mut Desk| {
        let to = talk(desk);
        let place = to.place().unwrap();
        (place.waits, place.refused)
    };
    assert_eq!(place(&mut desk), (false, None));
    desk.paired.chat.view.holds = true;
    assert_eq!(place(&mut desk), (true, None));
    desk.paired.chat.view.queue = Some(PairedQueue {
        revision: "a".repeat(43),
        messages: vec!["Next".into(); PairedQueue::MOST],
        can_send: true,
        note: None,
    });
    let full = Some(PairedQueue::FULL.to_owned());
    assert_eq!(place(&mut desk), (true, full));
    desk.paired.chat.view.queue = None;
    desk.paired.chat.view.can_send = false;
    let why = place(&mut desk).1.unwrap();
    assert!(why.contains("takes no message from here now"), "{why}");
    desk.paired.chat.view.pending = vec![PairedChatRequest {
        id: "one".into(),
        prompt: PairedChatPrompt::Question {
            question: "Which one?".into(),
            choices: Vec::new(),
            answer: None,
        },
    }];
    let why = place(&mut desk).1.unwrap();
    assert!(why.contains("Codex waits for your answer"), "{why}");
}
