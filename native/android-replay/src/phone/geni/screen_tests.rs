//! Drives the page by the names that a screen reader speaks.
use super::super::agents::Agents;
use super::*;
use egui::{CentralPanel, Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use togle_session::{AttentionId, geni_workspace::Target};

struct Screen {
    ctx: Context,
    chat: Panel,
    scope: DeviceGeniScope,
    agents: Agents,
    working: bool,
    /// The list of decisions lies over the page.
    decisions: bool,
}

impl Screen {
    fn new() -> Self {
        let ctx = Context::default();
        ctx.enable_accesskit();
        togle_native_terminal::theme::apply(&ctx);
        let scope = DeviceGeniScope {
            grant: "g".into(),
            connection: "c".into(),
        };
        let hosts = vec![("pc".into(), "Laptop".into())];
        let mut agents = Agents::default();
        agents.configure(&hosts, &hosts, true);
        let chat = Panel {
            open: true,
            verified: true,
            chosen: Some("pc".into()),
            live_scope: Some(scope.clone()),
            skill_scope: Some(scope.clone()),
            hosts,
            ..Panel::default()
        };
        Self {
            ctx,
            chat,
            scope,
            agents,
            working: false,
            decisions: false,
        }
    }

    /// One agent on the computer waits for a review.
    fn wait_for_review(&mut self, unread: bool) -> AttentionId {
        let report = serde_json::from_value(serde_json::json!({
            "tasks":[{"key":"7", "title":"Invoice import", "folder":"Project",
                "agent":"claude", "state":"waiting", "mine":true, "remoteTerminal":true,
                "nativeNotice":{"id":{"session":7,"request":1},"question":false,"unread":unread}}]
        }));
        self.agents.receive("pc", &report.unwrap());
        AttentionId {
            session: 7,
            request: 1,
        }
    }

    /// Returns each control's name and place, and what the page asked for.
    fn draw(&mut self, events: Vec<Event>) -> (Vec<(String, Rect)>, Option<Command>) {
        let mut command = None;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(390., 760.))),
            events,
            ..Default::default()
        };
        let output = self.ctx.run(input, |ctx| {
            let frame = egui::Frame::NONE;
            CentralPanel::default().frame(frame).show(ctx, |ui| {
                let around = Around {
                    private: false,
                    decisions: self.decisions,
                };
                command = self.chat.contents(ui, &self.agents, self.working, around);
            });
        });
        let update = output.platform_output.accesskit_update.unwrap();
        let named = |node: &egui::accesskit::Node| {
            let area = node.bounds()?;
            let [left, top] = [area.x0 as f32, area.y0 as f32];
            let [right, bottom] = [area.x1 as f32, area.y1 as f32];
            let place = Rect::from_min_max(egui::pos2(left, top), egui::pos2(right, bottom));
            // A text says itself, and a control has a name.
            let name = node.label().or_else(|| node.value())?;
            Some((name.to_owned(), place))
        };
        let nodes = update.nodes.iter();
        let names = nodes
            .filter(|(_, node)| !node.is_disabled())
            .filter_map(|(_, node)| named(node))
            .collect();
        (names, command)
    }

    fn sees(&mut self, label: &str) -> bool {
        self.draw(Vec::new());
        let (names, _) = self.draw(Vec::new());
        names.iter().any(|(name, _)| name == label)
    }

    /// Returns what the tap asked for.
    fn tap(&mut self, label: &str) -> Option<Command> {
        // The finger left the screen after the last tap.
        self.draw(vec![Event::PointerGone]);
        let (names, _) = self.draw(Vec::new());
        let found = names.iter().find(|(name, _)| name == label);
        let at = found.expect(label).1.center();
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.draw(vec![Event::PointerMoved(at), press(true)]);
        self.draw(vec![press(false)]).1
    }
}

