//! An agent with two project shells: the output of one goes to the agent as a
//! draft, and the server of the other finds its port taken.
use super::super::{Page, computers::Place};
use super::{
    Tour,
    sample::{Work, drawn, reply},
};
use crate::PaneId;
use eframe::egui::Event;
use serde_json::{Value, json};
use togle_native_terminal::pages::shell as page;

const FIRST: u64 = 21;
const SECOND: u64 = 22;
pub(super) const COMMAND: &str = "npm.cmd run dev -- --port 3001";

/// The draft for the output that this host reports.
pub(super) const OUTPUT: &str = "Help me understand this output.\n\nTerminal 2 > npm run dev\n> storefront@1.0.0 dev\n> vite\n\nLocal:  http://localhost:3000/";

/// What the shells and the draft of the agent say.
#[derive(Default)]
pub struct State {
    pub(super) shells: bool,
    /// The last command of the second shell in its terminal.
    second: Second,
    /// Another one for each change of its screen.
    pub(super) revision: u64,
    /// Who listens on port 3000, as the host reports it.
    pub(super) holder: Value,
    /// The command has a script that Togle doesn't know.
    unknown: bool,
    /// Someone has typed at the prompt.
    pub(super) typed: bool,
    draft: String,
    version: u64,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Second {
    #[default]
    Failed,
    Typed,
    Runs,
}

impl State {
    pub(super) fn change(&mut self, second: Second) {
        self.second = second;
        self.revision += 1;
    }

    /// What the first or the second shell shows.
    pub(super) fn lines(&self, second: bool) -> Vec<String> {
        let prompt = "PS D:\\storefront> ";
        let typed = format!("{prompt}{COMMAND}");
        let first = [
            "PS D:\\storefront> npm run dev",
            "",
            "  Local:  http://localhost:3000/",
            "",
        ];
        if !second {
            return first.map(str::to_owned).into();
        }
        let mut second = vec![
            "PS D:\\storefront> npm run dev",
            "",
            "> storefront@1.0.0 dev",
            "> vite --strictPort",
            "",
            "Error: Port 3000 is already in use",
        ];
        match self.second {
            Second::Failed => second.push(prompt),
            Second::Typed => second.push(&typed),
            Second::Runs => second.extend([&typed, "", "  Local:  http://localhost:3001/", ""]),
        }
        second.into_iter().map(str::to_owned).collect()
    }

    fn screen(&self, session: u64, seen: Option<u64>) -> Value {
        let second = session == SECOND;
        let rows = self.lines(second);
        let rows: Vec<_> = rows.iter().map(String::as_str).collect();
        let revision = if second { self.revision + 1 } else { 1 };
        let frame = (seen != Some(revision)).then(|| drawn(&rows, 72, &[0, 6]));
        json!({"revision": revision, "frame": frame, "exit_code": null, "history_rows": 0})
    }

    /// What the host says about the first or the second shell.
    pub(super) fn help(&mut self, second: bool, name: &str) -> Option<Value> {
        match name {
            "shell_output" => reply(
                "shell_output",
                json!({
                    "command": "npm run dev",
                    "lines": ["> storefront@1.0.0 dev", "> vite", "", "Local:  http://localhost:3000/"],
                    "cut": false,
                }),
            ),
            "port_conflict" => {
                let stands = second && self.second != Second::Runs && !self.holder.is_null();
                let offer = match self.unknown {
                    true => json!({"unknown": {"port": 3001}}),
                    false => json!({"command": {"port": 3001, "command": COMMAND}}),
                };
                let conflict =
                    json!({"number": 4, "port": 3000, "holder": self.holder, "offer": offer});
                reply("port_conflict", if stands { conflict } else { Value::Null })
            }
            "type_free_port" if self.typed => reply(
                "error",
                json!(
                    "You have typed at this prompt. Press Ctrl+C there, then choose the port again."
                ),
            ),
            "type_free_port" => {
                self.change(Second::Typed);
                Some(json!({"result": "ok"}))
            }
            _ => None,
        }
    }
}

pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    if !work.ports.shells {
        return None;
    }
    let session = action["session"].as_u64().unwrap_or_default();
    let ports = &mut work.ports;
    match name {
        "list" => {
            let mut sessions = work.sessions();
            for id in [FIRST, SECOND] {
                sessions.as_array_mut()?.push(json!({
                    "id": id, "pid": id + 1000, "parent": 11, "folder": "/fixture/storefront",
                    "updated_at": work.now * 1000,
                }));
            }
            reply("sessions", sessions)
        }
        "screen" if session == FIRST || session == SECOND => {
            reply("screen", ports.screen(session, action["revision"].as_u64()))
        }
        "shell_output" | "port_conflict" | "type_free_port" => ports.help(session == SECOND, name),
        "codex_chat" if session == 11 => {
            let mut chat = work.chat(session);
            chat["draft"] = json!({"text": work.ports.draft, "version": work.ports.version});
            chat["queue"]["accepts"] = json!(true);
            reply("chat", chat)
        }
        "codex_draft" => {
            ports.draft = action["text"].as_str()?.to_owned();
            ports.version += 1;
            reply(
                "draft",
                json!({"text": ports.draft, "version": ports.version}),
            )
        }
        "codex_send" => {
            if action["text"] != ports.draft || action["draft_version"] != ports.version {
                return reply("error", json!("The draft changed in another window"));
            }
            ports.draft.clear();
            ports.version += 1;
            Some(json!({"result": "queued"}))
        }
        _ => None,
    }
}

