use super::*;
use crate::phone::chat::outbox::{Job, Outbox, Press};
use anyhow::anyhow;
use serde_json::{Value, json};

/// A conversation, what this phone did in it, and how its computer stands.
struct Page {
    chat: DeviceChat,
    row: Option<DeviceTask>,
    history: History,
    outgoing: Vec<OutgoingReply>,
    dismissed: Vec<String>,
    outbox: Outbox,
    contact: Contact,
    upload: Option<Upload>,
}

impl Page {
    fn new(report: Value, row: Value) -> Self {
        let mut chat = json!({"task": "1", "conversation": "one", "activity": [], "receipts": []});
        let mut task = json!({
            "key": "1", "title": "Design", "agent": "claude", "folder": "Store",
            "state": "idle", "canRead": true, "mine": true
        });
        for (whole, part) in [(&mut chat, report), (&mut task, row)] {
            let part = part.as_object().unwrap().clone();
            whole.as_object_mut().unwrap().extend(part);
        }
        let mut contact = Contact::default();
        contact.with("pc", "1");
        Self {
            chat: serde_json::from_value(chat).unwrap(),
            row: Some(serde_json::from_value(task).unwrap()),
            history: History::default(),
            outgoing: Vec::new(),
            dismissed: Vec::new(),
            outbox: Outbox::default(),
            contact,
            upload: None,
        }
    }

    fn pane(&self) -> ChatPane<'_> {
        ChatPane {
            host: Host {
                id: "pc",
                name: "PC",
                server: false,
            },
            agent: "Claude Code",
            chat: &self.chat,
            key: "one",
            row: self.row.as_ref(),
            history: &self.history,
            outgoing: &self.outgoing,
            dismissed: &self.dismissed,
            presses: self.outbox.of("pc", "1"),
            contact: &self.contact,
            image: self.upload.map(|upload| Image {
                name: "Photo.png",
                upload,
            }),
            can_attach: true,
        }
    }

    fn press(&mut self, action: DeviceAction) {
        let press = Press::new("pc".into(), &self.chat, Job::Act(action), 0);
        self.outbox.add(press);
    }
}

fn may_send() -> Value {
    json!({"canSend": true})
}

#[test]
fn the_foot_says_what_someone_can_do_right_now() {
    let page = Page::new(may_send(), json!({}));
    assert_eq!(page.pane().foot(false), Foot::Reply);
    let page = Page::new(json!({"canSend": false}), json!({}));
    assert_eq!(page.pane().foot(false), Foot::RepliesOff);
    let page = Page::new(json!({"canSend": false}), json!({"mine": false}));
    assert_eq!(page.pane().foot(false), Foot::ReadOnly);

    let mut page = Page::new(may_send(), json!({}));
    page.contact.failed(&anyhow!("This host is offline"));
    assert_eq!(page.pane().foot(false), Foot::Unavailable);
    assert_eq!(page.pane().foot(true), Foot::Reply);
    assert!(!page.pane().can_send());
    page.contact.unshared();
    assert_eq!(page.pane().foot(true), Foot::Nothing);

    let mut page = Page::new(may_send(), json!({}));
    page.upload = Some(Upload::Draft);
    assert_eq!(page.pane().foot(false), Foot::Reply);
    page.upload = Some(Upload::Unconfirmed);
    assert_eq!(page.pane().foot(false), Foot::Upload);
}

#[test]
fn a_question_of_the_program_leads_to_its_own_screen() {
    let waiting = json!({"canSend": true, "state": "waiting"});
    let page = Page::new(waiting.clone(), json!({"waitingFor": "approval"}));
    let approval = Foot::Question(TerminalNeed::Approval);
    assert_eq!(page.pane().foot(false), approval);
    // This phone answers a listed request itself.
    let choices = ["A", "B"];
    let question = json!({"id": "q", "kind": "question", "question": "Which one?"});
    let mut report = waiting.clone();
    report["pending"] = json!([question]);
    report["pending"][0]["choices"] = json!(choices);
    let mut page = Page::new(report.clone(), json!({}));
    assert_eq!(page.pane().foot(false), Foot::Reply);
    let request = page.pane().requests()[0].id.clone();
    assert!(page.pane().answers().next().is_none());
    page.press(DeviceAction::Choice { request, index: 1 });
    let answer = page.pane().answers().next();
    let Some(Line::You(answer)) = answer else {
        panic!("the answer stands with the messages");
    };
    assert_eq!(answer.text, "B");
    assert_eq!(answer.reached, Reached::Ticks(Ticks::Waiting));
    // A question without choices goes to the screen.
    report["pending"] = json!([question]);
    let page = Page::new(report, json!({}));
    let answer = Foot::Question(TerminalNeed::Answer);
    assert_eq!(page.pane().foot(false), answer);
}

