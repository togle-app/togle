//! What the made-up computers say about the sessions and new work, and steps through it.
use super::sample::{HERE, SERVER, Work, read};
use crate::phone::{Operation, Update};
use anyhow::{Result, anyhow};
use eframe::egui::{
    Event, Key, Modifiers,
    accesskit::{Action, Node},
};
use serde_json::{Value, json};
use std::time::Duration;
use togle_session::{AgentStatus, DeviceAgentRequest as Ask, Provider};

/// The agents and folders of both computers.
#[derive(Default)]
pub struct Starts {
    /// The computer turns every start down with these words.
    refuses: Option<&'static str>,
    /// The connection breaks before the answer to a start.
    breaks: bool,
    /// The second computer lets this phone start agents, but not use terminals.
    locked: bool,
    /// The second computer runs a version without titles and plain terminals.
    earlier: bool,
    running: Vec<Running>,
    /// Claude Code came to the second computer.
    installed: bool,
    /// Someone entered the code of a sign-in.
    entered: bool,
    /// The names of new Codex profiles there.
    added: Vec<String>,
    /// The first computer has a session of each kind too.
    kinds: bool,
}

/// A session that started.
struct Running {
    host: String,
    /// None is a plain terminal.
    agent: Option<Provider>,
    folder: String,
    title: String,
}

const STARTED: usize = 31;

/// One session of each kind, and each state once.
fn kinds(now: i64) -> Vec<Value> {
    let kinds = [
        ("Date export", "codex", "working"),
        ("Checkout review", "claude", "ready"),
        ("Night build", "hermes", "watching"),
        ("Map view", "Antigravity CLI", "new"),
        ("Price list", "Grok", "failed"),
        ("Image search", "Gemini CLI", "idle"),
        ("House rules", "My helper", "idle"),
        ("Old notes", "archive", "idle"),
        ("Watch the build", "terminal", "idle"),
    ];
    let rows = (51..).zip(kinds).map(|(key, (title, agent, state))| {
        let mut row = json!({
            "key": key.to_string(), "agent": agent, "title": title,
            "folder": "D:/Projects/agents", "state": if state == "new" { "idle" } else { state },
            "updatedAt": now * 1000, "mine": agent != "terminal",
            "canRead": agent != "terminal", "canSend": true, "remoteTerminal": true,
            "nativePanes": [], "pending": [], "nativeLinkedTask": agent == "codex",
        });
        if state == "new" {
            let id = json!({"session": key, "request": 1});
            row["nativeNotice"] = json!({"id": id, "question": false, "unread": true});
        }
        row
    });
    rows.collect()
}

fn said(result: &str, data: Value) -> Value {
    json!({"result": result, "data": data})
}

impl Starts {
    pub fn rows(&self, host: &str, now: i64) -> Vec<Value> {
        if self.kinds && host == HERE {
            return kinds(now);
        }
        let own = self.running.iter().enumerate();
        let own = own.filter(|(_, one)| one.host == host);
        own.map(|(index, one)| {
            let folder = &one.folder;
            let agent = one.agent.map_or("terminal", Provider::key);
            let mut row = json!({
                "key": (STARTED + index).to_string(), "agent": agent, "title": one.title,
                "folder": format!("D:/Projects/{folder}"), "state": "idle",
                "updatedAt": now * 1000, "mine": one.agent.is_some(),
                "canRead": one.agent.is_some(), "canSend": one.agent.is_some(),
                "remoteTerminal": true, "nativePanes": [], "pending": [],
            });
            if one.agent.is_some() {
                row["nativeProfileLabel"] = json!("Work");
            }
            row
        })
        .collect()
    }

    fn start(
        &mut self,
        host: &str,
        agent: Option<Provider>,
        folder: String,
        title: String,
    ) -> Result<Value> {
        if self.breaks {
            return Err(anyhow!("The connection closed."));
        }
        if let Some(words) = self.refuses {
            return Ok(said("error", json!(words)));
        }
        self.running.push(Running {
            host: host.to_owned(),
            agent,
            folder,
            title,
        });
        let key = STARTED + self.running.len() - 1;
        Ok(said("started", json!(key.to_string())))
    }

