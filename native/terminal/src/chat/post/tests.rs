//! The chat of a window beside a host that answers late, refuses or never
//! answers at all.
use super::*;
use crate::{
    chat::{ChatPanel, Handed, Pressed, Request, Wants, images, sending, tests::working},
    file_dialog::MadeUp,
    made_up_host::MadeUpHost,
};
use std::thread;
use togle_session::{
    Chat, ChatRequest, Draft, ImageAttachment, Prompt, Question, QueuedMessage, Session,
};

/// A frame that waits for the host gets its answer after this time, and the
/// test fails.
const STUCK: Duration = Duration::from_secs(20);

/// Keeps a draft and a queue by the rules of the real host.
#[derive(Default)]
struct Book {
    draft: Draft,
    queued: Vec<QueuedMessage>,
    pending: Vec<ChatRequest>,
    /// Everything that changed something, in its order.
    log: Vec<String>,
    /// These requests get no answer.
    held: Vec<&'static str>,
    /// This one is refused with these words.
    refused: Option<(&'static str, &'static str)>,
    /// This one is carried out, and then the host is gone.
    dies: Option<&'static str>,
    waited: bool,
}

impl Book {
    fn changed(&mut self) -> Reply {
        self.draft.version += 1;
        Reply::Draft(self.draft.clone())
    }

    fn answer(&mut self, name: &str, action: &serde_json::Value) -> Reply {
        let text = || action["text"].as_str().unwrap_or_default().to_owned();
        if let Some((refused, words)) = self.refused
            && refused == name
        {
            return Reply::Error(words.into());
        }
        let version = action.get("version").or(action.get("draft_version"));
        if version.is_some_and(|version| *version != self.draft.version) {
            return Reply::Error("The draft changed in another window".into());
        }
        match name {
            "codex_draft" => {
                self.log.push(format!("save {}", text()));
                self.draft.text = text();
                self.draft.quote = action
                    .get("quote")
                    .and_then(|quote| Quote::from_visible_text(quote.as_str()?));
                self.changed()
            }
            "codex_send" | "interrupt_and_send" => {
                assert_eq!(text(), self.draft.text);
                self.log.push(format!("send {}", text()));
                self.draft.text.clear();
                self.draft.quote = None;
                self.draft.images.clear();
                self.changed();
                Reply::Queued
            }
            "codex_answer" => {
                self.pending.clear();
                let answer = &action["answers"][0][1];
                self.log
                    .push(format!("answer {}", answer.as_str().unwrap()));
                Reply::Ok
            }
            "control_turn" => {
                self.draft.text = self.queued.remove(0).text;
                self.log.push(format!("edit {}", self.draft.text));
                self.changed()
            }
            "add_codex_image" => {
                self.log.push("attach".into());
                self.changed()
            }
            "save_copied_image" => {
                let place = action["destination"].as_str().unwrap();
                self.log
                    .push(format!("copy {} to {place}", action["image"]));
                Reply::Ok
            }
            "set_codex_yolo" => Reply::Error("It belongs to the original app.".into()),
            other => panic!("unexpected {other}"),
        }
    }

    fn chat(&self) -> Chat {
        let mut view = working(self.pending.clone());
        view.draft = self.draft.clone();
        view.queued = self.queued.clone();
        view
    }
}

struct Host {
    place: MadeUpHost,
    book: Arc<(Mutex<Book>, Condvar)>,
}

impl Host {
    fn new() -> Self {
        let book = Arc::<(Mutex<Book>, Condvar)>::default();
        let kept = Arc::clone(&book);
        Self {
            place: MadeUpHost::start(move |_, action| answer(&kept, action)),
            book,
        }
    }

    fn with<R>(&self, change: impl FnOnce(&mut Book) -> R) -> R {
        let result = change(&mut self.book.0.lock().unwrap());
        self.book.1.notify_all();
        result
    }
}

