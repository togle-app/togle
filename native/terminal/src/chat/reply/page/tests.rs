use super::*;
use crate::chat::{
    post::Words as Written,
    sending::Sending,
    tests::{session, working},
};
use togle_native_terminal::pages::tasks::Bit;
use togle_session::{ChatMessage, RequestDetails};

fn question(text: &str, options: &[&str]) -> Question {
    Question {
        id: "one".into(),
        text: text.into(),
        options: options.iter().map(|&option| option.into()).collect(),
        free: true,
        secret: false,
        plan: false,
    }
}

fn request(id: u64, questions: Vec<Question>) -> ChatRequest {
    ChatRequest {
        id,
        prompt: Prompt::Questions { questions },
    }
}

fn message(id: &str, user: bool, text: &str) -> ChatMessage {
    ChatMessage {
        meta: ChatMeta::default(),
        id: id.into(),
        user,
        text: text.into(),
        images: Vec::new(),
        sender: None,
    }
}

fn queued(id: u64, text: &str, state: Delivery) -> QueuedMessage {
    serde_json::from_value(serde_json::json!({
        "id": id, "text": text, "state": state
    }))
    .unwrap()
}

fn thread<'a>(session: &'a Session, view: &'a Chat) -> Thread<'a> {
    Thread {
        session,
        view,
        loaded: &[],
        earlier: Earlier::Complete,
        can_quote: false,
        sending: &[],
    }
}

/// Someone sent this over `view`.
fn sent(view: &Chat, text: &str, answer: bool) -> Sending {
    let words = Written {
        text: text.into(),
        quote: None,
    };
    Sending::new(1 << 63, &words, answer, Some(view))
}

/// The words of a conversation in their order, with "me" in front of those of
/// the person.
fn said(turns: &[Turn<'_>]) -> Vec<String> {
    let words = |said: &page::Said<'_>| {
        let parts = said.text.iter().map(|part| match part {
            Bit::Words(words) | Bit::Cut(words) => words.clone(),
            _ => "(more)".into(),
        });
        let who = if said.me { "me " } else { "" };
        format!("{who}{}", parts.collect::<Vec<_>>().join(" "))
    };
    let rows = turns.iter().filter_map(|turn| match turn {
        Turn::Said(said) => Some(words(said)),
        Turn::Note(note) => Some(format!("({note})")),
        _ => None,
    });
    rows.collect()
}

/// The heading and the messages of a task's page.
fn shown(notes: &str, view: &Chat, echoes: &Echoes) -> (String, Vec<String>) {
    let session = session();
    let pressed = RefCell::new(Pressed::default());
    let pictures = RefCell::new(images::Pictures::default());
    let mut page = Default::default();
    let ctx = eframe::egui::Context::default();
    let _ = ctx.run(Default::default(), |ctx| {
        eframe::egui::CentralPanel::default().show(ctx, |ui| {
            let about = About {
                notes,
                first: None,
                done: false,
                small: false,
                focus: false,
            };
            let draws = Draws {
                pressed: &pressed,
                pictures: &pictures,
            };
            let (question, _) = asked(&view.pending);
            let thread = thread(&session, view);
            let (words, turns) = turns(ui, thread, echoes, about, question, draws);
            page = (words, said(&turns));
        });
    });
    page
}

#[test]
fn only_a_single_question_stands_in_the_conversation() {
    let color = || question("Which color?", &["Blue", "Green"]);
    let one = [request(4, vec![color()])];
    let (first, rest) = asked(&one);
    assert_eq!(
        first.map(|(id, only)| (id, only.text.as_str())),
        Some((4, "Which color?"))
    );
    assert!(rest.is_empty());
    // What comes after it keeps its card.
    let two = [request(4, vec![color()]), request(5, vec![color()])];
    let (first, rest) = asked(&two);
    assert_eq!((first.unwrap().0, rest.len(), rest[0].id), (4, 1, 5));

    let secret = Question {
        secret: true,
        ..color()
    };
    // Codex goes on while it waits for the answer to this one.
    let aside = Question {
        id: r#"["request_user_input_async","call_name",0]"#.into(),
        ..color()
    };
    // Its card names a sign that nobody sees.
    let hides = Question {
        options: vec!["Blue\u{200b}".into()],
        ..color()
    };
    let command = ChatRequest {
        id: 6,
        prompt: Prompt::Command {
            command: "cargo test".into(),
            folder: "/work/project".into(),
            approve: true,
            deny: true,
            details: RequestDetails::default(),
        },
    };
    for card in [
        request(6, vec![secret]),
        request(6, vec![color(), color()]),
        request(6, vec![aside]),
        request(6, vec![hides]),
        command,
    ] {
        let pending = [card];
        let (first, rest) = asked(&pending);
        assert!(first.is_none());
        assert_eq!((rest.len(), rest[0].id), (1, 6));
    }
}