    fn setup(&self, host: &str) -> Value {
        let claude = host == HERE || self.installed;
        let agent = |provider: &str, installed: bool| {
            json!({
                "provider": provider, "installed": installed, "can_install": !installed,
                "installing": false, "install_progress": null, "install_error": null,
            })
        };
        let profile = |provider: &str, name: &str| {
            let id = format!("{provider}-{}", name.to_lowercase());
            json!({"provider": provider, "id": id, "name": name})
        };
        let mut profiles = vec![
            profile("codex", "Work"),
            profile("codex", "Personal"),
            profile("claude", "Work"),
        ];
        profiles.extend(self.added.iter().map(|name| profile("codex", name)));
        let folder = if host == HERE { "Projects" } else { "projects" };
        let mut setup = json!({
            "browse_folders": true, "folder": folder, "profiles": profiles,
            "agents": [agent("codex", true), agent("claude", claude)],
        });
        if host == HERE || !self.earlier {
            setup["terminals"] = json!(host == HERE || !self.locked);
        }
        said("setup", setup)
    }

    fn answer(&mut self, host: &str, request: Ask) -> Result<Value> {
        Ok(match request {
            Ask::Install { .. } => {
                self.installed = true;
                self.setup(host)
            }
            Ask::AddProfile { name, .. } => {
                self.added.push(name);
                self.setup(host)
            }
            Ask::Folders { folder, .. } => {
                let names: &[&str] = match folder.as_str() {
                    "" => &["experiments", "storefront", "web"],
                    "web" => &["admin", "shop"],
                    _ => &[],
                };
                said("folders", json!({"path": folder, "names": names}))
            }
            Ask::CreateFolder { parent, name } => {
                said("folder_created", json!(format!("{parent}/{name}")))
            }
            Ask::Start {
                provider,
                folder,
                title,
                ..
            } => self.start(host, Some(provider), folder, title)?,
            Ask::StartShell { folder, title } => self.start(host, None, folder, title)?,
            Ask::SignIn { profile } => {
                let code = json!({"profile": profile, "state": "waiting", "code": "SMPL-CODE"});
                said("sign_in", code)
            }
            Ask::SignInStatus { profile } if !self.entered => {
                self.answer(host, Ask::SignIn { profile })?
            }
            Ask::SignInStatus { profile } | Ask::CancelSignIn { profile } => {
                let done = json!({"profile": profile, "state": "connected", "code": null});
                said("sign_in", done)
            }
            _ => self.setup(host),
        })
    }
}

/// Comes before the answers that all areas share. It hands back what it does
/// not answer.
pub fn answer(work: &mut Work, operation: Operation) -> Result<Result<Update>, Box<Operation>> {
    let Operation::Agent(host, request) = operation else {
        return Err(Box::new(operation));
    };
    let said = work.starts.answer(&host, request);
    Ok(said.and_then(read).map(Update::Agent))
}

/// New session asks for the computer with its folder and for the agent with
/// its account. A start that fails keeps both and says why.
#[test]
#[ignore = "it draws pictures"]
fn tour_starts_an_agent() {
    const AGENT: &str = "Agent profile: Claude Code · Work";
    const FOLDER: &str = "Project folder: Studio PC · web";
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    let starts = |tour: &super::Tour| {
        let asked = tour.asked("agent studio-pc").into_iter();
        asked
            .filter(|one| one.contains("\"start\""))
            .collect::<Vec<_>>()
    };
    tour.rest(2.);
    tour.press("Browse sessions");
    tour.see("Search projects or sessions");
    tour.press("New session");
    tour.see("Project folder: Studio PC · Projects");
    tour.see("Agent profile: Codex · Work");
    tour.see("Title");
    tour.rest(0.5);
    tour.picture("new-session");

    tour.press("Project folder");
    tour.see("Choose a folder…");
    tour.rest(0.3);
    tour.picture("new-session-folders");
    tour.press("Studio PC · web");
    tour.press("Agent profile");
    tour.press("Claude Code · Work");
    tour.see(FOLDER);
    let words = "The agent could not start in this folder.";
    tour.work.lock().unwrap().starts.refuses = Some(words);
    tour.press("Start agent");
    tour.see(words);
    tour.see(FOLDER);
    tour.see(AGENT);
    tour.rest(0.5);
    tour.picture("new-session-refused");
    // Nobody knows whether the computer got this one.
    tour.work.lock().unwrap().starts.breaks = true;
    tour.press("Start agent");
    tour.see("Could not confirm the start.");
    tour.see(FOLDER);
    tour.see(AGENT);
    tour.picture("new-session-lost");
    {
        let starts = &mut tour.work.lock().unwrap().starts;
        (starts.refuses, starts.breaks) = (None, false);
    }
    tour.press("Start agent");
    // The terminal of the new session is on the screen.
    tour.see("Focus terminal");
    tour.see("web");
    tour.picture("new-session-started");
    let asked = starts(&tour);
    assert_eq!(asked.len(), 3);
    let last = r#"{"operation":"start","provider":"claude","profile":"claude-work","folder":"web","title":"web"}"#;
    assert!(asked.iter().all(|one| one.ends_with(last)), "{asked:#?}");
}

