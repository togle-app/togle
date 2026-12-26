use super::*;
use crate::phone::chat::outbox::{Job, Outbox, Press};
use anyhow::anyhow;
use eframe::egui::{
    CentralPanel, Context, Event as Input, Pos2, RawInput, Rect,
    accesskit::{Action, ActionRequest, NodeId},
    vec2,
};
use serde_json::{Value, json};
use togle_native_reach::DeviceUpdateRequired;
use togle_native_terminal::pages::{
    session::Reading,
    tasks::{self as page, TasksAction},
};
use togle_session::whole::Unseen;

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

    /// The messages that the page of the session gets: whether a person wrote
    /// each one, and where it is on its way to the agent.
    fn said(&self) -> Vec<(bool, Option<&'static str>)> {
        let ctx = Context::default();
        togle_native_terminal::theme::apply(&ctx);
        let mut said = Vec::new();
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                self.pane().on_page(ui, None, On::Session, |_, shown| {
                    let turns = shown.turns.iter();
                    let turns = turns.filter_map(|turn| match turn {
                        Part::Said(said) => Some((said.me, said.way)),
                        _ => None,
                    });
                    said = turns.collect();
                    Vec::new()
                });
            });
        });
        said
    }

    /// Draws the page of the session and returns what it says. With `button`,
    /// someone presses the control of that name.
    fn draw(&self, words: &str, button: Option<&str>) -> (Shown, Vec<String>) {
        let ctx = Context::default();
        togle_native_terminal::theme::apply(&ctx);
        ctx.enable_accesskit();
        let mut reading = Reading::default();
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
                    let draw = |ui: &mut Ui, shown: Conversation<'_>| reading.show(ui, "1", shown);
                    let pane = self.pane();
                    let (pass, _) = pane.on_page(ui, Some(&mut draft), On::Session, draw);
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

/// The box for a reply is there while this phone may send, and as long as
/// someone wrote something that waits in it.
#[test]
fn a_session_that_only_reads_keeps_the_box_for_a_draft() {
    let field = "Message Claude Code";
    let warning = "This session is read only on this device. Your draft stays here.";
    let page = Page::new(json!({"canSend": false}), json!({"mine": false}));
    let words = page.draw("", None).1;
    assert!(says(&words, "Read-only conversation"));
    assert!(!says(&words, field) && !says(&words, warning));
    let (shown, words) = page.draw("Go on", Some("Send message"));
    assert!(says(&words, field) && says(&words, warning));
    assert!(shown.event.is_none(), "nothing goes out");

    let mut page = Page::new(may_send(), json!({}));
    page.contact.away();
    let warning = "PC is offline. Your draft stays here until it reconnects.";
    assert!(!says(&page.draw("", None).1, warning));
    page.chat.can_send = Some(false);
    let words = page.draw("Go on", None).1;
    assert!(says(&words, field) && says(&words, warning));
}

#[test]
fn a_conversation_that_is_not_here_yet_says_why() {
    let page = Page::new(json!({}), json!({}));
    let host = page.pane().host;
    let mut contact = Contact::default();
    let shown = |contact: &Contact| {
        let shown = unread(&Context::default(), host, contact);
        let words = shown.turns.into_iter().map(|turn| match turn {
            Part::Note(words) => words,
            _ => panic!("not a note"),
        });
        (words.collect::<Vec<_>>(), shown.choices.0, shown.warning)
    };
    // One that comes soon needs no word about it.
    contact.with("pc", "1");
    assert_eq!(shown(&contact), (Vec::new(), Vec::new(), None));
    contact.failed(&anyhow!("The host did not reply"));
    let (words, choices, warning) = shown(&contact);
    assert_eq!(words, ["Could not load the conversation."]);
    assert_eq!(choices, ["Try again"]);
    let waits = "Waiting for PC to share this session.";
    assert_eq!(warning.as_deref(), Some(waits));
    contact.away();
    let (words, choices, warning) = shown(&contact);
    assert_eq!((words, choices), (vec![NOT_SAVED.to_owned()], Vec::new()));
    assert_eq!(warning.as_deref(), Some("PC is offline."));
    contact.unshared();
    let expected = (vec![UNSHARED.to_owned()], Vec::new(), None);
    assert_eq!(shown(&contact), expected);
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
    let text = "Run hermes model on PC to connect a model provider, then send your request again.";
    assert!(says(&words, text) && !says(&words, silent));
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
    let answer = page.pane().answers().next().expect("an answer");
    assert_eq!(answer.words, "Use staging");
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
    let answer = answer.expect("the answer stands with the messages");
    assert_eq!((answer.words, answer.ticks), ("B", Ticks::Waiting));
    assert_eq!(page.said(), [(true, Some("Sending…"))]);
    // A question without choices goes to the screen.
    report["pending"] = json!([question]);
    let page = Page::new(report, json!({}));
    let answer = Foot::Question(TerminalNeed::Answer);
    assert_eq!(page.pane().foot(false), answer);
}

/// The command shows only on its computer, which says why. This phone can
/// still say no.
#[test]
fn a_command_that_stays_on_its_computer_is_refused_from_here() {
    let why = Unseen::Hidden.words();
    let report = json!({"canSend": true, "state": "waiting", "pending": [],
        "native_refusal": {"request": "8", "why": "hidden", "token": "t".repeat(43)}});
    let row = json!({"waitingFor": "approval", "remoteTerminal": true});
    let mut page = Page::new(report, row);
    let approval = Foot::Question(TerminalNeed::Approval);
    assert_eq!(page.pane().foot(false), approval);
    let (opened, words) = page.draw("", Some("Open session"));
    assert!(matches!(opened.event, Some(Event::Terminal)));
    assert!(words.iter().any(|text| text.contains(why)), "{words:?}");
    assert!(!says(&words, "Approve"));
    let (refused, _) = page.draw("", Some("Refuse"));
    let Some(Event::Act(action)) = refused.event else {
        panic!("nothing went out");
    };
    let DeviceAction::Decide {
        request,
        approval,
        allow: false,
    } = &action
    else {
        panic!("not a refusal");
    };
    assert_eq!((&**request, approval.len()), ("8", 43));
    page.press(action);
    assert!(says(&page.draw("", None).1, "Refusing…"));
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
fn a_message_from_before_a_new_pairing_waits_for_a_person() {
    let mut page = Page::new(may_send(), json!({}));
    let held = |letter: &str, at| OutgoingReply {
        host: "pc".into(),
        task: "one".into(),
        id: letter.repeat(24),
        at,
        held: true,
        ..OutgoingReply::default()
    };
    page.outgoing = vec![held("a", None), held("b", Some(1))];
    let own = page.pane().own();
    let notes = [
        "Not sent before this phone was paired again.",
        "This may have arrived before this phone was paired again. Check the conversation before you send it again.",
    ];
    assert_eq!(own.len(), notes.len());
    for (own, note) in own.iter().zip(notes) {
        assert_eq!((own.reached, own.again), (Reached::Failed(note), true));
    }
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
    // An agent can start a session too. Its words stay in the conversation.
    let mut other = report.clone();
    other["activity"][0]["sender"] = json!({
        "key": {"session": 4}, "title": "Checks", "provider": "codex", "computer": "Laptop"
    });
    let page = Page::new(other.clone(), json!({}));
    assert_eq!(page.pane().brief(), None);
    let sender = |page: &Page| {
        let line = page.chat.activity.first().unwrap();
        line.sender.as_ref().map(|sender| sender.place())
    };
    assert_eq!(sender(&page).unwrap(), "“Checks” (Codex on Laptop)");
    // The chat still shows when nobody can read the sender.
    other["activity"][0]["sender"] = json!({"team": 7});
    assert_eq!(sender(&Page::new(other, json!({}))), None);
    // It is not the first one while more can be read before it.
    report["earlier"] = json!("1");
    assert_eq!(Page::new(report, json!({})).pane().brief(), None);
}

#[test]
fn only_lines_with_something_to_read_show() {
    let blank = |kind: &str| json!({"kind": kind, "text": " "});
    let picture = json!({"kind": "you", "text": "", "attachments": [{"name": "", "picture": "p"}]});
    let queued = json!({"kind": "you", "text": "Next", "queued": true});
    let sent = json!({"kind": "you", "text": "Then", "delivery": "sent"});
    let activity = json!([blank("you"), blank("agent"), picture, queued, sent]);
    let page = Page::new(json!({"activity": activity}), json!({}));
    let said = [(true, None), (true, Some("Queued")), (true, Some("Sent"))];
    assert_eq!(page.said(), said);
    let words = page.draw("", None).1;
    assert!(says(&words, "View Image") && says(&words, "Next"));
    assert!(says(&words, "Queued"));
}

/// What the page of a task shows of a conversation.
#[derive(Default)]
struct OnTask {
    warning: Option<String>,
    sends: Option<bool>,
    names: Vec<String>,
    copied: Option<String>,
}

impl Page {
    /// Draws the conversation on the page of its task. With `button`, someone
    /// opens the options of the first message and presses that there.
    fn on_task(&self, draft: &mut ChatDraft, button: Option<&str>) -> OnTask {
        let ctx = Context::default();
        togle_native_terminal::theme::apply(&ctx);
        ctx.enable_accesskit();
        let mut shown = OnTask::default();
        let mut target: Option<NodeId> = None;
        let mut opens = button.is_some();
        let mut pressed = false;
        for _ in 0..6 {
            let click = target.take().map(|target| {
                pressed = true;
                Input::AccessKitActionRequest(ActionRequest {
                    target,
                    action: Action::Click,
                    data: None,
                })
            });
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(390., 1400.))),
                events: click.into_iter().collect(),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    self.pane().on_page(
                        ui,
                        Some(draft),
                        On::Task { done: false },
                        |_, conversation| {
                            shown.warning = conversation.warning;
                            let reply = conversation.foot.and_then(|foot| foot.reply);
                            shown.sends = reply.and_then(|reply| match reply.button {
                                page::Button::Send { ready, .. } => Some(ready),
                                page::Button::Stop { .. } => None,
                            });
                            let options = TasksAction::Options("message 0".into());
                            std::mem::take(&mut opens)
                                .then_some(options)
                                .into_iter()
                                .collect()
                        },
                    );
                });
            });
            for command in output.platform_output.commands {
                if let eframe::egui::OutputCommand::CopyText(words) = command {
                    shown.copied = Some(words);
                }
            }
            let update = output.platform_output.accesskit_update.unwrap();
            let named = update.nodes.into_iter().filter_map(|(id, node)| {
                let words = node.label().or(node.value())?.to_owned();
                Some((id, words))
            });
            let named: Vec<_> = named.collect();
            if !pressed {
                let sought = named.iter().find(|(_, words)| Some(&**words) == button);
                target = sought.map(|(id, _)| *id);
                shown.names = named.into_iter().map(|(_, words)| words).collect();
            }
        }
        shown
    }
}