#[test]
fn an_unknown_command_shows_the_list_and_a_choice_waits_in_the_box() {
    let mut screen = Screen::new();
    screen.chat.draft.text = "/nothing".into();
    assert!(screen.tap("Send to Geni").is_none());
    assert!(screen.sees("Geni commands"));
    // Only the managing computer saves preferences, creates skills and signs in.
    let (names, _) = screen.draw(Vec::new());
    let lists = |words: &str| names.iter().any(|(name, _)| name.contains(words));
    assert!(lists("/activity") && lists("/tasks"));
    for away in ["/remember", "/create", "/connect-profile", "/setup-vps"] {
        assert!(!lists(away), "{away}");
    }
    let row = names
        .iter()
        .find(|(name, _)| name.starts_with("/activity "));
    let row = row.expect("the row").0.clone();
    assert!(screen.tap(&row).is_none());
    assert!(screen.chat.draft.text.starts_with("/activity"));
    assert!(screen.chat.dialog.is_none() && screen.chat.submitted.is_none());
}

/// PLN request: a model could promise checks that no sleeping computer runs, so
/// the phone answers itself.
#[test]
fn checks_while_the_laptop_is_closed_ask_no_model() {
    let mut screen = Screen::new();
    screen.chat.draft.text = "Keep checking while my laptop is closed".into();
    assert!(screen.tap("Send to Geni").is_none());
    assert!(screen.chat.draft.is_empty() && screen.chat.submitted.is_none());
    let (names, _) = screen.draw(Vec::new());
    let says = |words: &str| names.iter().any(|(name, _)| name.contains(words));
    assert!(says("can’t check anything while it sleeps"));
    assert!(!says("Togle Pro") && !says("osted"));
    let asked = screen.tap("View schedules");
    assert!(matches!(asked, Some(Command::ViewSchedule)));
    let asked = screen.tap("View devices");
    assert!(matches!(asked, Some(Command::Settings { devices: true })));
}

/// HST-01: the page keeps the last six exchanges, for twenty minutes.
#[test]
fn a_temporary_chat_keeps_six_exchanges_for_a_while() {
    let mut screen = Screen::new();
    let chat = &mut screen.chat;
    for count in 0..8 {
        let known = assistant::Known::Work;
        chat.messages.known(format!("Question {count}"), known);
    }
    chat.previous = Some("turn".into());
    let start = Instant::now();
    chat.let_go(start);
    let first = chat
        .messages
        .past()
        .next()
        .map(|past| past.question.to_owned());
    assert_eq!(chat.messages.past().len(), 6);
    assert_eq!(first.as_deref(), Some("Question 2"));
    let minutes = |count: u64| Duration::from_secs(count * 60);
    chat.let_go(start + minutes(19));
    assert_eq!(chat.messages.past().len(), 6);
    // Another answer starts the time again.
    let known = assistant::Known::Work;
    chat.messages.known("Question 8".into(), known);
    chat.let_go(start + minutes(19));
    chat.let_go(start + minutes(38));
    assert_eq!(chat.messages.past().len(), 6);
    chat.let_go(start + minutes(39));
    assert!(chat.messages.is_empty() && chat.previous.is_none());

    // The computer keeps a shared history.
    chat.shared_history = true;
    chat.messages.known("Kept".into(), assistant::Known::Work);
    chat.let_go(start + minutes(40));
    chat.let_go(start + minutes(90));
    assert_eq!(chat.messages.past().len(), 1);
}

/// ASK-08: a goal is reviewed first, and the draft stays.
#[test]
fn a_goal_goes_to_its_review() {
    let mut screen = Screen::new();
    screen.chat.draft.text = "Half a thought".into();
    let empty = |asked: Option<Command>| {
        let goes = matches!(&asked, Some(Command::PlanGoal(words)) if words.is_empty());
        assert!(goes, "a review");
    };
    empty(screen.tap("Plan a goal"));
    assert_eq!(screen.chat.draft.text, "Half a thought");
    screen.chat.draft.text = "/goal".into();
    empty(screen.tap("Send to Geni"));
    assert!(screen.chat.draft.is_empty());
    let (scope, goal) = (
        screen.scope.clone(),
        Target::Goal("Check the labels".into()),
    );
    screen
        .chat
        .open_target(scope, goal, "/goal Check the labels");
    let asked = screen.draw(Vec::new()).1;
    assert!(matches!(&asked, Some(Command::PlanGoal(words)) if words == "Check the labels"));
    // A link in an answer names no goal yet.
    let scope = screen.scope.clone();
    screen
        .chat
        .open_target(scope, Target::Goal(String::new()), "");
    empty(screen.draw(Vec::new()).1);
}