/// Every session has the mark of its agent, and a terminal has its symbol.
#[test]
#[ignore = "it draws pictures"]
fn tour_shows_the_mark_of_each_agent() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().starts.kinds = true;
    tour.size.y = 1120.;
    tour.rest(2.);
    tour.press("Browse sessions");
    tour.see("Map view");
    tour.see("Local shell");
    tour.rest(0.5);
    tour.picture("sessions-kinds");
}

/// The field with the title of a new session.
fn title(tour: &super::Tour) -> Option<&str> {
    let mut nodes = tour.nodes.iter().map(|(_, node)| node);
    let field =
        nodes.find(|node| node.supports_action(Action::Focus) && node.label() == Some("Title"))?;
    field.value()
}

/// Writes these words in place of the ones in that field.
fn write_title(tour: &mut super::Tour, words: &str) {
    tour.focus("Title");
    tour.frame(vec![Event::Key {
        key: Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    }]);
    tour.write(words);
}

/// A plain terminal starts with a title. A start that fails keeps both, and
/// a computer that opens none says what helps.
#[test]
#[ignore = "it draws pictures"]
fn tour_starts_a_terminal() {
    const TITLE: &str = "Watch the build";
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().starts.locked = true;
    tour.rest(2.);
    tour.press("Browse sessions");
    tour.see("Search projects or sessions");
    tour.press("New session");
    tour.see("Project folder: Studio PC · Projects");
    super::team::press_last(&mut tour, "Terminal");
    tour.see("Open terminal");
    tour.gone("Agent profile: Codex · Work");
    tour.press("Project folder");
    tour.press("Studio PC · web");
    assert_eq!(title(&tour), Some("web"), "the folder names it");
    write_title(&mut tour, TITLE);
    assert_eq!(title(&tour), Some(TITLE));
    tour.picture("new-terminal");
    let words = "This computer doesn’t let this device use terminals.";
    tour.work.lock().unwrap().starts.refuses = Some(words);
    tour.press("Open terminal");
    tour.see(words);
    assert_eq!(title(&tour), Some(TITLE));
    tour.see("Project folder: Studio PC · web");
    tour.rest(0.5);
    tour.picture("new-terminal-refused");
    tour.work.lock().unwrap().starts.refuses = None;

    // Another computer has the right turned off, and the title moves along.
    tour.press("Project folder");
    tour.press("On VEGA…");
    tour.see("Project folder: VEGA · projects");
    tour.see("Terminal input is off for this phone. On VEGA, turn on Allow phone terminal input under Settings → Devices & access.");
    assert_eq!(title(&tour), Some(TITLE));
    tour.picture("new-terminal-off");
    let asked = |tour: &super::Tour, host: &str| {
        let asked = tour.asked(&format!("agent {host}")).into_iter();
        asked
            .filter(|one| one.contains("\"start"))
            .collect::<Vec<_>>()
    };
    let mut buttons = tour.nodes.iter().map(|(_, node)| node);
    let button = buttons.find(|node| node.label() == Some("Open terminal"));
    assert!(button.unwrap().is_disabled(), "nothing starts there");
    assert!(asked(&tour, SERVER).is_empty());
    // A version from before titles starts only agents.
    {
        let starts = &mut tour.work.lock().unwrap().starts;
        (starts.locked, starts.earlier) = (false, true);
    }
    tour.press("Project folder");
    tour.press("On Studio PC…");
    tour.see("Project folder: Studio PC · Projects");
    tour.press("Project folder");
    tour.press("On VEGA…");
    tour.see("Update Togle on VEGA");
    tour.see("Start agent");
    assert_eq!(title(&tour), None);
    tour.picture("new-session-earlier");

    tour.press("Project folder");
    tour.press("On Studio PC…");
    tour.see("Project folder: Studio PC · Projects");
    tour.press("Project folder");
    tour.press("Studio PC · web");
    assert_eq!(title(&tour), Some(TITLE));
    tour.press("Open terminal");
    tour.see("Focus terminal");
    tour.see(TITLE);
    tour.rest(0.5);
    tour.picture("new-terminal-started");
    let asked = asked(&tour, HERE);
    let last = r#"{"operation":"start_shell","folder":"web","title":"Watch the build"}"#;
    assert_eq!(asked.len(), 2);
    assert!(asked.iter().all(|one| one.ends_with(last)), "{asked:#?}");
}

