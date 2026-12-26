//! The same shells as in `ports`, beside an agent of a paired computer. Its
//! host reads them, and the draft for the agent waits here.
use super::super::{Page, computers::Place};
use super::{
    Tour,
    ports::{self, COMMAND, OUTPUT, Second},
    sample::{Work, reply},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The agent on the paired computer.
const AGENT: &str = "42";
/// The terminals as this window knows them.
const MASTER: u64 = 5;
const FIRST: u64 = 6;
const SECOND: u64 = 7;
/// Tickets for the screens begin here, and those for the questions.
const SCREENS: u64 = 700;
const ANSWERS: u64 = 800;
/// The ticket for a message on its way to the agent.
const MESSAGE: u64 = 790;
/// The one for a decision about what it asks.
const DECISION: u64 = 791;

const NO_ACCESS: &str = "Terminal access ended on the paired computer.";

#[derive(Default)]
pub struct State {
    ports: ports::State,
    /// The computer took the right to its terminals away.
    ended: bool,
    /// The same, but it happens with the next question about an output.
    ends: bool,
    /// The change of the second screen that the window has.
    told: u64,
    answers: BTreeMap<u64, Value>,
    draft: String,
    version: u64,
    pending: Value,
    /// The messages that the agent got.
    got: Vec<String>,
    /// What the agent waits for.
    asks: Vec<Value>,
}

fn pane(handle: u64) -> String {
    let letter = if handle == FIRST { "a" } else { "b" };
    letter.repeat(22)
}

impl State {
    fn view(&self, handle: u64, opens: bool) -> Value {
        let rows = match handle {
            MASTER => vec!["Release checks".into(), String::new(), "> ".into()],
            _ => self.ports.lines(handle == SECOND),
        };
        let mut view = json!({
            "handle": handle, "panes": null, "live": true, "shell_help": handle != MASTER,
            "screen": {
                "cols": 72, "rows": 20, "history": 0, "scrolled": 0, "kept": 0,
                "ansi": rows.join("\r\n"),
            },
        });
        if handle == MASTER && opens {
            view["panes"] = json!([
                {"id": pane(FIRST), "label": "Project shell"},
                {"id": pane(SECOND), "label": "Project shell"},
            ]);
            view["pane_token"] = json!("current");
        }
        view
    }

    fn copy(&self) -> Value {
        json!({
            "scope": "work", "runner": "codex", "conversation": "c".repeat(64),
            "version": self.version, "text": self.draft, "pending": self.pending,
        })
    }

    fn edit(&mut self, request: &Value) -> Option<Value> {
        if request["version"] != self.version {
            return reply("error", json!("This draft changed."));
        }
        self.version += 1;
        if request["edit"]["kind"] == "save" {
            self.draft = request["edit"]["text"].as_str()?.to_owned();
            return reply("paired_chat_draft", self.copy());
        }
        let text = std::mem::take(&mut self.draft);
        self.pending = json!({"id": "m1", "text": text});
        self.got.push(text);
        let sent = json!({"draft": self.copy(), "ticket": MESSAGE, "notice": null});
        reply("paired_chat_draft_ticket", sent)
    }

    fn chat(&self) -> Value {
        let mut messages = vec![json!({"user": true, "text": "Run the checks.", "cursor": "1"})];
        let mut receipts = Vec::new();
        for text in &self.got {
            messages.push(json!({"user": true, "text": text, "cursor": "sent"}));
            receipts.push(json!({"id": "m1", "state": "delivered", "cursor": "sent"}));
        }
        let state = if self.asks.is_empty() {
            "idle"
        } else {
            "waiting"
        };
        json!({
            "messages": messages, "can_send": true, "pending": self.asks, "receipts": receipts,
            "terminal": true, "state": state, "draft": self.copy(),
        })
    }

    fn asks(&mut self, handle: u64, ask: &Value) -> Option<Value> {
        let name = match ask.as_str() {
            Some("output") => "shell_output",
            Some("port") => "port_conflict",
            _ => "type_free_port",
        };
        self.ended |= self.ends && ask == "output";
        let said = match self.ended {
            true => reply("error", json!(NO_ACCESS)),
            false => self.ports.help(handle == SECOND, name),
        };
        let ticket = ANSWERS + self.answers.len() as u64;
        self.answers.insert(ticket, said?);
        reply("device_read_ticket", json!(ticket))
    }
}

pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    let state = &mut work.far_shells;
    if !state.ports.shells {
        return None;
    }
    let pending = || Some(json!({"result": "device_read_pending"}));
    let ticket = action["ticket"].as_u64().unwrap_or_default();
    match name {
        "start_device_read" if action["task"] == AGENT => reply("device_read_ticket", json!(2)),
        "device_read" if ticket == 2 => reply("paired_chat", state.chat()),
        "device_read" if ticket == MESSAGE => {
            state.pending = Value::Null;
            Some(json!({"result": "ok"}))
        }
        "device_read" if (SCREENS..MESSAGE).contains(&ticket) => {
            reply("paired_terminal", state.view(ticket - SCREENS, true))
        }
        "device_read" if ticket >= ANSWERS => state.answers.get(&ticket).cloned(),
        "device_read" if ticket == DECISION => Some(json!({"result": "ok"})),
        "start_device_chat_action" => {
            let asked = &action["request"]["request"];
            state.asks.retain(|one| one["id"] != *asked);
            let sent = json!({"ticket": DECISION, "message_id": null});
            reply("device_chat_ticket", sent)
        }
        "edit_paired_chat_draft" => state.edit(action),
        "open_paired_terminal" if state.ended => reply("error", json!(NO_ACCESS)),
        "open_paired_terminal" => {
            let handle = match action["pane"].as_str() {
                None => MASTER,
                Some(id) if id == pane(FIRST) => FIRST,
                Some(_) => SECOND,
            };
            if handle == SECOND {
                state.told = state.ports.revision;
            }
            reply("device_read_ticket", json!(SCREENS + handle))
        }
        "paired_terminal" => {
            let handle = action["handle"].as_u64()?;
            let request = &action["request"];
            match request["kind"].as_str()? {
                "shell" => state.asks(handle, &request["ask"]),
                "follow" if state.ended => reply("error", json!(NO_ACCESS)),
                "follow" if handle == SECOND && state.told != state.ports.revision => {
                    state.told = state.ports.revision;
                    reply("paired_terminal", state.view(handle, false))
                }
                "follow" => pending(),
                _ => Some(json!({"result": "ok"})),
            }
        }
        _ => None,
    }
}