/// ASK-13. The app looks for checks of GitHub before it says that none exist.
#[test]
fn a_question_for_github_goes_to_its_checks_or_says_why_there_are_none() {
    let mut screen = Screen::new();
    screen.chat.draft.text = "/github-agent".into();
    assert!(matches!(screen.tap("Send to Geni"), Some(Command::Github)));
    assert!(screen.chat.draft.is_empty());
    assert!(!screen.sees("No GitHub setup or request was started."));
    screen.chat.explain_github();
    assert!(screen.sees("No GitHub setup or request was started."));
}

/// The phone knows the sessions of its computers, so no model has to answer.
#[test]
fn updates_are_an_answer_that_opens_its_sessions() {
    let mut screen = Screen::new();
    screen.wait_for_review(false);
    let ask = |screen: &mut Screen, words: &str| {
        screen.chat.draft.text = words.into();
        assert!(screen.tap("Send to Geni").is_none(), "{words}");
        assert!(screen.chat.draft.is_empty() && screen.chat.submitted.is_none());
    };
    ask(&mut screen, "Get updates from Codex");
    assert!(screen.sees("No matching sessions. Try a project, agent or computer name."));
    ask(&mut screen, "/updates laptop waiting");
    assert!(screen.sees("1 matching session"));
    let (names, _) = screen.draw(Vec::new());
    let mut names = names.into_iter().map(|(name, _)| name);
    let row = names.find(|name| name.starts_with("Invoice import"));
    let asked = screen.tap(&row.expect("the session"));
    assert!(matches!(
        &asked,
        Some(Command::Session { device, key, geni: false }) if device == "pc" && key == "7"
    ));
    // A link in an answer shows the same.
    let scope = screen.scope.clone();
    let all = Target::Updates(String::new());
    screen.chat.open_target(scope, all, "");
    assert!(screen.sees("Show agent updates"));
}

/// A draft from before the access changed goes nowhere before someone read it.
#[test]
fn a_draft_for_another_connection_is_read_first() {
    let mut screen = Screen::new();
    let words = "Tell Maya about the date";
    let write = |screen: &mut Screen| {
        screen.chat.draft.text = words.into();
        screen.chat.draft.connection_changed();
    };
    write(&mut screen);
    assert!(screen.sees("Unsent draft") && !screen.sees(words));
    assert!(!screen.sees("Send to Geni") && !screen.sees("Use draft here"));
    screen.tap("Review draft");
    assert!(screen.sees(words));
    screen.tap("Use draft here");
    assert_eq!(screen.chat.draft.text, words);
    assert!(screen.sees("Send to Geni"));

    // Nobody can go on with it while no computer answers.
    write(&mut screen);
    screen.chat.chosen = None;
    screen.tap("Review draft");
    assert!(screen.sees(words) && screen.sees("Reconnect to use this draft."));
    assert!(!screen.sees("Use draft here"));
    screen.tap("Discard draft");
    assert!(screen.chat.draft.is_empty());
    assert!(!screen.sees("Unsent draft"));
}