/// The sheet leads to a folder further down, to a new one, to another computer
/// and to the agents there.
#[test]
#[ignore = "it draws pictures"]
fn tour_prepares_a_new_session() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.rest(2.);
    tour.press("Browse sessions");
    tour.see("Search projects or sessions");
    tour.press("New session");
    tour.see("Project folder: Studio PC · Projects");
    tour.press("Project folder");
    tour.press("Choose a folder…");
    tour.see("Choose a folder on Studio PC");
    // The list behind it has a folder of this name as well.
    super::team::press_last(&mut tour, "web");
    tour.see("Projects/web");
    tour.see("shop");
    tour.picture("new-session-browse");
    tour.press("New folder…");
    tour.write("landing");
    tour.picture("new-session-folder");
    tour.press("Create");
    tour.see("Project folder: Studio PC · web/landing");

    tour.press("Agent profile");
    tour.press("Codex · Personal");
    tour.press("Project folder");
    tour.press("On VEGA…");
    // The other computer has its own folders, and an agent with this name.
    tour.see("Project folder: VEGA · projects");
    tour.see("Agent profile: Codex · Personal");
    tour.press("Agent profile");
    tour.press("Agents and profiles…");
    tour.see("Agents on VEGA");
    tour.see("Not installed");
    tour.picture("agents");
    tour.press("Install Claude Code");
    tour.gone("Not installed");
    tour.press("Sign in to Personal");
    tour.see("SMPL-CODE");
    tour.picture("agents-code");
    // It looks again until someone entered the code.
    tour.work.lock().unwrap().starts.entered = true;
    tour.see("Signed in.");
    tour.focus("Name of the new profile");
    tour.write("Studio");
    tour.press("Add profile");
    tour.see("Sign in to Studio");
    tour.press("Done");
    tour.press("Agent profile");
    tour.see("Codex · Studio");
    tour.press("Claude Code · Work");
    tour.press("Start agent");
    tour.see("Focus terminal");
    let asked = tour.asks(&format!("agent {SERVER}"), 0, Duration::ZERO);
    let started = asked.last().unwrap();
    assert!(started.contains("\"start\"") && started.contains("claude-work"));
}

/// The focus button takes the strip at the bottom and everything in the header
/// but the way back and the name away. The same button brings them back, and
/// so does the Back button of the phone. A Geni session shows its terminal
/// meanwhile and its chat again afterwards.
#[test]
#[ignore = "it draws pictures"]
fn tour_gives_a_terminal_the_screen() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    let around = ["Ask Geni", "Open task", "Manage session", "Calendar"];
    let shows = |tour: &super::Tour, words: &str| tour.texts().iter().any(|text| text == words);
    tour.work.lock().unwrap().team = true;
    tour.rest(2.);
    tour.press("Browse sessions");
    tour.see("Storefront");
    tour.press("Storefront");
    tour.see("Focus terminal");
    tour.rest(0.5);
    let before: Vec<_> = around.map(|words| shows(&tour, words)).into();
    assert!(before[0] && before[3], "{:#?}", tour.texts());
    tour.picture("terminal");
    tour.press("Focus terminal");
    tour.see("Leave focus mode");
    assert!(around.iter().all(|words| !shows(&tour, words)));
    assert!(shows(&tour, "Back to list") && shows(&tour, "Storefront"));
    tour.picture("terminal-focus");
    tour.press("Leave focus mode");
    tour.see("Focus terminal");
    let after: Vec<_> = around.map(|words| shows(&tour, words)).into();
    assert_eq!(before, after);
    // The Back button ends the focus mode first, and then the terminal.
    tour.press("Focus terminal");
    tour.see("Leave focus mode");
    tour.key(Key::BrowserBack);
    tour.see("Focus terminal");
    tour.key(Key::BrowserBack);
    tour.see("Search projects or sessions");

    tour.press("Friday release");
    tour.see("2 linked sessions");
    assert!(!shows(&tour, "Leave focus mode"));
    tour.press("Focus terminal");
    tour.see("Leave focus mode");
    assert!(!shows(&tour, "2 linked sessions") && !shows(&tour, "Chat"));
    tour.picture("terminal-focus-geni");
    tour.press("Leave focus mode");
    tour.see("2 linked sessions");
    tour.see("Ship the release on Friday.");
    assert!(shows(&tour, "Chat") && shows(&tour, "Calendar"));
}