#[test]
fn a_sent_reply_shows_at_once_until_the_agent_has_it_in_its_record() {
    let session = session();
    let mut view = working(Vec::new());
    view.messages = vec![
        message("a", true, "Check the build"),
        message("b", false, "Done."),
    ];
    let mut echoes = Echoes::default();
    // Someone pressed Send, and the host took it.
    let reply = sent(&view, "  Now the notes ", false);
    echoes.arrive(std::iter::once(reply));
    let before = vec!["me Check the build".to_owned(), "Done.".into()];
    let mut with = before.clone();
    with.push("me Now the notes".into());
    assert_eq!(shown("Notes", &view, &echoes).1, with);
    assert!(echoes.waits());
    echoes.keep(thread(&session, &view));
    assert_eq!(shown("Notes", &view, &echoes).1, with);

    // Another answer of the turn before does not take it away.
    view.messages.push(message("c", false, "One more line."));
    echoes.keep(thread(&session, &view));
    let after = shown("Notes", &view, &echoes).1;
    assert_eq!(after[2..], ["me Now the notes", "One more line."]);
    // Its own line in the record does, and the words show once.
    view.messages.push(message("d", true, "Now the notes"));
    echoes.keep(thread(&session, &view));
    assert!(!echoes.waits());
    let after = shown("Notes", &view, &echoes).1;
    assert_eq!(after[2..], ["One more line.", "me Now the notes"]);
}

#[test]
fn a_reply_in_the_queue_shows_only_there() {
    let session = session();
    let mut view = working(Vec::new());
    view.messages = vec![message("a", true, "Check the build")];
    let mut echoes = Echoes::default();
    echoes.arrive(std::iter::once(sent(&view, "Now the notes", false)));
    view.queued = vec![queued(9, "Now the notes", Delivery::Sending)];
    echoes.keep(thread(&session, &view));
    assert_eq!(
        shown("Notes", &view, &echoes).1,
        ["me Check the build", "me Now the notes"]
    );
    // One that waits for the end of the turn stands over the reply box.
    view.queued = vec![queued(9, "Now the notes", Delivery::Queued)];
    assert_eq!(shown("Notes", &view, &echoes).1, ["me Check the build"]);
    view.queue.holds = true;
    assert!(sent(&view, "Then the docs", false).waits);
    echoes.hold(Some("Then the docs".into()));
    assert!(echoes.settle(Some(&view)));
    assert!(!echoes.waits());
}

#[test]
fn a_refused_reply_never_looks_sent() {
    let view = working(Vec::new());
    let mut echoes = Echoes::default();
    echoes.hold(Some("Now the notes".into()));
    assert!(!echoes.settle(None));
    assert!(!echoes.waits());
    // Nothing left in the next frame.
    assert!(!echoes.settle(Some(&view)));
}

#[test]
fn an_answer_stays_where_it_was_given() {
    let session = session();
    let color = question("Which color?", &["Blue", "Green"]);
    let mut view = working(vec![request(4, vec![color])]);
    view.messages = vec![message("a", true, "Paint it")];
    let asks = ["me Paint it".to_owned(), "Which color?".into()];
    assert_eq!(shown("Notes", &view, &Echoes::default()).1, asks);
    let mut echoes = Echoes::default();
    echoes.arrive(std::iter::once(sent(&view, "Blue", true)));
    // Nobody waits for a record of it, because some agents never write one.
    assert!(!echoes.waits());
    view.pending.clear();
    view.messages.push(message("b", false, "Painting."));
    echoes.keep(thread(&session, &view));
    assert_eq!(
        shown("Notes", &view, &echoes).1,
        ["me Paint it", "me Blue", "Painting."]
    );
}

