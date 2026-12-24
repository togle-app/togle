use super::*;
use crate::phone::chat::outbox::{Job, Outbox, Press};
use anyhow::anyhow;
use eframe::egui::{
    CentralPanel, Context, Event as Input, Pos2, RawInput,
    accesskit::{Action, ActionRequest, NodeId},
};
use serde_json::{Value, json};
use togle_native_reach::DeviceUpdateRequired;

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
    may_queue: bool,
    went_out: bool,
    pictures: Pictures,
    signing: Option<String>,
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
            may_queue: false,
            went_out: false,
            pictures: Pictures::default(),
            signing: None,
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
            pictures: &self.pictures,
            signing: self.signing.as_deref(),
            image: self.upload.map(|upload| Image {
                name: "Photo.png",
                upload,
            }),
            can_attach: true,
            may_queue: self.may_queue,
            went_out: self.went_out,
            queue_problem: None,
        }
    }

    fn press(&mut self, action: DeviceAction) {
        let press = Press::new("pc".into(), &self.chat, Job::Act(action), 0);
        self.outbox.add(press);
    }

    /// Draws the page and returns what it says. With `button`, someone presses
    /// the control of that name.
    fn draw(&self, words: &str, button: Option<&str>) -> (Shown, Vec<String>) {
        let ctx = Context::default();
        togle_native_terminal::theme::apply(&ctx);
        ctx.enable_accesskit();
        let mut target: Option<NodeId> = None;
        let mut result = (Shown::default(), Vec::new());
        for _ in 0..4 {
            let click = target.take().map(|target| {
                Input::AccessKitActionRequest(ActionRequest {
                    target,
                    action: Action::Click,
                    data: None,
                })
            });
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(360., 1400.))),
                events: click.into_iter().collect(),
                ..Default::default()
            };
            let mut draft = ChatDraft {
                text: words.into(),
                quote: None,
            };
            let mut shown = Shown::default();
            let output = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let pass = self.pane().show(ui, Some(&mut draft), None);
                    shown.event = pass.event.or(shown.event.take());
                });
            });
            let update = output.platform_output.accesskit_update.unwrap();
            let named = update.nodes.into_iter().filter_map(|(id, node)| {
                let words = node.label().or(node.value())?.to_owned();
                Some((id, words))
            });
            let named: Vec<_> = named.collect();
            let sought = named.iter().find(|(_, words)| Some(&**words) == button);
            target = sought.map(|(id, _)| *id);
            result.1 = named.into_iter().map(|(_, words)| words).collect();
            result.0.event = shown.event.or(result.0.event.take());
        }
        result
    }
}