/// A session looks as in the design: its terminals stand in a strip below the
/// header, and YOLO in the line below the screen. The same line has what a
/// phone needs besides, and the keys take its place.
#[test]
#[ignore = "it draws pictures"]
fn tour_has_the_terminals_above_the_screen_and_its_tools_below() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    const AGENT: [&str; 12] = [
        "> Codex · Work",
        "  ~/Projects/storefront",
        "",
        "› Fix dates in CSV exports",
        "",
        "• The exporter used UTC for the date.",
        "  Edited src/reports/export.ts",
        "",
        "  18 passed · 0 failed · 0.84s",
        "",
        "The patch is ready for review.",
        "",
    ];
    tour.work.lock().unwrap().shells = true;
    // Where something with this name is, from its top to its bottom.
    let place = |tour: &super::Tour, name: &str| {
        let named = |node: &Node| {
            let words = node.label().or_else(|| node.value());
            words.is_some_and(|words| words.trim_end() == name)
        };
        let mut nodes = tour.nodes.iter().map(|(_, node)| node);
        let found = nodes.find(|node| named(node)).and_then(Node::bounds);
        let place = found.unwrap_or_else(|| panic!("no {name}: {:#?}", tour.texts()));
        (place.y0, place.y1)
    };
    tour.rest(2.);
    tour.press("Browse sessions");
    tour.see("Storefront");
    tour.press("Storefront");
    // The strip and the line are there before the screen, and stay in place.
    tour.see("Connecting…");
    let before = [place(&tour, "Codex"), place(&tour, "YOLO off")];
    tour.picture("terminal-connecting");
    let ctx = tour.ctx.clone();
    let mut played = tour.phone.terminal.as_mut().unwrap().play(&ctx);
    played.shows(&AGENT);
    tour.see("Connected");
    tour.see("The patch is ready for review.");
    assert_eq!(before, [place(&tour, "Codex"), place(&tour, "YOLO off")]);
    let line = place(&tour, "The patch is ready for review.");
    assert!(place(&tour, "Terminal 2").1 <= line.0);
    for tool in ["YOLO off", "Chat", "Select", "Paste", "Open keyboard"] {
        assert!(line.1 <= place(&tour, tool).0, "{tool}");
    }
    tour.picture("terminal-live");

    tour.press("Select");
    tour.see("Drag over the words");
    tour.picture("terminal-select");
    tour.press("Cancel");
    tour.see("YOLO off");
    // The search marks words in the terminal, and the program hears nothing.
    tour.press("Find in terminal");
    tour.rest(0.2);
    tour.write("the");
    tour.rest(1.);
    tour.gone("Nothing found");
    tour.picture("terminal-find");
    tour.write(" weather");
    tour.see("Nothing found");
    tour.see("The patch is ready for review.");
    tour.press("Close terminal search");
    tour.gone("Nothing found");
    tour.see("YOLO off");
    tour.press("Open keyboard");
    tour.see("Stop typing");
    tour.see("Terminal 2");
    tour.picture("terminal-keys");
    tour.press("Stop typing");
    tour.see("YOLO off");

    // A shell has no permissions of its own, and closes from its tab. The way
    // to its agent stands between the screen and the line.
    tour.press("Terminal 2");
    tour.rest(0.3);
    played.shows(&["$ npm test", "18 passed", "$ "]);
    tour.see("Ask Codex");
    tour.see("Connected");
    tour.gone("YOLO off");
    tour.see("Close Terminal 2");
    let row = ["18 passed", "Ask Codex", "Connected"];
    let [above, ask, below] = row.map(|name| place(&tour, name));
    assert!(above.1 <= ask.0 && ask.1 <= below.0);
    tour.picture("terminal-shell");
    tour.press("Codex");
    tour.rest(0.3);
    played.shows(&AGENT);
    tour.see("YOLO off");
    tour.gone("Ask Codex");
    // The conversation has the same line, which leads back to the terminal.
    tour.press("Chat");
    tour.see("The fix is ready for review.");
    let row = [
        "Open terminal",
        "The fix is ready for review.",
        "Message Codex",
    ];
    for name in ["YOLO off", "Message options"] {
        tour.see(name);
    }
    let shown = |tour: &super::Tour, words: &str| {
        let has = |node: &Node| {
            let name = node.label().or_else(|| node.value());
            name.is_some_and(|name| name.contains(words))
        };
        let mut nodes = tour.nodes.iter().map(|(_, node)| node);
        let found = nodes.find(|node| has(node)).and_then(Node::bounds);
        found.unwrap_or_else(|| panic!("no {words}: {:#?}", tour.texts()))
    };
    let [line, said, reply] = row.map(|name| shown(&tour, name));
    assert!(line.y1 <= said.y0 && said.y1 <= reply.y0);
    tour.picture("session-chat");
    tour.press("Message options");
    tour.see("Copy");
    tour.see("Quote");
    tour.picture("session-chat-options");
    tour.press("Copy");
    tour.see("Reply copied");
    tour.press("Open terminal");
    tour.see("Focus terminal");
    // The sample has no connection that stays, so it opens a new one.
    let mut played = tour.phone.terminal.as_mut().unwrap().play(&ctx);
    played.shows(&AGENT);
    tour.see("Connected");
    tour.see("Close Terminal 2");
}

