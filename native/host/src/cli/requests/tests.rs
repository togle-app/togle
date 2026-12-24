//! What the agent asks, as the windows see it.
use super::hook::tests::{Asking, runs, until};
use super::*;
use crate::cli::{
    prompt::Prompt as Status,
    scripted::{Cli, Mode},
};
use serde_json::json;
use togle_session::TerminalNeed;

fn folder() -> &'static Path {
    Path::new("/work")
}

#[test]
fn codex_cards_stay_independent_across_redraws_and_never_auto_answer() {
    use togle_session::codex_questions::Questions;
    let requests = Requests::new(25, true);
    let mut questions = Questions::default();
    let input = json!({"questions":[
        {"title":"Which device?", "options":["Desktop","Phone"]},
        {"title":"Which folder?"}
    ]});
    questions.record(
        &json!({"type":"response_item","payload":{
        "type":"function_call","name":"request_user_input_async","call_id":"call_one",
        "arguments":input.to_string()}}),
        "main",
    );
    assert_eq!(requests.codex(questions.pending()), 27);
    requests.look(Status::Working, None);
    let cards = requests.pending(folder());
    assert_eq!(cards.len(), 2);
    assert_eq!(requests.notice(), (26, true));
    assert_eq!(requests.status(Status::Working), Status::Waiting);
    let Asked::Questions { questions: first } = &cards[0].prompt else {
        panic!("question card")
    };
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].options, ["Desktop", "Phone"]);
    assert!(first[0].free && !first[0].secret);
    assert!(requests.decide(cards[0].id, true, false).is_err());
    requests.set_yolo(true, requests.yolo().version).unwrap();
    assert!(requests.automatic().is_none());
    requests.sent(cards[0].id);
    assert_eq!(requests.codex(questions.pending()), 27);
    assert!(requests.question(cards[0].id).is_none());
    assert_eq!(requests.notice(), (27, true));
    assert_eq!(requests.pending(folder()).len(), 1);
    requests.codex(&[]);
    assert!(requests.pending(folder()).is_empty());
    assert_eq!(requests.status(Status::Working), Status::Working);
    requests.codex(questions.pending());
    assert!(requests.question(cards[1].id).is_none());
    requests.close();
    requests.codex(questions.pending());
    assert!(requests.pending(folder()).is_empty());
}

#[test]
fn a_posted_request_takes_the_place_of_the_prompt_in_the_terminal() {
    let cli = Cli::new(Mode::Working);
    let root = tempfile::tempdir().unwrap();
    let address = Address::open(root.path(), folder(), &cli.requests).unwrap();
    let asking = Asking::post(&address, &runs("cargo test"));
    until(|| cli.requests.asks());
    // The request came before its prompt.
    let chat = cli.journal.chat();
    let id = chat.pending[0].id;
    assert!(chat.asks.is_none() && !chat.working && chat.can_interrupt);
    assert_eq!(cli.journal.live().waiting, 1);
    assert_eq!(cli.journal.attention(), Some((id, false)));
    cli.act(|script| script.mode = Mode::Asking);
    assert_eq!(cli.journal.attention(), Some((id, false)));
    assert!(cli.journal.chat().asks.is_none());
    assert!(cli.journal.decide(id + 1, true, false).is_err());
    assert!(cli.journal.decide(id, true, true).is_err());
    cli.journal.decide(id, true, false).unwrap();
    assert_eq!(asking.decision(), Some(json!({"behavior": "allow"})));
    // The prompt takes a moment to go. Nobody has to look at it.
    let chat = cli.journal.chat();
    assert!(chat.pending.is_empty() && chat.asks.is_none() && chat.working);
    assert_eq!(cli.journal.attention(), None);
    // It is still there: only the terminal can answer it now.
    cli.requests.age(TAKES);
    assert_eq!(cli.journal.chat().asks, Some(TerminalNeed::Approval));
    let (next, _) = cli.journal.attention().unwrap();
    assert!(next > id);
    // The next request gets the number of the prompt that already shows.
    let asking = Asking::post(&address, &runs("cargo doc"));
    until(|| cli.requests.asks());
    assert_eq!(cli.journal.attention(), Some((next, false)));
    // Someone answers it in the terminal, with no window open.
    cli.act(|script| script.mode = Mode::Working);
    cli.journal.advance();
    cli.requests.age(GOES);
    assert_eq!(asking.decision(), None);
    assert!(cli.journal.chat().working);
}

fn helper(command: &str) -> Value {
    let mut event = runs(command);
    event["agent_id"] = json!("a1b2");
    event
}