#[test]
fn a_message_from_this_phone_shows_how_far_it_got() {
    let id = |letter: &str| letter.repeat(24);
    let receipt = |letter: &str, state: &str| json!({"id": id(letter), "state": state});
    let mut report = may_send();
    report["receipts"] = json!([
        {"id": id("a"), "state": "queued", "text": "From before"},
        receipt("b", "unconfirmed"),
        receipt("d", "delivered"),
    ]);
    let mut page = Page::new(report, json!({}));
    let reply = |letter: &str, text: &str| OutgoingReply {
        host: "pc".into(),
        task: "one".into(),
        id: id(letter),
        at: Some(1),
        draft: ChatDraft {
            text: text.into(),
            quote: None,
        },
        ..OutgoingReply::default()
    };
    page.outgoing = vec![reply("b", "Maybe"), reply("c", "Not there")];
    let own = page.pane().own();
    let shown: Vec<_> = own.iter().map(|own| (&*own.words, own.reached)).collect();
    let expected = vec![
        ("From before", Reached::Ticks(Ticks::Sent)),
        ("Maybe", Reached::Unconfirmed),
        ("Not there", Reached::Failed(UNCONFIRMED)),
    ];
    assert_eq!(shown, expected);
    assert!(own[2].again);
    drop(own);

    page.outgoing[1].problem = Some("The message queue is full.".into());
    let full = Reached::Failed("The message queue is full.");
    assert_eq!(page.pane().own()[2].reached, full);
    page.outgoing[1].acknowledged = true;
    assert_eq!(page.pane().own()[2].reached, Reached::Ticks(Ticks::Sent));
    page.press(DeviceAction::Send {
        id: id("c"),
        at: 1,
        text: "Not there".into(),
        quote: None,
    });
    let waiting = Reached::Ticks(Ticks::Waiting);
    assert_eq!(page.pane().own()[2].reached, waiting);
    page.dismissed = vec![id("a")];
    assert_eq!(page.pane().own().len(), 2);
}

#[test]
fn a_waiting_message_shows_only_in_the_queue_that_lists_it() {
    let mut report = may_send();
    let id = "a".repeat(24);
    report["receipts"] = json!([{"id": id, "state": "queued"}]);
    let reply = OutgoingReply {
        host: "pc".into(),
        task: "one".into(),
        id,
        acknowledged: true,
        ..OutgoingReply::default()
    };
    let mut page = Page::new(report.clone(), json!({}));
    page.outgoing = vec![reply.clone()];
    assert_eq!(page.pane().own().len(), 1);
    report["queue"] = json!({
        "revision": "r".repeat(43), "messages": ["Later"], "canSend": false
    });
    let mut page = Page::new(report, json!({}));
    page.outgoing = vec![reply];
    assert!(page.chat.queue.is_some() && page.pane().own().is_empty());
}

#[test]
fn the_progress_shows_until_the_agent_answered() {
    let you = json!({"kind": "you", "text": "Go"});
    let agent = json!({"kind": "agent", "text": "Done"});
    let progress = |report: Value, waits, said| {
        let page = Page::new(report, json!({}));
        let shown = page.pane().progress(waits, said);
        shown.map(|(working, words)| (working, words.to_owned()))
    };
    let working = json!({"state": "working", "activity": [you, agent]});
    assert_eq!(progress(working.clone(), false, true), None);
    let expected = Some((true, "Working".to_owned()));
    assert_eq!(progress(working.clone(), true, true), expected);
    let mut named = working;
    named["progress"] = json!("Reading files");
    let expected = Some((true, "Reading files".to_owned()));
    assert_eq!(progress(named, false, false), expected);
    let idle = json!({"state": "idle", "activity": [you]});
    assert_eq!(progress(idle, false, true), None);
}

#[test]
fn the_first_request_stands_in_the_heading_of_its_task() {
    let first = json!({
        "kind": "you", "text": "Fix the header", "delivery": "delivered", "cursor": "1"
    });
    let mut report = json!({"history_allowed": true, "activity": [first]});
    let page = Page::new(report.clone(), json!({}));
    assert_eq!(page.pane().brief(), Some("Fix the header"));
    // It is not the first one while more can be read before it.
    report["earlier"] = json!("1");
    assert_eq!(Page::new(report, json!({})).pane().brief(), None);
}

#[test]
fn only_lines_with_something_to_read_show() {
    let read = |value: Value| serde_json::from_value::<ChatLine>(value).unwrap();
    assert!(line(&read(json!({"kind": "you", "text": " "}))).is_none());
    assert!(line(&read(json!({"kind": "agent", "text": ""}))).is_none());
    let picture = json!({"kind": "you", "text": "", "attachments": [{"name": "", "picture": "p"}]});
    let picture = read(picture);
    let Some(Line::You(yours)) = line(&picture) else {
        panic!("a picture is a message");
    };
    assert_eq!(yours.pictures[0].name, "Image");
    let queued = read(json!({"kind": "you", "text": "Next", "queued": true}));
    let Some(Line::You(yours)) = line(&queued) else {
        panic!("a message that waits");
    };
    assert_eq!(yours.reached, Reached::Queued);
}