#[test]
fn the_list_of_computers_says_which_of_them_can_answer() {
    let mut screen = Screen::new();
    screen.chat.chosen = None;
    let mut hosts = screen.chat.hosts.clone();
    hosts.push(("vps".into(), "Cloud".into()));
    screen.agents.configure(&hosts, &hosts[..1], true);
    screen.chat.hosts = hosts;
    let mut says = |host: &str, access| screen.chat.status.insert(host.into(), access);
    says("pc", Availability::Ready);
    says("vps", Availability::Denied);
    assert!(screen.sees("Choose where Geni runs"));
    // Nobody can press it, and the words below say what helps.
    assert!(!screen.sees("Cloud, VPS · Phone access is off"));
    let help = screen.chat.status["vps"].guidance(true).unwrap();
    assert!(screen.sees(help));
    let laptop = "Laptop, Computer · Available";
    assert!(screen.tap(laptop).is_none());
    assert_eq!(screen.chat.wanted.as_deref(), Some("pc"));

    let status = &mut screen.chat.status;
    status.insert("pc".into(), Availability::Denied);
    assert!(screen.sees("Allow this phone to use Geni") && !screen.sees(laptop));
    let asked = screen.tap("Check again");
    assert!(matches!(asked, Some(Command::Discover(id)) if id == "pc"));
}

/// HST-03: a clear needs a yes to what is on the screen.
#[test]
fn clearing_asks_first_and_not_about_turns_that_came_later() {
    let mut screen = Screen::new();
    assert!(!screen.sees("Clear conversation"));
    let ask = |screen: &mut Screen, question: &str| {
        let known = assistant::Known::Work;
        screen.chat.messages.known(question.into(), known);
    };
    ask(&mut screen, "What runs?");
    screen.chat.draft.text = "Half a thought".into();
    screen.tap("Clear conversation");
    assert!(screen.sees("Clear temporary chat?"));
    ask(&mut screen, "What waits?");
    assert!(screen.sees("The conversation changed. Review it again before clearing."));
    assert!(!screen.sees("Clear temporary chat"));
    screen.tap("Cancel");
    assert_eq!(screen.chat.messages.past().len(), 2);
    screen.tap("Clear conversation");
    screen.tap("Clear temporary chat");
    assert!(screen.chat.messages.is_empty());
    assert_eq!(screen.chat.draft.text, "Half a thought");
}

#[test]
fn earlier_messages_on_the_phone_keep_the_current_turn_and_check_the_grant() {
    use togle_session::geni_history::{Command as History, View};
    let mut screen = Screen::new();
    let part = |id: &str, words: &str, earlier: bool| -> View {
        serde_json::from_value(serde_json::json!({
            "at":"revision", "earlier":earlier, "turns":[
                {"id":id, "at":1, "question":words, "answer":"Done", "model":null}
            ]
        }))
        .unwrap()
    };
    screen.chat.messages.configure(true);
    screen
        .chat
        .messages
        .receive(part("new", "Current question", true), false);
    assert!(screen.sees("Show earlier messages"));
    let answer = screen
        .tap("Show earlier messages")
        .or_else(|| screen.draw(Vec::new()).1);
    let Some(Command::Request(host, request @ Request::History { .. })) = answer else {
        panic!("Expected a request for the preceding page")
    };
    assert_eq!(host, "pc");
    assert!(
        matches!(&request, Request::History { scope, command: History::Earlier { before } }
        if scope == &screen.scope && before == "new")
    );
    let answer = || Reply::History {
        data: part("old", "Original question", false),
    };
    screen.chat.verified = false;
    screen.chat.received(
        host.clone(),
        Request::History {
            scope: screen.scope.clone(),
            command: History::Earlier {
                before: "new".into(),
            },
        },
        answer(),
    );
    assert!(screen.chat.messages.has_earlier());
    screen.chat.verified = true;
    screen.chat.received(host, request, answer());
    assert!(!screen.chat.messages.has_earlier());
    assert!(screen.sees("Original question") && screen.sees("Current question"));
    assert!(!screen.sees("Show earlier messages"));
}