#[test]
fn a_helper_asks_apart_from_the_prompt_of_its_agent() {
    let cli = Cli::new(Mode::Working);
    let root = tempfile::tempdir().unwrap();
    let address = Address::open(root.path(), folder(), &cli.requests).unwrap();
    let asking = Asking::post(&address, &helper("cargo test"));
    until(|| cli.requests.asks());
    let id = cli.journal.chat().pending[0].id;
    // The agent asks something too, and someone answers that in the terminal.
    cli.act(|script| script.mode = Mode::Asking);
    let own = Asking::post(&address, &runs("cargo doc"));
    until(|| cli.journal.chat().pending.len() == 2);
    cli.act(|script| script.mode = Mode::Working);
    cli.requests.age(GOES);
    assert_eq!(own.decision(), None);
    // The helper still waits, and the agent goes on or rests meanwhile.
    for mode in [Mode::Working, Mode::Idle, Mode::Working] {
        cli.act(|script| script.mode = mode);
        cli.requests.age(TAKES);
        assert_eq!(cli.journal.chat().pending[0].id, id);
        assert_eq!(cli.journal.live().waiting, 1);
    }
    cli.journal.decide(id, true, false).unwrap();
    assert_eq!(asking.decision(), Some(json!({"behavior": "allow"})));
    assert!(cli.journal.chat().working);
}

#[test]
fn whoever_looks_at_the_terminal_finds_the_request_of_a_helper_there() {
    let cli = Cli::new(Mode::Working);
    let root = tempfile::tempdir().unwrap();
    let address = Address::open(root.path(), folder(), &cli.requests).unwrap();
    let asking = Asking::post(&address, &helper("cargo test"));
    until(|| cli.requests.asks());
    let (id, _) = cli.journal.attention().unwrap();
    // The agent's own requests are in both places anyway.
    let own = Asking::post(&address, &runs("cargo doc"));
    until(|| cli.journal.chat().pending.len() == 2);
    cli.journal.viewed();
    assert_eq!(asking.decision(), None);
    let pending = cli.journal.chat().pending;
    assert_eq!(pending.len(), 1);
    cli.journal.decide(pending[0].id, true, false).unwrap();
    assert!(own.decision().is_some());
    // Claude Code takes a moment to draw it. It waits all the time, under the
    // same number.
    assert_eq!(cli.journal.live().waiting, 1);
    assert_eq!(cli.journal.attention(), Some((id, false)));
    cli.act(|script| script.mode = Mode::Asking);
    cli.requests.age(TAKES);
    assert_eq!(cli.journal.attention(), Some((id, false)));
    assert_eq!(cli.journal.chat().asks, Some(TerminalNeed::Approval));
    // While the terminal is in view, the next one goes there at once.
    cli.act(|script| script.mode = Mode::Working);
    cli.journal.viewed();
    assert_eq!(Asking::post(&address, &helper("ls")).decision(), None);
    assert_eq!(cli.journal.live().waiting, 1);
    cli.requests.age(DRAWS);
    assert_eq!(cli.journal.live().waiting, 0, "it never came up");
}

#[test]
fn a_question_is_answered_with_words() {
    let cli = Cli::new(Mode::Working);
    let root = tempfile::tempdir().unwrap();
    let address = Address::open(root.path(), folder(), &cli.requests).unwrap();
    let event = json!({"tool_name": "AskUserQuestion", "tool_input": {
        "questions": [{"question": "Which one?", "options": [{"label": "First"}]}]}});
    let asking = Asking::post(&address, &event);
    until(|| cli.requests.asks());
    let (id, question) = cli.journal.attention().unwrap();
    assert!(question);
    let given = |words: &str| vec![("0".to_owned(), words.to_owned())];
    // A question has no yes, and an empty answer is none.
    assert!(cli.journal.decide(id, true, false).is_err());
    assert!(cli.journal.answer(id, &given(" ")).is_err());
    cli.journal.answer(id, &given("The other one")).unwrap();
    let decision = asking.decision().unwrap();
    let answers = &decision["updatedInput"]["answers"];
    assert_eq!(*answers, json!({"Which one?": "The other one"}));
}