impl Tour {
    fn with_far_shells(holder: Value) -> Option<Self> {
        let mut tour = Self::begin()?;
        tour.far_shells(|state| {
            state.ports.shells = true;
            state.ports.holder = holder;
        });
        tour.rest(1.);
        tour.open(Page::Agents);
        let place = Place::Paired {
            device: "vega".into(),
            key: AGENT.into(),
        };
        tour.window.enter_place(&tour.ctx.clone(), place);
        tour.see("Ask Codex");
        Some(tour)
    }

    fn far_shells<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        change(&mut self.host.work.lock().unwrap().far_shells)
    }

    /// What this window asked about the shells, with their terminals.
    fn far_questions(&self) -> Vec<(u64, Value)> {
        let asked = self.host.asked("paired_terminal").into_iter();
        let asked = asked.map(|one| serde_json::from_str::<Value>(&one).unwrap());
        asked
            .filter(|one| one["request"]["kind"] == "shell")
            .map(|one| {
                let handle = one["handle"].as_u64().unwrap();
                (handle, one["request"]["ask"].clone())
            })
            .collect()
    }

    fn far_drafts(&self, kind: &str) -> Vec<Value> {
        let asked = self.host.asked("edit_paired_chat_draft").into_iter();
        let asked = asked.map(|one| serde_json::from_str::<Value>(&one).unwrap());
        asked
            .filter(|request| request["edit"]["kind"] == kind)
            .collect()
    }
}

/// The person reads the output of a shell on another computer, keeps it as a
/// draft and sends it later. Only the agent beside that shell gets it.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_hands_the_output_of_a_paired_shell_to_the_agent_beside_it() {
    let Some(mut tour) = Tour::with_far_shells(Value::Null) else {
        return;
    };
    tour.press("Ask Codex");
    tour.see("Ask Codex about this output");
    OUTPUT.lines().for_each(|line| tour.see(line));
    tour.see("passwords or keys");
    tour.picture("far-shell-output");
    tour.press("Cancel");
    tour.leaves("about this output");
    assert!(tour.host.asked("edit_paired_chat_draft").is_empty());

    tour.press("Ask Codex");
    tour.see("about this output");
    tour.press("Keep as draft");
    tour.see("Back to terminal");
    tour.see("Local:  http://localhost:3000/");
    tour.picture("far-shell-output-kept");
    tour.until("the draft is saved", |tour| {
        !tour.far_drafts("save").is_empty()
    });
    let saved = tour.far_drafts("save");
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert_eq!(saved[0]["edit"]["text"], OUTPUT);
    assert!(tour.far_drafts("send").is_empty());

    tour.press("Back to terminal");
    tour.press("Ask Codex");
    tour.see("about this output");
    tour.press("Send to Codex");
    tour.see("Sent to Codex.");
    tour.picture("far-shell-output-sent");
    let sent = tour.far_drafts("send");
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(
        (&sent[0]["device"], &sent[0]["task"]),
        (&json!("vega"), &json!(AGENT))
    );
    let got = tour.far_shells(|state| state.got.clone());
    assert!(got.len() == 1 && got[0].starts_with(OUTPUT), "{got:?}");
    // Nothing of this computer was read or written for it.
    for request in ["shell_output", "codex_draft", "codex_send"] {
        assert!(tour.host.asked(request).is_empty(), "{request}");
    }
    let outputs = tour.far_questions().into_iter();
    let outputs: Vec<_> = outputs.filter(|(_, ask)| ask == "output").collect();
    assert!(
        outputs.len() == 3 && outputs.iter().all(|(handle, _)| *handle == FIRST),
        "{outputs:?}"
    );
}