/// HST-03: another device can write while the question is open.
#[test]
fn a_question_about_clearing_still_reads_the_saved_conversation() {
    use togle_session::geni_history::{Command as History, View};
    let mut screen = Screen::new();
    let saved = |at: &str, id: &str| -> View {
        let turn = serde_json::json!({
            "id": id, "at": 1, "question": "What runs?", "answer": "Two agents.", "model": null
        });
        serde_json::from_value(serde_json::json!({"at": at, "turns": [turn]})).unwrap()
    };
    let changed = "The conversation changed. Review it again before clearing.";
    screen.chat.messages.configure(true);
    screen.chat.messages.receive(saved("one", "a"), false);
    screen.tap("Clear conversation");
    assert!(screen.sees("Clear saved conversation?") && !screen.sees(changed));
    screen.chat.messages.refresh();
    screen.working = true;
    assert!(screen.draw(Vec::new()).1.is_none());
    screen.working = false;
    let Some(Command::Request(host, Request::History { command, .. })) = screen.draw(Vec::new()).1
    else {
        panic!("the conversation is read")
    };
    assert_eq!(host, "pc");
    assert!(matches!(command, History::Open { known: Some(known) } if known == "one"));
    screen.chat.messages.receive(saved("two", "b"), false);
    assert!(screen.sees(changed));
    assert!(!screen.sees("Clear saved chat"));
}

/// A suggestion goes out by itself, and the draft stays.
#[test]
fn a_suggestion_is_sent_without_the_words_in_the_box() {
    let mut screen = Screen::new();
    screen.chat.draft.text = "Half a thought".into();
    let asked = |sent: &Option<Command>| match sent {
        Some(Command::Request(_, Request::Workspace { prompt, .. })) => prompt.text.clone(),
        _ => panic!("a question"),
    };
    let sent = screen.tap("What needs my attention?");
    assert_eq!(asked(&sent), "What needs my attention?");
    assert_eq!(screen.chat.draft.text, "Half a thought");

    // It fails. Nobody typed it, so it stays out of the draft.
    let Some(Command::Request(host, request)) = sent else {
        panic!("a question")
    };
    let ticket = "t".to_owned();
    let answer = Request::Answer {
        scope: screen.scope.clone(),
        ticket: ticket.clone(),
    };
    let chat = &mut screen.chat;
    chat.received(host.clone(), request, Reply::Started { ticket });
    let message = "Offline".to_owned();
    chat.received(host, answer, Reply::Error { message });
    assert_eq!(chat.draft.text, "Half a thought");
    let sent = screen.tap("Send to Geni");
    assert_eq!(asked(&sent), "Half a thought", "a suggestion goes out once");
}

#[test]
fn a_question_that_comes_back_leaves_the_cursor_in_the_new_words() {
    use egui::{
        text::{CCursor, CCursorRange},
        text_edit::TextEditState,
    };
    let mut screen = Screen::new();
    screen.chat.draft.text = "And tomorrow?".into();
    screen.chat.ticket = Some("t".into());
    screen.chat.submitted = Some("What is new?".into());
    screen.chat.by_hand = true;
    screen.draw(Vec::new());
    let editor = screen.chat.draft.editor();
    let mut state = TextEditState::load(&screen.ctx, editor).unwrap_or_default();
    let cursor = CCursorRange::one(CCursor::new(3));
    state.cursor.set_char_range(Some(cursor));
    state.store(&screen.ctx, editor);
    let stop = Request::Cancel {
        scope: screen.scope.clone(),
        ticket: "t".into(),
    };
    screen.chat.received("pc".into(), stop, Reply::Canceled);
    for _ in 0..2 {
        screen.draw(Vec::new());
        let state = TextEditState::load(&screen.ctx, editor).expect("the box");
        let at = state.cursor.char_range().expect("a cursor").primary.index;
        let before: String = screen.chat.draft.text.chars().take(at).collect();
        assert_eq!(before, "What is new?\n\nAnd");
    }
}

#[test]
fn a_stop_during_an_answer_check_is_sent_once_when_the_connection_is_free() {
    let mut screen = Screen::new();
    screen.chat.ticket = Some("t".into());
    screen.chat.submitted = Some("What is waiting?".into());
    screen.chat.begin(true);
    screen.working = true;
    assert!(!screen.sees("Send to Geni"));
    assert!(screen.tap("Stop answer").is_none());
    screen.working = false;
    let sent = screen.draw(Vec::new()).1;
    assert!(
        matches!(sent, Some(Command::Request(_, Request::Cancel { ticket, .. })) if ticket == "t")
    );
    assert!(screen.draw(Vec::new()).1.is_none());

    // The answer arrived first. Nothing is left to stop.
    screen.working = true;
    assert!(screen.tap("Stop answer").is_none());
    screen.chat.ticket = None;
    screen.working = false;
    let next = screen.draw(Vec::new()).1;
    assert!(!matches!(
        next,
        Some(Command::Request(_, Request::Cancel { .. }))
    ));
}

