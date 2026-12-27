//! A phone reviews a command that an agent wants to run. Who may decide is
//! read again with the decision.
use super::{repeated::Computer, *};
use crate::{cli::scripted::Mode, reach_setup::access::Permission};

const COMMAND: &str = "npm run release";

impl Computer {
    /// What the phone reads about the agent, in its list and in the chat.
    fn shown(&mut self) -> [Value; 2] {
        let list = self.asks(json!({"kind": "want", "at": self.now}));
        let query = json!({"kind": "session", "task": "7"});
        let chat = json!({"kind": "phone-read", "n": "read-1", "at": self.now, "query": query});
        let chat = self.asks(chat);
        [list["tasks"][0].clone(), chat["report"].clone()]
    }

    /// The commands that the phone may decide, each with its token.
    fn offered(&mut self) -> Vec<(String, String)> {
        let [row, chat] = self.shown();
        let read = |place: &Value| -> Vec<(String, String)> {
            let rows = place["pending"].as_array().into_iter().flatten();
            rows.map(|request| {
                assert_eq!(request["command"], COMMAND);
                let words = |key: &str| request[key].as_str().unwrap().to_owned();
                (words("id"), words("approval"))
            })
            .collect()
        };
        assert_eq!(read(&row), read(&chat));
        read(&chat)
    }

    fn decides(&mut self, what: &str, (id, token): &(String, String)) -> Result<String, String> {
        self.does(json!({"what": what, "task": "7", "request": id, "token": token}))
    }

    fn may_chat(&mut self, allowed: bool) {
        let phone = self.phone().keys.device.clone();
        let Self {
            access, book, now, ..
        } = self;
        access
            .set(book, &phone, allowed, Permission::Chat, *now)
            .unwrap();
    }
}

/// A phone leaves an archived session out of what needs its person.
#[test]
fn a_phone_learns_that_a_session_is_archived() {
    let mut computer = Computer::new(Mode::Idle);
    assert!(computer.shown()[0]["nativeArchived"].is_null());
    computer.groups.archived.insert(7);
    assert_eq!(computer.shown()[0]["nativeArchived"], true);
}

/// CMD-02, CMD-03: one decision counts, and history can't open it again.
#[test]
fn a_command_is_decided_once() {
    let mut computer = Computer::new(Mode::Working);
    computer.agent().asks_to_run(COMMAND);
    let [offer] = computer.offered().try_into().unwrap();
    let other = (offer.0.clone(), "another-token".into());
    assert!(computer.decides("allow-once", &other).is_err());
    assert_eq!(
        computer.offered(),
        std::slice::from_ref(&offer),
        "It still waits."
    );
    computer.decides("refuse-approval", &offer).unwrap();
    assert!(computer.offered().is_empty());
    for what in ["allow-once", "refuse-approval"] {
        assert!(computer.decides(what, &offer).is_err());
    }
    // The same command asks again and needs a new review.
    computer.agent().asks_to_run(COMMAND);
    let [again] = computer.offered().try_into().unwrap();
    assert_ne!(again, offer);
    assert!(computer.decides("allow-once", &offer).is_err());
    computer.decides("allow-once", &again).unwrap();
    // The host learns what became of each, once.
    assert_eq!(computer.agent().take_decisions(), [false, true]);
    assert!(computer.agent().take_decisions().is_empty());
}

/// A phone never gets a command with a sign that nobody sees. It learns why,
/// and it can say no.
#[test]
fn a_command_that_a_phone_cannot_show_takes_only_a_no() {
    let mut computer = Computer::new(Mode::Working);
    computer.agent().asks_to_run(&format!("{COMMAND}\u{200b}"));
    assert!(computer.offered().is_empty());
    let [row, chat] = computer.shown();
    let refusal = &chat["native_refusal"];
    assert_eq!(&row["nativeRefusal"], refusal);
    assert_eq!(refusal["why"], "hidden");
    assert_eq!(refusal.as_object().unwrap().len(), 3, "{refusal}");
    let words = |key: &str| refusal[key].as_str().unwrap().to_owned();
    let offer = (words("request"), words("token"));
    assert!(computer.decides("allow-once", &offer).is_err());
    assert_eq!(computer.agent().pending().len(), 1, "It still waits.");
    computer.decides("refuse-approval", &offer).unwrap();
    assert!(computer.agent().pending().is_empty());
    assert_eq!(computer.agent().take_decisions(), [false]);
    for place in computer.shown() {
        assert!(!place.to_string().contains("efusal"), "{place}");
    }
}

/// A relay can hold a request back. The turn that it was meant for may be over
/// when it arrives.
#[test]
fn a_stop_names_the_turn_that_the_phone_saw() {
    let mut computer = Computer::new(Mode::Working);
    let turn = |computer: &mut Computer| {
        let [row, chat] = computer.shown();
        assert!(chat["canStop"] == true && row["turn"] == chat["turn"]);
        chat["turn"].as_str().unwrap().to_owned()
    };
    let first = turn(&mut computer);
    computer.act(|script| script.mode = Mode::Idle);
    computer.act(|script| script.mode = Mode::Working);
    let second = turn(&mut computer);
    for what in ["stop", "end-commands"] {
        let act = json!({"what": what, "task": "7", "turn": first});
        assert_eq!(
            computer.does(act).unwrap_err(),
            "That turn is over. Check the conversation and try again."
        );
    }
    computer
        .does(json!({"what": "stop", "task": "7", "turn": second}))
        .unwrap();
    // Only the second one pressed the key.
    computer.until(|script| script.stops == 1 && script.mode == Mode::Idle);
}

/// CMD-04: the review ends with the access it was made with.
#[test]
fn withdrawn_input_ends_a_review() {
    let mut computer = Computer::new(Mode::Working);
    computer.agent().asks_to_run(COMMAND);
    let [offer] = computer.offered().try_into().unwrap();
    computer.terminal = false;
    assert!(computer.offered().is_empty());
    assert!(computer.decides("allow-once", &offer).is_err());
    computer.terminal = true;
    computer.may_chat(false);
    assert!(computer.offered().is_empty());
    assert!(computer.decides("allow-once", &offer).is_err());
    assert_eq!(computer.agent().pending().len(), 1, "Nobody decided it.");
    // With the access back, the phone reads the request again.
    computer.may_chat(true);
    let [fresh] = computer.offered().try_into().unwrap();
    computer.decides("refuse-approval", &fresh).unwrap();
    assert!(computer.agent().pending().is_empty());
}

/// CMD-06: a phone that may only look learns that something waits, and nothing
/// about the command.
#[test]
fn a_view_only_phone_gets_no_command() {
    let mut computer = Computer::new(Mode::Working);
    let id = computer.agent().asks_to_run(COMMAND);
    computer.terminal = false;
    for place in computer.shown() {
        assert!(!place.to_string().contains(COMMAND), "{place}");
        assert!(!place.to_string().contains("approval\""), "{place}");
    }
    let guess = (id.to_string(), String::new());
    assert!(computer.decides("allow-once", &guess).is_err());
    assert_eq!(computer.agent().pending().len(), 1);
}