/// The computer of the shell finds who holds the port and which one is free.
/// The person starts the command with Enter.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_offers_a_free_port_on_a_paired_computer() {
    let Some(mut tour) = Tour::with_far_shells(json!({"pane": pane(FIRST)})) else {
        return;
    };
    tour.see("Port 3000 is already in use on VEGA.");
    tour.see("Terminal 2 uses it.");
    tour.see(COMMAND);
    tour.picture("far-port-taken");
    tour.far_shells(|state| state.ports.typed = true);
    tour.press("Use port 3001");
    tour.see("You have typed at this prompt.");
    tour.picture("far-port-refused");
    tour.far_shells(|state| state.ports.typed = false);
    tour.press("Use port 3001");
    tour.see("Press Enter to start it.");
    tour.picture("far-port-typed");
    let free = json!({"free": {"number": 4, "port": 3001}});
    let typed = tour.far_questions().into_iter();
    let typed: Vec<_> = typed.filter(|(_, ask)| *ask == free).collect();
    assert_eq!(typed, [(SECOND, free.clone()), (SECOND, free)]);
    // Togle typed no key itself, and Enter is up to the person.
    let keys = tour.host.asked("paired_terminal").into_iter();
    let keys: Vec<_> = keys.filter(|one| one.contains("\"input\"")).collect();
    assert!(keys.is_empty(), "{keys:?}");
    for request in ["port_conflict", "type_free_port"] {
        assert!(tour.host.asked(request).is_empty(), "{request}");
    }

    tour.far_shells(|state| state.ports.change(Second::Runs));
    tour.leaves("Press Enter to start it.");
    // Another session holds it, and this window doesn't know which.
    tour.far_shells(|state| {
        state.ports.holder = json!("elsewhere");
        state.ports.change(Second::Failed);
    });
    tour.see("Another terminal of Togle uses it.");
    assert!(!tour.texts().iter().any(|text| text.starts_with("Go to ")));
}

/// The agent on the paired computer waits with a command. The line above its
/// terminals leads to the review, and the decision goes to that computer.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_reviews_a_command_of_a_paired_agent() {
    let Some(mut tour) = Tour::with_far_shells(Value::Null) else {
        return;
    };
    let line = "The agent needs permission for one command.";
    assert!(!tour.mentions(line));
    let command = |id: &str| {
        json!({
            "id": id, "kind": "command", "command": "npm publish --tag next",
            "folder": "/home/alex/projects/api-server", "approval": "a".repeat(43),
        })
    };
    tour.far_shells(|state| state.asks = vec![command("6")]);
    tour.see(line);
    assert!(!tour.mentions("npm publish"), "{:#?}", tour.texts());
    tour.picture("far-command");
    tour.press("Review command");
    tour.see("npm publish --tag next");
    tour.see("on VEGA right away");
    tour.picture("far-command-review");
    tour.press("Approve once");
    tour.leaves(line);
    let decided = tour.host.asked("start_device_chat_action");
    assert_eq!(decided.len(), 1, "{decided:?}");
    let sent: Value = serde_json::from_str(&decided[0]).unwrap();
    assert_eq!(
        (&sent["device"], &sent["task"]),
        (&json!("vega"), &json!(AGENT))
    );
    assert_eq!(sent["request"]["request"], "6");
    assert_eq!(sent["request"]["allow"], true);

    // Someone else decides while the review is open.
    tour.far_shells(|state| state.asks = vec![command("7")]);
    tour.press("Review command");
    tour.see("npm publish --tag next");
    tour.far_shells(|state| state.asks.clear());
    tour.see("The agent no longer asks this.");
    tour.leaves("npm publish --tag next");
    assert_eq!(tour.host.asked("start_device_chat_action").len(), 1);

    // A question has its answers in the conversation.
    tour.far_shells(|state| {
        state.asks = vec![json!({
            "id": "8", "kind": "question", "question": "Which tag should I use?",
            "choices": ["next", "latest"],
        })];
    });
    tour.see("The agent needs an answer before it can continue.");
    assert!(!tour.mentions("Which tag should I use?"));
    tour.picture("far-question");
    tour.press("Open question");
    tour.see("Which tag should I use?");
    tour.press("Back to terminal");
    tour.see("The agent needs an answer before it can continue.");
}

/// The right to the terminals ends before the question arrives. Nothing gets
/// into the draft, and the buttons go with the terminals.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_reads_no_paired_shell_after_the_right_ended() {
    let Some(mut tour) = Tour::with_far_shells(Value::Null) else {
        return;
    };
    tour.far_shells(|state| state.ends = true);
    tour.press("Ask Codex");
    tour.see(NO_ACCESS);
    tour.leaves("Ask Codex");
    tour.rest(1.);
    tour.picture("far-shell-ended");
    assert!(
        !tour
            .texts()
            .iter()
            .any(|text| text.contains("about this output"))
    );
    assert!(tour.host.asked("edit_paired_chat_draft").is_empty());
}