fn answer((state, changed): &(Mutex<Book>, Condvar), action: Action) -> Option<Reply> {
    let state = state.lock().unwrap();
    if matches!(action, Action::CodexChat { .. }) {
        return Some(Reply::Chat(state.chat()));
    }
    let action = serde_json::to_value(&action).unwrap();
    let name = action["action"].as_str().unwrap();
    let held = |book: &mut Book| book.held.contains(&name);
    let (mut state, late) = changed.wait_timeout_while(state, STUCK, held).unwrap();
    state.waited |= late.timed_out();
    let reply = state.answer(name, &action);
    (state.dies != Some(name)).then_some(reply)
}

/// A window with this conversation.
struct Window {
    host: Host,
    ctx: Context,
    client: Client,
    session: Session,
    panel: ChatPanel,
}

impl Window {
    fn new() -> Self {
        let host = Host::new();
        let mut client = Client::connect(&host.place.endpoint).unwrap();
        client.call(Action::HostInfo).unwrap();
        let mut window = Self {
            host,
            ctx: Context::default(),
            client,
            session: crate::chat::tests::session(),
            panel: ChatPanel::default(),
        };
        window.until("the conversation", |window| window.panel.view.is_some());
        window
    }

    fn frame(&mut self, pressed: Pressed) {
        self.panel
            .refresh_for(&self.ctx, &self.client, &self.session, false);
        self.panel
            .apply(&self.ctx, &self.client, self.session.id, pressed);
    }

    #[track_caller]
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            assert!(started.elapsed() < STUCK, "still no {what}");
            thread::sleep(Duration::from_millis(3));
            self.frame(Pressed::default());
        }
    }

    /// Someone types. The box has all of `words` then.
    fn write(&mut self, words: &str) {
        self.panel.draft.text = words.into();
        self.frame(Pressed {
            changed: true,
            ..Pressed::default()
        });
    }

    fn press(&mut self, request: Request) {
        self.frame(Pressed {
            request: Some(request),
            ..Pressed::default()
        });
    }

    fn send(&mut self, words: &str) {
        self.write(words);
        self.press(Request::Send { interrupt: false });
    }

    /// The messages on their way.
    fn shows(&self) -> Vec<String> {
        let view = self.panel.view.as_ref().unwrap();
        let rows = sending::unseen(&self.panel.sending, view);
        rows.iter().map(|row| row.text.clone()).collect()
    }

    fn text(&self) -> &str {
        &self.panel.draft.text
    }

    fn log(&self) -> Vec<String> {
        self.host.with(|book| book.log.clone())
    }

    /// Every order is done, and the box shows what the host has.
    #[track_caller]
    fn settles(&mut self) {
        self.until("answer", |window| !window.panel.post.open());
        self.until("newer look", |window| window.panel.sending.is_empty());
        self.host.with(|book| {
            assert_eq!(self.panel.draft.text, book.draft.text);
            assert!(!book.waited, "a frame waited for the host");
        });
    }
}

#[test]
fn a_message_shows_at_once_and_goes_out_once_while_someone_types_on() {
    let mut window = Window::new();
    window.host.with(|book| book.held.push("codex_send"));
    window.send("Fix the test");
    assert_eq!(window.text(), "");
    assert_eq!(window.shows(), ["Fix the test"]);
    for words in ["T", "Then", "Then push"] {
        window.write(words);
    }
    for _ in 0..40 {
        window.frame(Pressed::default());
        thread::sleep(Duration::from_millis(5));
    }
    // A look at the conversation from before does not bring the words back.
    assert_eq!(window.text(), "Then push");
    assert_eq!(window.shows(), ["Fix the test"]);
    assert_eq!(window.log(), ["save Fix the test"]);
    assert!(window.panel.has_unfinished_input());

    window.host.with(|book| book.held.clear());
    window.settles();
    assert_eq!(window.text(), "Then push");
    assert!(window.panel.error.is_none() && !window.panel.has_unfinished_input());
    assert_eq!(
        window.log(),
        ["save Fix the test", "send Fix the test", "save Then push"]
    );
}