#[test]
fn agents_that_wait_count_as_read_once_the_decisions_show() {
    let mut screen = Screen::new();
    let id = screen.wait_for_review(true);
    assert!(screen.draw(Vec::new()).1.is_none());
    screen.decisions = true;
    let asked = screen.draw(Vec::new()).1;
    assert!(matches!(
        asked,
        Some(Command::Request(host, Request::ReadAttention { ids, .. })) if host == "pc" && ids == [id]
    ));
    // A computer that no longer answers this phone hears nothing.
    screen.chat.verified = false;
    assert!(screen.draw(Vec::new()).1.is_none());
    screen.chat.verified = true;
    screen.wait_for_review(false);
    assert!(screen.draw(Vec::new()).1.is_none());
}

#[test]
fn preferences_skills_and_sign_ins_are_left_to_the_computer() {
    let mut screen = Screen::new();
    for words in [
        "/remember Show blockers first",
        "/create",
        "/connect-profile",
        "/setup-vps",
    ] {
        screen.chat.draft.text = words.into();
        assert!(screen.tap("Send to Geni").is_none(), "{words}");
        assert!(screen.sees("Use the managing computer"), "{words}");
        assert!(!screen.chat.settings && !screen.chat.server.edited());
        screen.chat.dialog = None;
    }
}

/// The gear and the commands lead to the settings of this phone, which show
/// what it can change there.
#[test]
fn the_commands_for_the_settings_open_the_page_about_geni() {
    let mut screen = Screen::new();
    screen.chat.skills.configure(true);
    screen.chat.server.models.configure(true);
    for words in ["/settings", "/skills", "/models"] {
        screen.chat.draft.text = words.into();
        let asked = screen.tap("Send to Geni");
        let opens = matches!(asked, Some(Command::Settings { devices: false }));
        assert!(opens, "{words}");
        assert!(screen.chat.draft.is_empty() && screen.chat.error.is_none());
    }
    screen.chat.skills.configure(false);
    screen.chat.draft.text = "/skills".into();
    assert!(screen.tap("Send to Geni").is_none());
    assert_eq!(screen.chat.draft.text, "/skills");
    assert!(screen.chat.error.is_some());
}

#[test]
fn a_press_during_an_access_check_waits_for_the_connection() {
    use super::ServerPress;
    use togle_native_terminal::pages::settings::skills::Press;
    use togle_session::skills::{SkillCommand, SkillResult, SkillRevision};
    let mut screen = Screen::new();
    let at = SkillRevision {
        id: "one".into(),
        version: 1,
    };
    screen.working = true;
    for press in [Press::Ask(Some(at.clone())), Press::Remove(at.clone())] {
        let ctx = screen.ctx.clone();
        screen.chat.change_server(&ctx, ServerPress::Skill(press));
        assert!(screen.draw(Vec::new()).1.is_none());
    }
    screen.working = false;
    let sent = screen.draw(Vec::new()).1;
    let Some(Command::Request(host, request)) = sent else {
        panic!("a request to the server")
    };
    let Request::Skills {
        command: SkillCommand::Delete { at: gone },
        ..
    } = &request
    else {
        panic!("another request")
    };
    assert!(*gone == at && screen.chat.has_input());
    let next = screen.draw(Vec::new()).1;
    let skills =
        |next: &Option<Command>| matches!(next, Some(Command::Request(_, Request::Skills { .. })));
    assert!(!skills(&next), "it goes out once");
    let data = SkillResult::Catalog { skills: Vec::new() };
    screen.chat.received(host, request, Reply::Skills { data });
    assert!(!screen.chat.has_input() && screen.chat.server.problem.is_none());
}

