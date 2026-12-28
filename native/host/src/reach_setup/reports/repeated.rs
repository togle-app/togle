//! A phone sends a message again when the answer to it got lost. The agent must
//! get it once, and the phone must hear what became of it.
use super::*;
use crate::{
    cli::scripted::{Cli, Mode, Program, Script},
    reach_setup::access::Permission,
};
use togle_native_reach::BookData;

const LOST: &str = "Delivery could not be confirmed. Check the conversation on your computer.";

/// A computer with one agent and a phone that may write to it.
pub(super) struct Computer {
    pub access: Access,
    control: Control,
    agents: BTreeMap<u64, cli::Journal>,
    program: Program,
    workspace: crate::workspace::Workspace,
    pub groups: togle_session::AgentGroups,
    pub book: Roster,
    pub now: u64,
    /// Whether the phone may use Terminal.
    pub terminal: bool,
}

impl Drop for Computer {
    fn drop(&mut self) {
        let vault = Vault::new(self.program.root.path());
        let _ = vault.and_then(|vault| vault.remove_test_key());
    }
}

impl Computer {
    pub fn new(mode: Mode) -> Self {
        let Cli {
            journal, program, ..
        } = Cli::new(mode);
        let root = program.root.path();
        let fixture = include_str!("../../../../reach/tests/legacy-phone-fixture.json");
        let fixture: Value = serde_json::from_str(fixture).unwrap();
        let now = fixture["now"].as_u64().unwrap();
        let book = fixture["membership"]["book"].clone();
        let book: BookData = serde_json::from_value(book).unwrap();
        let mut members = book.members.iter();
        let owner = members.find(|pass| Some(&pass.keys.device) == book.owner.as_ref());
        let keys = owner.unwrap().keys.clone();
        let mut computer = Self {
            access: Access::new(root),
            control: Control::default(),
            workspace: crate::workspace::Workspace::load(root).unwrap(),
            groups: Default::default(),
            agents: BTreeMap::from([(7, journal)]),
            program,
            book: Roster::open(keys, book, now).unwrap(),
            now,
            terminal: true,
        };
        let phone = computer.phone().keys.device.clone();
        let Self { access, book, .. } = &mut computer;
        access
            .set(book, &phone, true, Permission::Chat, now)
            .unwrap();
        computer
    }

    pub fn phone(&self) -> &Pass {
        let mut devices = self.book.devices(self.now);
        devices.find(|pass| pass.role == DeviceKind::Phone).unwrap()
    }

    pub fn agent(&self) -> &cli::Journal {
        &self.agents[&7]
    }

    pub fn act(&self, change: impl FnOnce(&mut Script)) {
        self.program.act(change);
        self.agent().stays();
    }

    pub fn until(&self, done: impl Fn(&Script) -> bool) {
        self.program.until(done);
        self.agent().stays();
    }

    /// The phone sends a message, or the same one again. Returns what it
    /// shows: how the message was delivered, or why it was not.
    fn say(&mut self, id: &str, text: &str) -> Result<String, String> {
        self.say_at(self.now, id, text)
    }

    fn say_at(&mut self, created: u64, id: &str, text: &str) -> Result<String, String> {
        self.does(
            json!({"what": "send-message", "task": "7", "id": format!("{id:0>24}"),
            "createdAt": created, "text": text}),
        )
    }

    /// The phone does something. Returns what it shows.
    pub fn does(&mut self, act: Value) -> Result<String, String> {
        let answer =
            self.asks(json!({"kind": "act", "n": "request-1", "at": self.now, "act": act}));
        assert_eq!(
            (&answer["kind"], &answer["n"]),
            (&json!("acted"), &json!("request-1"))
        );
        if answer["ok"] == true {
            Ok(answer["delivery"].as_str().unwrap_or_default().to_owned())
        } else {
            Err(answer["message"].as_str().unwrap().to_owned())
        }
    }

    /// One request of the phone, with its answer.
    pub fn asks(&mut self, request: Value) -> Value {
        let folder = self.program.root.path().canonicalize().unwrap();
        let mut devices = self.book.devices(self.now);
        let phone = devices.find(|pass| pass.role == DeviceKind::Phone);
        let terminals = BTreeMap::new();
        let shared = Shared {
            folder: &crate::reach_setup::SharedFolder::test(&folder),
            workspace: &self.workspace,
            meter: &mut Default::default(),
            sessions: vec![self.agents[&7].session.clone()],
            groups: Some(&self.groups),
            cli: &self.agents,
            notices: BTreeMap::new(),
            terminals: self.terminal.then_some(&terminals),
        };
        let peer = Peer {
            book: &self.book,
            pass: phone.unwrap(),
            now: self.now,
            connection: "test",
        };
        let (access, control) = (&mut self.access, &mut self.control);
        response(access, control, shared, peer, request)
            .unwrap()
            .unwrap()
    }