fn answered() -> Value {
    json!([{"kind": "agent", "text": "**Done.** Three dates are fixed."}])
}

#[test]
fn a_reader_of_a_task_can_copy_a_reply_but_not_quote_or_answer_it() {
    let page = Page::new(
        json!({"canSend": false, "native_quotes": true, "activity": answered()}),
        json!({"mine": false}),
    );
    let mut draft = ChatDraft {
        text: "My follow-up".into(),
        quote: None,
    };
    let shown = page.on_task(&mut draft, Some("Copy"));
    assert!(says(&shown.names, "Message options"));
    assert!(!says(&shown.names, "Quote"));
    assert_eq!(
        shown.copied.as_deref(),
        Some("**Done.** Three dates are fixed.")
    );
    assert_eq!(shown.sends, Some(false));
    let warning = "This task is read only on this device. Your draft stays here.";
    assert_eq!(shown.warning.as_deref(), Some(warning));
    assert_eq!(draft.text, "My follow-up");
}

#[test]
fn a_quote_on_a_task_waits_while_the_phone_may_not_send_it() {
    let may = json!({"canSend": true, "native_quotes": true, "activity": answered()});
    let page = Page::new(may, json!({}));
    let mut draft = ChatDraft {
        text: "Check March too".into(),
        quote: None,
    };
    page.on_task(&mut draft, Some("Quote"));
    assert!(draft.quote.is_some(), "the reply is quoted");
    assert_eq!(page.on_task(&mut draft, None).sends, Some(true));

    let revoked = Page::new(
        json!({"canSend": false, "native_quotes": true, "activity": answered()}),
        json!({}),
    );
    let shown = revoked.on_task(&mut draft, None);
    assert_eq!(shown.sends, Some(false));
    assert!(shown.warning.is_some());
    assert_eq!(draft.text, "Check March too");
    assert!(draft.quote.is_some(), "only its owner removes the quote");
}