#[test]
fn an_answer_with_an_action_shows_its_review_before_sending_anything() {
    use togle_session::geni_work::{Outcome, Request as Work, Response, Review};
    let mut screen = Screen::new();
    screen.chat.work.configure(true);
    let ticket = "a".repeat(32);
    let review = Review {
        ticket: ticket.clone(),
        title: "Send a message".into(),
        button: "Review message".into(),
        geni: "Laptop".into(),
        runs_on: "Studio".into(),
        confirm: "Send message".into(),
        ..Default::default()
    };
    screen.chat.ticket = Some("current".into());
    screen.chat.tracking_work = true;
    screen.chat.submitted = Some("Ask the agent to check the draft".into());
    let incoming = Request::Answer {
        scope: screen.scope.clone(),
        ticket: "current".into(),
    };
    let result = Reply::Answer {
        text: "Review the message.".into(),
        receipt: None,
        work: Some(Box::new(Outcome {
            reviews: vec![review],
            ..Default::default()
        })),
    };
    screen.chat.received("pc".into(), incoming, result);
    let Some(Command::Request(_, overview)) =
        screen.chat.work_request("pc", screen.scope.clone(), false)
    else {
        panic!("missing overview")
    };
    screen.chat.received(
        "pc".into(),
        overview,
        Reply::Work {
            data: Response::Overview {
                overview: Box::default(),
            },
        },
    );
    // The review stands in the answer, and the yes is right below it.
    assert!(screen.sees("Send a message") && screen.sees("Runs on Studio"));
    assert!(!screen.chat.work.writing());
    let Some(Command::Request(host, request)) = screen.tap("Send message") else {
        panic!("missing confirmation")
    };
    assert_eq!(host, "pc");
    assert!(
        matches!(&request, Request::Work { scope, request: Work::Apply { ticket: sent, .. } }
        if scope == &screen.scope && sent == &ticket)
    );
    assert!(screen.draw(Vec::new()).1.is_none());
    screen.chat.received(
        host,
        request,
        Reply::Work {
            data: Response::Done {
                text: "Sent.".into(),
                show: None,
                setting: None,
            },
        },
    );
    assert!(!screen.chat.work.shown());
    assert!(!screen.sees("Send message") && screen.sees("Sent."));
    assert_eq!(screen.chat.completed.as_deref(), Some("Sent."));
}

#[test]
fn work_progress_is_ephemeral_and_stays_on_the_issuing_grant() {
    use togle_session::geni_work::{Progress, Request as Work, Response, Stage};
    let mut screen = Screen::new();
    let chat = &mut screen.chat;
    chat.work.configure(true);
    chat.tracking_work = true;
    chat.watch_next = true;
    chat.ticket = Some("current".into());
    chat.submitted = Some("What needs me?".into());
    let Some(Command::Request(_, request)) = chat.next() else {
        panic!()
    };
    assert!(
        matches!(&request, Request::Work { request: Work::Watch { ticket }, .. } if ticket == "current")
    );
    let progress = Progress {
        stage: Stage::Sessions,
        text: "Checking now".into(),
        done: false,
    };
    let response = || Reply::Work {
        data: Response::Progress {
            progress: progress.clone(),
        },
    };
    let mut stale = screen.scope.clone();
    stale.grant = "previous".into();
    let watch = Work::Watch {
        ticket: "current".into(),
    };
    chat.received(
        "pc".into(),
        Request::Work {
            scope: stale,
            request: watch,
        },
        response(),
    );
    assert!(chat.progress.is_none());
    chat.received("pc".into(), request, response());
    assert_eq!(chat.progress.as_ref(), Some(&progress));
    assert!(chat.messages.is_empty());
    chat.last_check = None;
    let Some(Command::Request(host, answer @ Request::Answer { .. })) = chat.next() else {
        panic!()
    };
    chat.received(
        host,
        answer,
        Reply::Answer {
            text: "Done.".into(),
            receipt: None,
            work: None,
        },
    );
    assert!(chat.progress.is_none());
    assert!(!chat.messages.is_empty());
}