impl Tour {
    fn with_shells(holder: Value) -> Option<Self> {
        let mut tour = Self::begin()?;
        {
            let ports = &mut tour.host.work.lock().unwrap().ports;
            ports.shells = true;
            ports.holder = holder;
        }
        tour.rest(1.);
        tour.open(Page::Agents);
        tour.window.enter_place(&tour.ctx.clone(), Place::Local(11));
        tour.see("Ask Codex");
        Some(tour)
    }

    fn ports(&mut self, change: impl FnOnce(&mut State)) {
        change(&mut self.host.work.lock().unwrap().ports);
    }

    /// Waits until these words are gone.
    #[track_caller]
    pub(super) fn leaves(&mut self, words: &str) {
        for _ in 0..80 {
            if !self.texts().iter().any(|text| text.contains(words)) {
                return;
            }
            self.rest(0.1);
        }
        panic!("“{words}” is still there: {:#?}", self.texts());
    }

    fn active(&mut self) -> PaneId {
        self.window.desk.window().unwrap().active_pane
    }

    /// The words in the dialog, after each of their lines is on the screen.
    fn words(&mut self) -> String {
        let window = self.window.desk.window().unwrap();
        let words = window.help.text().expect("the dialog").0.to_owned();
        words.lines().for_each(|line| self.see(line));
        words
    }
}

/// The person reads the output, drops it, keeps it as a draft with a word of
/// their own, and sends it.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_hands_the_output_of_a_shell_to_the_agent() {
    let Some(mut tour) = Tour::with_shells(Value::Null) else {
        return;
    };
    tour.press("Ask Codex");
    tour.see("Ask Codex about this output");
    let shown = tour.words();
    assert_eq!(shown, OUTPUT);
    tour.see("passwords or keys");
    tour.picture("shell-output");
    tour.press("Cancel");
    tour.leaves("about this output");
    tour.press("Ask Codex");
    tour.see("about this output");
    tour.press("Clear");
    let sends = |tour: &Tour| {
        let mut nodes = tour.nodes.iter();
        let send = nodes.find(|(_, node)| node.label() == Some("Send to Codex"));
        !send.unwrap().1.is_disabled()
    };
    assert!(!sends(&tour));
    tour.press("Cancel");
    for request in ["codex_draft", "codex_send"] {
        assert!(tour.host.asked(request).is_empty(), "{request}");
    }

    tour.press("Ask Codex");
    tour.see("about this output");
    let number = tour.window.desk.window().unwrap().help.text().unwrap().1;
    assert!(
        tour.ctx
            .memory(|memory| memory.has_focus(page::field(number)))
    );
    // Signs that nobody sees never get to the agent.
    tour.frame(vec![Event::Paste(" Why?\u{1b}[31m\u{200b}\u{202e}".into())]);
    tour.rest(0.2);
    let kept = tour.words();
    assert_eq!(kept, format!("{OUTPUT} Why?"));
    tour.press("Keep as draft");
    tour.see("Back to terminal");
    tour.see("Why?");
    tour.picture("shell-output-kept");
    // The window doesn't wait for the save.
    tour.until("the draft is saved", |tour| {
        !tour.host.asked("codex_draft").is_empty()
    });
    let saved = tour.host.asked("codex_draft");
    assert_eq!(saved.len(), 1, "{saved:?}");
    let saved: Value = serde_json::from_str(&saved[0]).unwrap();
    assert_eq!(saved["text"], kept.as_str());
    assert!(tour.host.asked("codex_send").is_empty());

    tour.press("Back to terminal");
    tour.press("Ask Codex");
    tour.see("about this output");
    let shown = tour.words();
    assert!(shown.starts_with(&kept), "{shown}");
    assert!(sends(&tour));
    tour.press("Send to Codex");
    tour.see("Sent to Codex.");
    let sent = tour.host.asked("codex_send");
    assert_eq!(sent.len(), 1, "{sent:?}");
    let sent: Value = serde_json::from_str(&sent[0]).unwrap();
    assert_eq!(
        (&sent["text"], &sent["session"]),
        (&json!(shown), &json!(11))
    );
    tour.picture("shell-output-sent");
}