#[test]
fn yolo_answers_what_waits_and_what_comes_until_it_ends() {
    let requests = Arc::new(Requests::new(0, true));
    let root = tempfile::tempdir().unwrap();
    let address = Address::open(root.path(), folder(), &requests).unwrap();
    let yes = Some(json!({"behavior": "allow"}));
    let waiting = Asking::post(&address, &runs("cargo test"));
    let question = json!({"tool_name": "ExitPlanMode", "tool_input": {"plan": "Look first"}});
    let plan = Asking::post(&address, &question);
    until(|| requests.pending(folder()).len() == 2);
    let version = requests.yolo().version;
    assert!(requests.yolo().available && !requests.yolo().enabled);
    let changed = requests.set_yolo(true, version + 1).unwrap_err();
    assert_eq!(changed.to_string(), YOLO_CHANGED);
    requests.set_yolo(true, version).unwrap();
    assert_eq!(waiting.decision(), yes);
    // A person still answers a plan, and a tool that Togle does not know.
    assert_eq!(requests.pending(folder()).len(), 1);
    assert_eq!(Asking::post(&address, &runs("git push")).decision(), yes);
    let new = json!({"tool_name": "NewTool", "tool_input": {"a": 1}});
    let new = Asking::post(&address, &new);
    until(|| requests.pending(folder()).len() == 2);
    requests.end_yolo();
    assert!(!requests.yolo().enabled && requests.yolo().version != version + 1);
    let later = Asking::post(&address, &runs("git push"));
    until(|| requests.pending(folder()).len() == 3);
    requests.close();
    for asking in [plan, new, later] {
        assert_eq!(asking.decision(), None);
    }
    let stopped = requests.set_yolo(true, requests.yolo().version);
    assert_eq!(stopped.unwrap_err().to_string(), YOLO_STOPPED);
    assert!(!requests.yolo().available);
}

fn command(text: &str) -> Shown {
    Shown {
        allow: b'1',
        deny: b'3',
        request: Some((text.into(), Default::default())),
    }
}

#[test]
fn a_prompt_on_the_screen_gets_its_key_once() {
    let requests = Requests::new(7, true);
    let pending = || requests.pending(folder());
    assert_eq!(requests.look(Status::Waiting, Some(command("ls"))), 8);
    // The same prompt, drawn again.
    assert_eq!(requests.look(Status::Waiting, Some(command("ls"))), 8);
    let Asked::Command { folder, .. } = &pending()[0].prompt else {
        panic!("not a command")
    };
    assert_eq!(Path::new(folder), Path::new("/work"));
    assert_eq!(requests.decide(8, true, false).unwrap(), Some(b'1'));
    assert_eq!(requests.decide(8, false, false).unwrap(), Some(b'3'));
    requests.pressed();
    assert!(pending().is_empty() && requests.decide(8, true, false).is_err());
    assert_eq!(requests.status(Status::Waiting), Status::Working);
    // The agent did not take it.
    requests.age(TAKES);
    assert_eq!(pending().len(), 1);
    requests.look(Status::Working, None);
    assert!(pending().is_empty());

    // YOLO presses for the next ones, and also for one that no card shows.
    requests.set_yolo(true, requests.yolo().version).unwrap();
    requests.look(Status::Waiting, Some(command("ls")));
    assert_eq!(requests.automatic(), Some(b'1'));
    requests.pressed();
    assert_eq!(requests.automatic(), None);
    let long = Shown {
        request: None,
        ..command("")
    };
    requests.look(Status::Waiting, Some(long));
    assert_eq!(requests.automatic(), Some(b'1'));
    // Another prompt is not one of them.
    requests.look(Status::Waiting, None);
    assert_eq!(requests.automatic(), None);
}

#[test]
fn stop_ends_yolo() {
    let cli = Cli::new(Mode::Working);
    let version = cli.journal.chat().yolo.version;
    cli.journal.set_yolo(true, version).unwrap();
    assert!(cli.journal.chat().yolo.enabled);
    cli.journal
        .control(togle_session::TurnControl::Stop)
        .unwrap();
    assert!(!cli.journal.chat().yolo.enabled);
    cli.end();
    assert!(!cli.journal.chat().yolo.available);
}

#[cfg(feature = "reach-setup")]
#[test]
fn a_paired_device_keeps_yolo_only_while_it_stays() {
    let requests = Requests::new(0, true);
    let version = || requests.yolo().version;
    let lease = requests.set_paired_yolo(None, true, version()).unwrap();
    let lease = lease.unwrap();
    assert!(requests.yolo().enabled);
    assert!(requests.paired_yolo(Some(&lease)).1);
    // Another device sees that it is on, and can't take it over.
    let (state, own) = requests.paired_yolo(None);
    assert!(state.enabled && !own);
    assert!(requests.set_paired_yolo(None, false, version()).is_err());
    lease.age(Duration::from_secs(4));
    lease.sustain(true);
    lease.age(Duration::from_secs(4));
    assert!(requests.yolo().enabled);
    lease.age(Duration::from_secs(2));
    assert!(!requests.yolo().enabled);
    lease.sustain(true);
    assert!(!requests.yolo().enabled);
    // A person at this computer can end it, and has the last word.
    let lease = requests.set_paired_yolo(None, true, version()).unwrap();
    requests.set_yolo(false, version()).unwrap();
    assert!(!requests.paired_yolo(lease.as_ref()).1 && !requests.yolo().enabled);
}