#[test]
fn a_question_that_the_agent_said_itself_shows_once() {
    let color = question("Which color?", &["Blue", "Green"]);
    let mut view = working(vec![request(4, vec![color])]);
    view.messages = vec![message("a", false, "Two are left. Which color?")];
    assert_eq!(
        shown("", &view, &Echoes::default()).1,
        ["Two are left. Which color?"]
    );
}

#[test]
fn the_first_message_does_not_repeat_what_the_heading_says() {
    let mut view = working(Vec::new());
    view.messages = vec![
        message("a", true, "Check the build"),
        message("b", false, "It is green."),
    ];
    let page = shown("Check the build", &view, &Echoes::default());
    assert_eq!(page.0, "Check the build");
    assert_eq!(page.1, ["It is green."]);
    let page = shown("Something else", &view, &Echoes::default());
    assert_eq!(page.0, "Something else");
    assert_eq!(page.1, ["me Check the build", "It is green."]);
}

#[test]
fn an_uncertain_message_says_what_someone_can_do_about_it() {
    let mut row = queued(9, "Now the notes", Delivery::Unconfirmed);
    let mut master = session();
    let mut view = working(Vec::new());
    let names = |uncertain: Uncertain| -> Vec<_> {
        uncertain.1.into_iter().map(|(name, _)| name).collect()
    };
    let known = |master: &Session, view: &Chat, row: &QueuedMessage| {
        uncertain(thread(master, view), row).map(names)
    };
    assert_eq!(
        known(&master, &view, &row),
        Some(vec!["Open agent", "Dismiss"])
    );
    row.legacy_receipt = Some(togle_session::LegacyReceipt::Failed);
    assert_eq!(known(&master, &view, &row), Some(vec!["Dismiss"]));
    row.legacy_receipt = None;
    master.ended = true;
    assert_eq!(known(&master, &view, &row), Some(vec!["Dismiss"]));
    // Without its host nothing can be done about it.
    view.disconnected = true;
    assert_eq!(known(&master, &view, &row), Some(vec![]));
    row.state = Delivery::Sending;
    assert_eq!(known(&master, &view, &row), None);
}

#[test]
fn agent_reminders_have_no_manual_retry_or_edit_into_my_draft() {
    let master = session();
    let view = working(Vec::new());
    let mut row = queued(9, "Reminder", Delivery::Unconfirmed);
    row.paired_reply = Some(togle_session::PairedReply {
        device: togle_session::collab::SENDER.into(),
        membership: 0,
        request: "a".into(),
    });
    let (text, buttons) = uncertain(thread(&master, &view), &row).unwrap();
    assert!(text.contains("Agent messages"));
    assert!(!text.contains("Enter"));
    assert_eq!(buttons, [("Dismiss", Next::Forget)]);
    row.state = Delivery::Queued;
    row.withheld = true;
    let (_, buttons) = uncertain(thread(&master, &view), &row).unwrap();
    assert_eq!(buttons, [("Dismiss", Next::Forget)]);
}

#[test]
fn words_of_a_device_without_access_stand_in_the_conversation() {
    let master = session();
    let mut view = working(Vec::new());
    let mut row = queued(9, "Delete the old export", Delivery::Queued);
    view.queued = vec![row.clone(), queued(10, "Then the docs", Delivery::Queued)];
    // While it waits it stands over the reply box.
    assert!(thread(&master, &view).outgoing().next().is_none());
    assert!(uncertain(thread(&master, &view), &row).is_none());

    row.withheld = true;
    view.queued[0] = row.clone();
    assert_eq!(
        shown("", &view, &Echoes::default()).1,
        ["me Delete the old export"]
    );
    let (words, buttons) = uncertain(thread(&master, &view), &row).unwrap();
    assert_eq!(
        words,
        "Not sent. The device that wrote this has no access any more."
    );
    assert_eq!(buttons, [("Edit", Next::Edit), ("Dismiss", Next::Forget)]);
    row.withheld = false;
    row.apart = true;
    let (words, buttons) = uncertain(thread(&master, &view), &row).unwrap();
    assert_eq!(
        words,
        "Not sent yet. The device that wrote this is paired through another Togle service."
    );
    assert_eq!(buttons, [("Edit", Next::Edit), ("Dismiss", Next::Forget)]);
    view.disconnected = true;
    let (_, buttons) = uncertain(thread(&master, &view), &row).unwrap();
    assert!(buttons.is_empty());
}
