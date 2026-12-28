//! The line about what the agent waits for, with the test as its computer.
use super::{shells::Beside, *};
use togle_native_reach::DeviceChat;
use togle_session::AgentStatus;

const COMMAND: &str = "The agent needs permission for one command.";
const EDITS: &str = "The agent needs permission to change files.";
const QUESTION: &str = "The agent needs an answer before it can continue.";

fn waits(pending: Value) -> Beside {
    let row = json!({"canSend": true, "state": "waiting", "pending": pending});
    let mut beside = Beside::of(agent(row));
    beside.draw(Vec::new());
    beside
}

fn command() -> Value {
    json!({
        "id": "6", "kind": "command", "command": "npm publish", "folder": "/work/shop",
        "approval": "a".repeat(43),
    })
}

fn question(answer: Value) -> Value {
    json!({
        "id": "3", "kind": "question", "question": "Which tag?", "choices": ["next", "latest"],
        "nativeAnswer": answer,
    })
}

fn chat(pending: Value, can_send: bool) -> DeviceChat {
    let chat = json!({"task": "7", "activity": [], "canSend": can_send, "pending": pending});
    serde_json::from_value(chat).unwrap()
}

/// The agent says with its next screen how it stands.
fn says(beside: &mut Beside, status: AgentStatus) {
    let page = &mut beside.page.page;
    page.shared.mailbox().result = Some(Ok(Rendered {
        pane: page.selected_pane(),
        frame: Some(screen(1_000)),
        marks: Default::default(),
        place: place(0, Wheel::History),
        frame_taken: None,
        taken: None,
        instant: true,
        helps: false,
        history: 0,
        yolo: None,
        usage: None,
        offer: Some(offer(&["a", "b"])),
        agent_status: Some(status),
    }));
    beside.draw(Vec::new());
}

#[test]
fn a_command_and_a_question_lead_to_the_conversation() {
    let edit = json!({
        "id": "8", "kind": "edit", "files": ["src/a.ts"], "folder": "/work/shop",
        "approval": "a".repeat(43),
    });
    for (asks, words, button) in [
        (command(), COMMAND, "Review command"),
        (edit, EDITS, "Review changes"),
        (question(Value::Null), QUESTION, "Open question"),
    ] {
        let mut beside = waits(json!([asks]));
        assert!(beside.shows(words), "{words}");
        assert!(!beside.shows("npm publish") && !beside.shows("Which tag?"));
        let pressed = beside.press(button);
        assert!(matches!(pressed, Some(ViewAction::Chat)), "{button}");
    }
}

#[test]
fn the_line_stays_away_from_what_this_phone_may_not_answer() {
    let mut only_there = command();
    only_there.as_object_mut().unwrap().remove("approval");
    // The agent goes on beside a question with its own answer.
    let beside = question(json!("a".repeat(43)));
    let sign_in = json!({
        "id": "4", "kind": "question", "question": "Sign in to GitHub on ChatGPT.",
        "appSignIn": "https://chatgpt.com/apps/github/asdk_app_1",
    });
    for asks in [only_there, beside, sign_in] {
        let shown = waits(json!([asks]));
        for words in [COMMAND, EDITS, QUESTION] {
            assert!(!shown.shows(words), "{words}: {asks}");
        }
    }
}

#[test]
fn the_phone_reads_what_the_agent_asks_as_long_as_it_waits() {
    let mut beside = Beside::of(agent(json!({"canSend": true})));
    let now = Instant::now();
    assert!(!beside.page.page.reads_requests(now), "it waits for nobody");
    // The terminal says only that the agent waits.
    says(&mut beside, AgentStatus::Waiting);
    assert!(!beside.shows(COMMAND));
    assert!(beside.page.page.reads_requests(now));
    assert!(!beside.page.page.reads_requests(now), "one is on its way");
    beside.page.page.heard(&chat(json!([command()]), true));
    beside.draw(Vec::new());
    assert!(beside.shows(COMMAND));
    let later = now + Duration::from_secs(5);
    assert!(beside.page.page.reads_requests(later));
    // It goes on before that answer comes.
    says(&mut beside, AgentStatus::Working);
    assert!(!beside.shows(COMMAND));
    beside.page.page.heard(&chat(json!([command()]), true));
    beside.draw(Vec::new());
    assert!(!beside.shows(COMMAND));
    assert!(
        !beside
            .page
            .page
            .reads_requests(later + Duration::from_secs(5))
    );
    // The next wait is read at once.
    says(&mut beside, AgentStatus::Waiting);
    assert!(beside.page.page.reads_requests(later));
    beside
        .page
        .page
        .heard(&chat(json!([question(Value::Null)]), true));
    beside.draw(Vec::new());
    assert!(beside.shows(QUESTION));
    // Without the right to reply nobody can answer it from here.
    let withdrawn = chat(json!([question(Value::Null)]), false);
    beside.page.page.heard(&withdrawn);
    beside.draw(Vec::new());
    assert!(!beside.shows(QUESTION));
}