fn says(words: &[String], text: &str) -> bool {
    words.iter().any(|words| words == text)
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
fn a_reply_waits_on_this_phone_while_its_computer_is_away() {
    let kept = json!({"canSend": true, "activity": [{"kind": "agent", "text": "Done"}]});
    let mut page = Page::new(kept, json!({}));
    page.may_queue = true;
    // While the computer answers, a reply goes there at once.
    assert!(!page.pane().queues());
    let (shown, _) = page.draw("Go on", Some("Send message"));
    assert!(matches!(shown.event, Some(Event::Send)));
    page.contact.away();
    assert_eq!(page.pane().foot(false), Foot::Reply);
    let (shown, words) = page.draw("Go on", Some("Queue message"));
    assert!(matches!(shown.event, Some(Event::Queue)));
    assert!(says(&words, "Done") && says(&words, "Queue a message for Claude Code"));
    assert!(!says(&words, "PC is offline."));

    let reply = |id: &str, text: &str| OutgoingReply {
        host: "pc".into(),
        task: "one".into(),
        id: id.into(),
        queued: true,
        draft: ChatDraft {
            text: text.into(),
            quote: None,
        },
        ..OutgoingReply::default()
    };
    page.outgoing = vec![reply("a", "First"), reply("b", "Second")];
    let (shown, words) = page.draw("", Some("Remove queued reply 2"));
    assert!(matches!(shown.event, Some(Event::Unqueue(id)) if id == "b"));
    assert!(says(&words, "Queued on this phone") && says(&words, "Waiting for PC"));
    assert!(page.pane().own().is_empty(), "they show only once");
    // The computer is back. A later reply does not overtake the first one.
    page.contact.answered();
    assert!(page.pane().queues());
    for reply in &mut page.outgoing {
        reply.failed = Some("The message queue is full.".into());
    }
    assert!(!page.pane().queues());

    page.outgoing.clear();
    page.went_out = true;
    assert!(says(&page.draw("", None).1, "Queued reply sent to PC."));
}

#[test]
fn a_page_says_when_this_phone_kept_nothing_of_it() {
    let mut page = Page::new(json!({}), json!({"canSend": true}));
    let silent = "This agent hasn’t shared messages from this session.";
    assert!(says(&page.draw("", None).1, silent));
    page.contact.away();
    page.may_queue = true;
    let words = page.draw("", None).1;
    assert!(says(&words, NOT_SAVED) && !says(&words, silent));
    page.may_queue = false;
    let words = page.draw("", None).1;
    assert!(says(&words, UNAVAILABLE) && says(&words, "PC is offline."));
    let outdated = anyhow::Error::new(DeviceUpdateRequired);
    page.contact.failed(&outdated);
    let words = page.draw("", None).1;
    let help = UpdateHelp::of(device_channel()).computer;
    assert!(says(&words, help) && !says(&words, "PC is offline."));
}

#[test]
fn a_session_in_someones_own_terminal_only_reads_along() {
    for state in ["idle", "working", "waiting"] {
        let row = json!({"nativeElsewhere": true, "state": state, "canSend": true});
        let page = Page::new(may_send(), row);
        assert!(!page.pane().can_send());
        assert_eq!(page.pane().foot(true), Foot::ReadOnly, "{state}");
        let words = page.draw("", None).1;
        let text = "It runs in its own window on PC, where it is answered.";
        assert!(says(&words, text), "{state}");
    }
}

#[test]
fn an_app_that_needs_a_sign_in_asks_at_the_foot_of_the_page() {
    let site = "https://chatgpt.com/apps/github/asdk_app-1";
    let ask = json!({"id": "s", "kind": "question", "appSignIn": site,
        "question": "Sign in to GitHub on ChatGPT to use it in Codex.",
        "choices": AppSignIn::ANSWERS});
    let report = json!({"canSend": true, "state": "waiting", "pending": [ask]});
    let yolo = json!({"yolo": {"enabled": true}});
    let mut page = Page::new(report.clone(), yolo);
    assert_eq!(page.pane().foot(false), Foot::SignIn);
    let (shown, words) = page.draw("", Some("Sign in to GitHub"));
    let opened = matches!(&shown.event, Some(Event::SignIn { request, page })
        if request == "s" && page == site);
    assert!(opened);
    let text =
        "Codex needs GitHub. YOLO can’t sign you in. Use this session’s account on chatgpt.com.";
    assert!(says(&words, text), "{words:?}");
    assert!(
        !says(&words, AppSignIn::ANSWERS[0]),
        "only after the page was open"
    );
    page.signing = Some("s".into());
    let (shown, words) = page.draw("", Some(AppSignIn::ANSWERS[0]));
    let answered = matches!(&shown.event,
        Some(Event::Act(DeviceAction::Choice { request, index: 0 })) if request == "s");
    assert!(answered && says(&words, "Open again"));
    let text = "Finish signing in to GitHub, then confirm here to let Codex retry.";
    assert!(says(&words, text));
    page.press(DeviceAction::Choice {
        request: "s".into(),
        index: 0,
    });
    assert_eq!(page.pane().foot(false), Foot::Reply);
    // Without the right to answer, this phone only shows the question.
    let page = Page::new(report, json!({"mine": false}));
    assert_ne!(page.pane().foot(false), Foot::SignIn);
}

#[test]
fn an_agent_that_can_not_go_on_says_what_it_needs() {
    let failed = json!({"state": "failed", "agent": "codex",
        "line": "Codex needs an update to use o9-mini."});
    let page = Page::new(json!({"state": "failed"}), failed);
    let words = page.draw("", None).1;
    let text = "Codex needs an update to use o9-mini. Open this session on your managing computer to update the agent on PC. Your message hasn’t been resent.";
    assert!(says(&words, text), "{words:?}");
    assert!(!says(&words, "Codex needs an update to use o9-mini."));

    let line = json!({"line": "The build is green."});
    let page = Page::new(json!({}), line.clone());
    let silent = "This agent hasn’t shared messages from this session.";
    let words = page.draw("", None).1;
    assert!(says(&words, "The build is green.") && !says(&words, silent));
    let said = json!({"activity": [{"kind": "agent", "text": "Done"}]});
    assert!(!says(
        &Page::new(said, line).draw("", None).1,
        "The build is green."
    ));

    let page = Page::new(json!({}), json!({"setup": "model-provider"}));
    let words = page.draw("", None).1;
    assert!(says(&words, "Agent setup needed") && !says(&words, silent));
    let text = "Run hermes model on PC to connect a model provider, then send your request again.";
    assert!(says(&words, text));
}

#[test]
fn the_first_request_shows_before_the_messages_of_the_agent() {
    let asked = json!({"prompt": {"text": "Build the page"},
        "activity": [{"kind": "agent", "text": "Done"}]});
    let words = Page::new(asked, json!({})).draw("", None).1;
    assert!(says(&words, "Build the page") && says(&words, "Done"));
}

#[test]
fn a_live_question_keeps_its_own_answer_and_does_not_turn_ordinary_text_into_one() {
    let mut report = json!({
        "state":"working", "working":true, "canSend":true,
        "pending":[{"id":"7", "kind":"question", "question":"Which folder?",
            "choices":["Use staging"], "nativeAnswer":"x".repeat(43)}]});
    let mut page = Page::new(report.clone(), json!({}));
    assert_eq!(page.pane().state(), "waiting");
    assert_eq!(page.pane().foot(false), Foot::Reply);
    let (shown, words) = page.draw("Steer the agent", Some("Send message"));
    assert!(says(&words, "Send answer"));
    assert!(matches!(shown.event, Some(Event::Send)));
    let (chosen, _) = page.draw("", Some("Use staging"));
    let Some(Event::Act(DeviceAction::Answer(answer))) = chosen.event else {
        panic!("expected a request-scoped answer");
    };
    assert_eq!(answer.request, "7");
    assert_eq!(answer.text, "Use staging");
    page.press(DeviceAction::Answer(answer));
    let Some(Line::You(line)) = page.pane().answers().next() else {
        panic!("missing answer");
    };
    assert_eq!(line.text, "Use staging");
    report["pending"][0]["choices"] = json!([]);
    let page = Page::new(report.clone(), json!({}));
    assert_eq!(page.pane().foot(false), Foot::Reply);
    assert!(says(&page.draw("", None).1, "Send answer"));
    report["canSend"] = json!(false);
    let page = Page::new(report, json!({}));
    assert!(!says(&page.draw("", None).1, "Send answer"));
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
fn the_phone_draws_a_single_live_line_and_replaces_it_with_the_answer() {
    let mut page = Page::new(
        json!({
            "state":"working", "working":true, "progress":"Reading files",
            "activity":[{"kind":"you","text":"Review the notes"}]
        }),
        json!({}),
    );
    let drawn = page.draw("", None).1;
    assert_eq!(
        drawn
            .iter()
            .filter(|text| text.as_str() == "Reading files")
            .count(),
        1
    );
    page.chat.progress = Some("I found a duplicate.".into());
    let drawn = page.draw("", None).1;
    assert!(says(&drawn, "I found a duplicate.") && !says(&drawn, "Reading files"));
    page.chat.working = Some(false);
    page.chat.state = Some("idle".into());
    page.chat
        .activity
        .push(serde_json::from_value(json!({"kind":"agent","text":"Review complete."})).unwrap());
    let drawn = page.draw("", None).1;
    assert!(says(&drawn, "Review complete.") && !says(&drawn, "I found a duplicate."));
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
    for state in ["idle", "stopped"] {
        let stale = json!({"state": state, "progress": "Reading files", "activity": [you, agent]});
        assert_eq!(progress(stale, false, true), None);
    }
    let stopped = json!({"working": false, "state": "working", "progress": "Reading files"});
    assert_eq!(progress(stopped, false, true), None);
    let earlier_host = json!({"progress": "Editing files", "activity": [you]});
    assert_eq!(
        progress(earlier_host, false, true),
        Some((true, "Editing files".to_owned()))
    );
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
    let page = Page::new(json!({}), json!({}));
    let pane = page.pane();
    let blank = read(json!({"kind": "you", "text": " "}));
    assert!(pane.line(&blank).is_none());
    let blank = read(json!({"kind": "agent", "text": ""}));
    assert!(pane.line(&blank).is_none());
    let picture = json!({"kind": "you", "text": "", "attachments": [{"name": "", "picture": "p"}]});
    let picture = read(picture);
    let Some(Line::You(yours)) = pane.line(&picture) else {
        panic!("a picture is a message");
    };
    assert_eq!(yours.pictures[0].name, "Image");
    let queued = read(json!({"kind": "you", "text": "Next", "queued": true}));
    let Some(Line::You(yours)) = pane.line(&queued) else {
        panic!("a message that waits");
    };
    assert_eq!(yours.reached, Reached::Queued);
}