    fn sent(&self) -> Vec<String> {
        self.program.sent()
    }

    fn queued(&self) -> Vec<String> {
        let rows = self.agent().chat().queued;
        rows.into_iter().map(|row| row.text).collect()
    }
}

fn sent() -> Result<String, String> {
    Ok("sent".into())
}

fn queued() -> Result<String, String> {
    Ok("queued".into())
}

#[test]
fn a_repeated_message_gets_its_first_answer_and_goes_in_once() {
    let mut computer = Computer::new(Mode::Idle);
    assert_eq!(computer.say("a", "Fix the export"), sent());
    computer.until(|script| script.sent.len() == 1);
    assert_eq!(computer.say("a", "Fix the export"), sent());
    // While the agent asks something, the next one waits.
    computer.act(|script| script.mode = Mode::Asking);
    assert_eq!(computer.say("b", "And the docs"), queued());
    assert_eq!(computer.say("b", "And the docs"), queued());
    assert_eq!(computer.queued(), ["And the docs"]);
    computer.act(|script| script.mode = Mode::Idle);
    computer.agent().later(2);
    computer.until(|script| script.sent.len() == 2);
    assert_eq!(computer.say("b", "And the docs"), sent());
    assert_eq!(computer.sent(), ["Fix the export", "And the docs"]);
    // The same words in a new message are a new message.
    computer.act(|script| script.mode = Mode::Idle);
    assert_eq!(computer.say("c", "Fix the export"), sent());
    computer.until(|script| script.sent.len() == 3);
}

#[test]
fn a_message_that_was_refused_before_anything_was_typed_can_come_again() {
    let mut computer = Computer::new(Mode::Idle);
    let refused = computer.say("a", "/clear").unwrap_err();
    assert_eq!(refused, "Use Terminal for commands and control keys");
    assert_eq!(computer.say("a", "Clear the list"), sent());
    computer.until(|script| script.sent == ["Clear the list"]);

    computer.act(|script| script.mode = Mode::Asking);
    for index in 0..PairedQueue::MOST {
        assert_eq!(computer.say(&format!("b{index:02}"), "Wait"), queued());
    }
    let full = computer.say("c", "One more").unwrap_err();
    assert_eq!(full, PairedQueue::FULL);
    let first = computer.agent().chat().queued[0].id;
    computer.agent().remove(first).unwrap();
    assert_eq!(computer.say("c", "One more"), queued());
}

#[test]
fn a_message_that_may_have_arrived_is_never_typed_again() {
    let mut computer = Computer::new(Mode::Working);
    // A question comes up while the words go in.
    computer.act(|script| script.asks_next = true);
    let first = computer.say("a", "Delete the old folder").unwrap_err();
    assert!(first.contains("did not take the message"), "{first}");
    computer.act(|script| {
        script.mode = Mode::Idle;
        script.typed.clear();
    });
    assert_eq!(
        computer.say("a", "Delete the old folder").unwrap_err(),
        LOST
    );
    assert!(computer.sent().is_empty() && computer.queued().is_empty());

    // Someone took it out of the queue on the computer.
    computer.act(|script| script.mode = Mode::Asking);
    assert_eq!(computer.say("b", "Rename it"), queued());
    let waiting = computer.agent().chat().queued[0].id;
    computer.agent().remove(waiting).unwrap();
    assert_eq!(computer.say("b", "Rename it").unwrap_err(), LOST);
    assert!(computer.queued().is_empty());
}

#[test]
fn old_messages_and_a_phone_without_the_right_type_nothing() {
    let mut computer = Computer::new(Mode::Idle);
    let day = 24 * 60 * 60 * 1000;
    let old = computer.say_at(computer.now - day - 1, "a", "Too late");
    assert_eq!(old.unwrap_err(), "This message expired");
    computer.terminal = false;
    let refused = computer.say("b", "Hello").unwrap_err();
    assert_eq!(refused, "Terminal input access is required");
    computer.terminal = true;
    let phone = computer.phone().keys.device.clone();
    let Computer {
        access, book, now, ..
    } = &mut computer;
    access
        .set(book, &phone, false, Permission::Chat, *now)
        .unwrap();
    let refused = computer.say("b", "Hello").unwrap_err();
    assert_eq!(refused, "This phone can only view shared sessions");
    assert!(computer.sent().is_empty() && computer.queued().is_empty());
}