/// Without an agent nobody can take the output, and the shell says so.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_says_that_a_group_of_shells_needs_an_agent() {
    let Some(mut tour) = Tour::with_shells(Value::Null) else {
        return;
    };
    tour.window.enter_place(&tour.ctx.clone(), Place::Local(13));
    tour.press("Ask agent");
    tour.see("This session has no agent.");
    tour.see("It needs an agent before it can receive output.");
    tour.picture("shell-without-agent");
    assert!(tour.host.asked("shell_output").is_empty());
}

/// The second server gets a free port. The first one goes on.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_offers_a_free_port_for_a_second_server() {
    let Some(mut tour) = Tour::with_shells(json!({"session": FIRST})) else {
        return;
    };
    tour.see("Port 3000 is already in use on");
    tour.see("Terminal 2 uses it.");
    tour.see(COMMAND);
    tour.picture("port-taken");
    tour.press("Go to Terminal 2");
    assert!(tour.active() == PaneId::Shell(FIRST));

    // Nothing gets into a prompt where someone has typed.
    tour.ports(|ports| ports.typed = true);
    tour.press("Use port 3001");
    tour.see("You have typed at this prompt.");
    tour.picture("port-refused");
    tour.ports(|ports| ports.typed = false);
    tour.press("Use port 3001");
    tour.see("Press Enter to start it.");
    assert!(tour.active() == PaneId::Shell(SECOND));
    tour.picture("port-typed");
    let asked = tour.host.asked("type_free_port");
    assert_eq!(asked.len(), 2, "{asked:?}");
    let asked: Value = serde_json::from_str(&asked[1]).unwrap();
    assert_eq!(
        (&asked["number"], &asked["port"]),
        (&json!(4), &json!(3001))
    );

    // The person starts it.
    tour.ports(|ports| ports.change(Second::Runs));
    tour.leaves("Press Enter to start it.");
    tour.rest(1.);
    assert!(
        !tour
            .texts()
            .iter()
            .any(|text| text.contains("Port 3000 is already in use on"))
    );
    for request in ["stop", "stop_process", "finish_agent"] {
        assert!(tour.host.asked(request).is_empty(), "{request}");
    }
}

/// The card goes when the port is free again, when someone closes it, and it
/// offers no command that Togle doesn't know.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_follows_a_taken_port() {
    let Some(mut tour) = Tour::with_shells(json!({"program": "node.exe"})) else {
        return;
    };
    tour.see("node.exe uses it, outside Togle.");
    tour.ports(|ports| ports.unknown = true);
    tour.see("Togle doesn’t know how to give this command another port. Port 3001 is free.");
    tour.leaves("Use port 3001");
    tour.picture("port-unknown");
    tour.ports(|ports| ports.holder = Value::Null);
    tour.leaves("Port 3000 is already in use on");

    // The words alone change nothing until the host finds the listener.
    tour.ports(|ports| {
        ports.holder = json!({"session": 13});
        ports.unknown = false;
        ports.change(Second::Failed);
    });
    tour.see("A terminal of “Local shell” uses it.");
    tour.press("Close this note");
    tour.leaves("Port 3000 is already in use on");
    tour.rest(4.);
    assert!(
        !tour
            .texts()
            .iter()
            .any(|text| text.contains("Port 3000 is already in use on"))
    );
}

/// The server can run in a session that isn't on the screen.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_goes_to_another_session_that_holds_a_port() {
    let Some(mut tour) = Tour::with_shells(json!({"session": 13})) else {
        return;
    };
    tour.press("Go to “Local shell”");
    tour.see("Ask agent");
    assert_eq!(tour.window.desk.shown(), Some(13));
    assert!(tour.host.asked("type_free_port").is_empty());
}