/// The terminal says that its agent waits, and the phone reads what it asks.
/// The line above the terminal leads to the review in the conversation.
#[test]
#[ignore = "it draws pictures"]
fn tour_reviews_a_command_from_the_terminal() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    let line = "The agent needs permission for one command.";
    tour.rest(2.);
    tour.press("Browse sessions");
    tour.press("Storefront");
    tour.see("Connecting…");
    let ctx = tour.ctx.clone();
    let mut played = tour.phone.terminal.as_mut().unwrap().play(&ctx);
    played.shows(&["Codex is ready."]);
    tour.see("Connected");
    tour.rest(1.);
    assert!(tour.asked("chat studio-pc 11").is_empty(), "nothing waits");
    tour.work.lock().unwrap().asks = Some(super::team::command());
    played.status = AgentStatus::Waiting;
    played.shows(&["Codex is ready."]);
    tour.see(line);
    tour.see("Codex is ready.");
    assert_eq!(tour.asked("chat studio-pc 11").len(), 1);
    tour.picture("terminal-command");
    tour.press("Review command");
    tour.see("git log --oneline -5");
    tour.see("Approve once");
    tour.picture("terminal-command-review");
    tour.press("Deny");
    let decided = tour.asks("act studio-pc 11", 0, Duration::ZERO);
    assert_eq!(decided, ["act studio-pc 11 decide 6 false"]);
}

/// A dialog dims the strip behind the clock with the rest of the page.
#[test]
#[ignore = "it draws pictures"]
fn tour_dims_the_clock_under_a_dialog() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.rest(2.);
    tour.press("Browse sessions");
    tour.see("Search projects or sessions");
    tour.rest(0.5);
    // The strip and the page right below it have one color, before and after.
    let (strip, page) = ([4, 4], [4, 30]);
    let clear = tour.colors("clock", [strip, page]);
    assert_eq!(clear[0], clear[1]);
    tour.press("New session");
    tour.see("Agent profile: Codex · Work");
    tour.rest(0.5);
    let dim = tour.colors("clock-dialog", [strip, page]);
    assert_eq!(dim[0], dim[1]);
    assert_ne!(clear[0], dim[0]);
}

/// The Sessions page lists what each computer shares, and a press opens one.
#[test]
#[ignore = "it draws pictures"]
fn tour_opens_the_sessions() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.rest(2.);
    tour.press("Browse sessions");
    tour.rest(1.5);
    tour.see("Search projects or sessions");
    tour.picture("sessions-tree");
    tour.press("Waiting");
    tour.rest(0.5);
    tour.picture("sessions-waiting");
    tour.press("All");
    tour.press("Agent usage");
    tour.see("Keep in reserve");
    tour.rest(0.5);
    tour.picture("sessions-usage");
    tour.press("Close dialog");
    tour.press("Manage devices");
    tour.see("Managing computer");
    tour.picture("sessions-devices");
    tour.turn(-900.);
    tour.see("Pair this phone again");
}