#[test]
fn a_host_that_never_answers_stops_neither_the_window_nor_its_words() {
    let mut window = Window::new();
    window.host.with(|book| book.held = vec!["codex_send"]);
    window.send("First");
    window.send("Second");
    window.write("Third");
    // Someone presses other buttons in the meantime.
    window.press(Request::Act(Box::new(Action::ControlTurn {
        session: 3,
        control: TurnControl::Stop,
    })));
    for _ in 0..40 {
        window.frame(Pressed::default());
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(window.shows(), ["First", "Second"]);
    assert_eq!(window.text(), "Third");
    assert!(window.panel.post.late().is_none());
    let long = LATE + Duration::from_secs(1);
    let state = &window.panel.post.0.state;
    state.lock().unwrap().out.as_mut().unwrap().since -= long;
    let late = window.panel.post.late().unwrap();
    assert!(late.contains("only once"), "{late}");

    // The page closes and opens again. What is on its way stays with it.
    let panel = mem::take(&mut window.panel);
    let input = panel.take_unfinished_input().unwrap();
    assert!(input.stays());
    window.panel.restore_unfinished_input(input);
    window.until("the conversation", |window| window.panel.view.is_some());
    assert_eq!(window.shows(), ["First", "Second"]);
    assert_eq!(window.text(), "Third");

    // The program ends in a moment all the same.
    crate::parting::finish(Duration::from_millis(50));
    assert_eq!(window.log(), ["save First"]);
    window.host.with(|book| assert!(!book.waited));
}

#[test]
fn a_refused_message_comes_back_before_the_words_after_it() {
    let mut window = Window::new();
    window.host.with(|book| {
        book.held.push("codex_send");
        book.refused = Some(("codex_send", "The agent asks something."));
    });
    window.send("Fix the test");
    window.write("Then push");
    window.host.with(|book| book.held.clear());
    window.settles();
    assert_eq!(window.text(), "Fix the test\n\nThen push");
    let error = window.panel.error.as_deref();
    assert_eq!(error, Some("The agent asks something."));
    assert!(!window.panel.draft.conflict);
    assert!(!window.log().iter().any(|row| row.starts_with("send")));

    // Now it takes them, both at once.
    window.host.with(|book| book.refused = None);
    window.press(Request::Send { interrupt: true });
    window.settles();
    let last = window.log().pop();
    assert_eq!(last.as_deref(), Some("send Fix the test\n\nThen push"));
}

/// The dialog beside a shell hands its words over like the reply box.
#[test]
fn an_output_goes_out_beside_the_window_and_a_refusal_brings_the_earlier_draft_back() {
    for refused in [false, true] {
        let mut window = Window::new();
        window.write("Look at this");
        window.settles();
        window.host.with(|book| {
            book.held.push("codex_send");
            if refused {
                book.refused = Some(("codex_send", "The agent asks something."));
            }
        });
        let (words, id) = ("Look at this\n\nerror 3", window.session.id);
        let said = window
            .panel
            .put(&window.ctx, &window.client, id, words, true);
        assert_eq!(said, Ok(()));
        assert_eq!((window.text(), window.shows()), ("", vec![words.into()]));
        let handed = |window: &mut Window| window.panel.handed(&window.ctx, &window.client, id);
        assert_eq!(handed(&mut window), Some(Handed::Open));

        window.host.with(|book| book.held.clear());
        window.until("answer", |window| !window.panel.post.open());
        window.frame(Pressed::default());
        let (end, text, sent) = if refused {
            let why = "The agent asks something.".to_owned();
            (Handed::Refused(why), "Look at this", 0)
        } else {
            (Handed::Taken, "", 1)
        };
        assert_eq!(handed(&mut window), Some(end));
        assert_eq!(handed(&mut window), None);
        window.settles();
        assert_eq!(window.text(), text);
        assert!(window.panel.error.is_none());
        let log = window.log();
        let sends = log.iter().filter(|row| row.starts_with("send"));
        assert_eq!(sends.count(), sent, "{log:?}");
    }
}

#[test]
fn nothing_overtakes_a_message_that_did_not_go_out() {
    let mut window = Window::new();
    window.host.with(|book| {
        book.held.push("codex_send");
        book.refused = Some(("codex_send", "The agent asks something."));
    });
    window.send("First");
    window.send("Second");
    window.host.with(|book| book.held.clear());
    window.settles();
    assert_eq!(window.text(), "First\n\nSecond");
    assert!(window.shows().is_empty());
    assert!(!window.log().iter().any(|row| row.starts_with("send")));
}

/// The host typed the message and then lost the window. Nobody knows more
/// until the next look, and a second press does not send it again.
#[test]
fn a_message_with_a_lost_answer_is_never_sent_twice() {
    let mut window = Window::new();
    window.host.with(|book| {
        book.held.push("codex_send");
        book.dies = Some("codex_send");
    });
    window.send("Fix the test");
    let state = Arc::clone(&window.panel.post.0);
    window.host.with(|book| book.held.clear());
    // Before the window looks at the conversation again.
    let started = Instant::now();
    while state.state.lock().unwrap().busy() {
        assert!(started.elapsed() < STUCK);
        thread::sleep(Duration::from_millis(3));
    }
    let line = Line {
        ctx: &window.ctx,
        endpoint: &window.host.place.endpoint,
        session: 3,
    };
    window.panel.collect(line, &window.client);
    assert_eq!(window.text(), "Fix the test");
    assert_eq!(window.panel.error.as_deref(), Some(UNCONFIRMED));
    window.host.with(|book| book.dies = None);
    window.panel.apply(
        &window.ctx,
        &window.client,
        3,
        Pressed {
            request: Some(Request::Send { interrupt: false }),
            ..Pressed::default()
        },
    );
    window.until("the host's words", |window| {
        window.text().is_empty() && !window.panel.post.open()
    });
    assert_eq!(window.log(), ["save Fix the test", "send Fix the test"]);
}

/// The thread that sends fails with a message in its hands. Nobody knows then
/// whether it arrived, so the person sends it again, and Togle does not.
#[test]
fn a_thread_that_fails_gives_the_words_back_and_the_next_one_goes_on() {
    let mut window = Window::new();
    let (desk, session) = (Arc::clone(&window.panel.post.0), window.session.id);
    // The test does the work of the thread.
    lock(&desk.state).running = true;
    window.send("Fix the test");
    window.write("Then push");
    let endpoint = window.host.place.endpoint.clone();
    let mut client = None;
    desk.run(&window.ctx, session, |action| {
        if matches!(action, Action::CodexSend { .. }) {
            let _held = lock(&desk.state);
            panic!("made up");
        }
        call(&mut client, &endpoint, action)
    });
    let state = lock(&desk.state);
    assert!(state.out.is_none() && !state.running && state.open.is_none());
    drop(state);

    window.settles();
    assert_eq!(window.text(), "Fix the test\n\nThen push");
    assert_eq!(window.panel.error.as_deref(), Some(UNCONFIRMED));
    assert!(window.shows().is_empty() && window.panel.post.late().is_none());
    let sends = |window: &Window| {
        let log = window.log();
        log.iter().filter(|row| row.starts_with("send")).count()
    };
    assert_eq!(sends(&window), 0);

    window.press(Request::Send { interrupt: false });
    window.settles();
    assert_eq!((window.text(), sends(&window)), ("", 1));
    let last = window.log().pop();
    assert_eq!(last.as_deref(), Some("send Fix the test\n\nThen push"));
}

#[test]
fn only_the_newest_words_are_saved_and_before_the_message() {
    let mut window = Window::new();
    window.host.with(|book| book.held.push("codex_draft"));
    window.write("F");
    window.until("the first save", |window| {
        window.panel.post.0.state.lock().unwrap().out.is_some()
    });
    for words in ["Fi", "Fix", "Fix it"] {
        window.write(words);
    }
    window.press(Request::Send { interrupt: false });
    assert_eq!(window.shows(), ["Fix it"]);
    window.host.with(|book| book.held.clear());
    window.settles();
    assert_eq!(window.log(), ["save F", "save Fix it", "send Fix it"]);
}

#[test]
fn words_of_another_window_stay_until_a_person_decides() {
    let mut window = Window::new();
    window.host.with(|book| book.held.push("codex_draft"));
    window.send("Mine");
    window.host.with(|book| {
        book.draft.text = "Theirs".into();
        book.draft.version += 1;
        book.held.clear();
    });
    window.until("the refusal", |window| window.panel.draft.conflict);
    window.until("answer", |window| !window.panel.post.open());
    assert_eq!(window.text(), "Mine");
    assert!(window.shows().is_empty() && window.panel.has_unfinished_input());
    assert!(window.log().is_empty());
    let version = window.host.with(|book| book.draft.version);
    window.until("their version", |window| {
        window.panel.view.as_ref().unwrap().draft.version == version
    });
    window.frame(Pressed {
        keep: true,
        ..Pressed::default()
    });
    window.settles();
    assert!(!window.panel.draft.conflict);
    assert_eq!(window.log(), ["save Mine"]);
}

#[test]
fn a_recalled_message_stands_before_what_someone_wrote_since() {
    let mut window = Window::new();
    let queued = serde_json::json!({"id": 9, "text": "Now the notes", "state": "queued"});
    window.host.with(|book| {
        book.queued = vec![serde_json::from_value(queued).unwrap()];
        book.held.push("control_turn");
    });
    window.press(Request::Edit(9));
    window.write("and the docs");
    window.host.with(|book| book.held.clear());
    window.settles();
    assert_eq!(window.text(), "Now the notes\n\nand the docs");
    assert!(window.panel.focus_reply);
}

#[test]
fn a_message_never_goes_out_without_its_picture() {
    let mut window = Window::new();
    window.host.with(|book| {
        book.held.push("add_codex_image");
        book.refused = Some(("add_codex_image", "This file is no picture."));
    });
    window.frame(Pressed {
        files: vec!["one.png".into(), "two.png".into()],
        ..Pressed::default()
    });
    window.send("Look at this");
    window.host.with(|book| book.held.clear());
    window.settles();
    assert_eq!(window.text(), "Look at this");
    assert!(!window.log().iter().any(|row| row.starts_with("send")));
}

#[test]
fn an_answer_leaves_the_box_and_the_hosts_copy() {
    let mut window = Window::new();
    let question = Question {
        id: "one".into(),
        text: "Which color?".into(),
        options: vec!["Blue".into()],
        free: true,
        secret: false,
        plan: false,
    };
    let prompt = Prompt::Questions {
        questions: vec![question],
    };
    window.host.with(|book| {
        book.pending = vec![ChatRequest { id: 7, prompt }];
        book.held.push("codex_answer");
    });
    window.until("the question", |window| {
        !window.panel.view.as_ref().unwrap().pending.is_empty()
    });
    window.write("Red");
    window.press(Request::Answer(7));
    assert_eq!((window.text(), window.shows()), ("", vec!["Red".into()]));
    window.host.with(|book| book.held.clear());
    window.settles();
    assert_eq!(window.log(), ["save Red", "answer Red", "save "]);
}

#[test]
fn yolo_says_why_it_did_not_change() {
    let mut window = Window::new();
    window.host.with(|book| book.held.push("set_codex_yolo"));
    let line = Line {
        ctx: &window.ctx,
        endpoint: &window.host.place.endpoint,
        session: 3,
    };
    let action = Box::new(Action::SetCodexYolo {
        session: 3,
        enabled: true,
        version: 0,
        seen: Some(Vec::new()),
    });
    window
        .panel
        .order(line, &window.client, Order::Yolo(action));
    window.frame(Pressed::default());
    assert!(window.panel.yolo_problem.is_none());
    window.host.with(|book| book.held.clear());
    window.until("the reason", |window| window.panel.yolo_problem.is_some());
    assert!(window.log().is_empty());
}

#[test]
fn a_closed_page_still_sends_what_someone_sent() {
    let mut window = Window::new();
    window.host.with(|book| book.held.push("codex_send"));
    window.send("Fix the test");
    window.write("Then push");
    window.panel = ChatPanel::default();
    window.host.with(|book| book.held.clear());
    let sent = ["save Fix the test", "send Fix the test", "save Then push"];
    window.until("the last words", |window| window.log() == sent);
    window.until("the draft", |window| window.text() == "Then push");
}

#[test]
fn what_someone_chose_in_a_dialog_goes_to_the_conversation_that_asked() {
    let mut window = Window::new();
    let dialog = MadeUp::over(&window.ctx);
    let choose = |window: &mut Window| {
        let choosing = &mut window.panel.choosing;
        choosing.open(&window.ctx, images::choose(), Wants::Reply);
        assert!(window.panel.chooses());
    };
    // The conversation goes on while the dialog is open.
    choose(&mut window);
    window.write("Look at these");
    window.settles();
    dialog.choose(["1.png", "2.png", "3.png", "4.png", "5.png"]);
    window.frame(Pressed::default());
    window.settles();
    let mut log = vec!["save Look at these", "attach", "attach", "attach", "attach"];
    assert_eq!(window.log(), log);

    // Nobody chose anything.
    choose(&mut window);
    dialog.cancel();
    window.frame(Pressed::default());
    assert!(!window.panel.chooses());

    // The words of another window come first.
    choose(&mut window);
    window.panel.draft.conflict = true;
    dialog.choose(["6.png"]);
    window.frame(Pressed::default());
    assert!(window.panel.chooses());
    assert_eq!(window.log(), log);
    window.panel.draft.conflict = false;
    window.frame(Pressed::default());
    window.settles();
    log.push("attach");
    assert_eq!(window.log(), log);

    let image = ImageAttachment {
        id: 8,
        name: "plan.png".into(),
        copied: true,
    };
    let copy = Some((window.session.id, image));
    window.frame(Pressed {
        copy,
        ..Pressed::default()
    });
    dialog.choose(["copy.png"]);
    window.frame(Pressed::default());
    window.settles();
    log.push("copy 8 to copy.png");
    assert_eq!(window.log(), log);
    let asked = dialog.asked();
    let last = asked.last().unwrap();
    assert!(last.contains("plan.png") && last.contains("Images"));

    // The panel shows another conversation when the answer comes.
    choose(&mut window);
    window.session.id += 1;
    window.frame(Pressed::default());
    dialog.choose(["7.png"]);
    window.until("the other conversation", |window| {
        window.panel.view.is_some()
    });
    window.settles();
    assert!(!window.panel.chooses());
    assert_eq!(window.log(), log);
}

#[test]
fn words_that_come_back_keep_their_quotes() {
    let words = |text: &str, quote: Option<&str>| Words {
        text: text.into(),
        quote: quote.and_then(Quote::from_visible_text),
    };
    let both = words("One", None).and(words("Two", None));
    assert_eq!(both, words("One\n\nTwo", None));
    let both = words("One", None).and(words("Two", Some("said")));
    assert_eq!(both, words("One\n\nTwo", Some("said")));
    let both = words("One", Some("first")).and(words("Two", Some("second")));
    assert_eq!(both.quote.unwrap().as_str(), "first");
    assert!(both.text.starts_with("One\n\n") && both.text.contains("second"));
    assert!(both.text.ends_with("Two"));
    assert_eq!(words("", None).and(words("Two", None)), words("Two", None));
    assert_eq!(words("One", None).and(words("", None)), words("One", None));
}
