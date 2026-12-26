//! What the made-up host says about Geni sessions, and steps through them: New
//! session with a child, the page of the session, a review before a message
//! goes out and the settings of the session.
use super::{Tour, sample::Work};
use crate::launcher::{Page, computers::Place};
use eframe::egui::{Event, accesskit::Role};
use serde_json::{Value, json};

#[derive(Default)]
pub struct State {
    /// Only the steps of this file list a Geni session, so the others see the
    /// sessions as they were.
    pub on: bool,
    paused: bool,
    /// Its own agent does not run.
    stopped: bool,
    revision: u64,
    /// The linked agent waits for a decision about this command.
    command: Option<&'static str>,
    /// A second Geni session leads the same agent.
    two: bool,
}

const LEAD: u64 = 11;
const OTHER: u64 = 14;

fn agent(session: u64, provider: &str, title: &str, project: &str, status: &str) -> Value {
    json!({
        "key": {"session": session}, "title": title, "provider": provider,
        "computer": "My computer", "project": project, "status": status,
        "report": format!("{title} has no failing checks."),
    })
}

fn members() -> [Value; 1] {
    [agent(12, "claude", "Welcome screen", "web", "ready")]
}

fn lead(state: &State) -> Value {
    json!({
        "session": LEAD, "name": "Storefront team", "purpose": "Check the CSV export.",
        "revision": state.revision, "paused": state.paused, "provider": "codex",
        "account": "Work", "members": [{"session": 12}],
        "status": if state.stopped { "stopped" } else { "working" },
    })
}

fn other() -> Value {
    json!({
        "session": OTHER, "name": "Export audit", "purpose": "Audit the export.",
        "revision": 1, "paused": false, "provider": "claude",
        "account": "Work", "status": "idle", "members": [{"session": 12}],
    })
}

fn geni(data: Value) -> Option<Value> {
    super::sample::reply("geni_sessions", data)
}

/// Comes before the answers that all areas share.
pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    if let Some(command) = work.team.command
        && name == "codex_chat"
        && action["session"] == 12
    {
        return super::sample::reply("chat", waiting_chat(command));
    }
    if work.team.command.is_some() && name == "codex_decide" {
        work.team.command = None;
        return Some(json!({"result": "ok"}));
    }
    // The made-up VPS keeps no Geni session and takes new children.
    if name == "start_device_geni_sessions" {
        return match action["request"]["op"].as_str()? {
            "list" => geni(json!({"result": "leads", "leads": [], "writes": true})),
            "choices" => geni(json!({"result": "choices", "agents": []})),
            "places" => geni(json!({"result": "places", "computer": "VEGA",
                "folders": ["", "api-server"], "shared": "northstar",
                "profiles": [{"provider": "codex", "id": "Work", "name": "Work"}]})),
            _ => geni(json!({"result": "done"})),
        };
    }
    if name != "geni_sessions" {
        return None;
    }
    let state = &mut work.team;
    let request = &action["request"];
    match request["op"].as_str()? {
        "list" => {
            let leads = match () {
                () if !state.on => Vec::new(),
                () if state.two => vec![lead(state), other()],
                () => vec![lead(state)],
            };
            geni(json!({"result": "leads", "leads": leads, "writes": true}))
        }
        "open" => {
            let members: Vec<_> = members()
                .into_iter()
                .map(|agent| json!({"agent": agent}))
                .collect();
            let lead = match request["lead"].as_u64()? {
                OTHER => other(),
                _ => lead(state),
            };
            geni(json!({"result": "open", "view": {
                "lead": lead, "computer": "My computer", "project": "storefront",
                "members": members, "turns": [], "writes": true,
            }}))
        }
        "choices" => geni(json!({"result": "choices", "agents": members()})),
        "create" | "save" => {
            state.on = true;
            state.revision += 1;
            geni(json!({"result": "saved", "lead": LEAD}))
        }
        "prepare" => {
            let rows: Vec<_> = members()
                .into_iter()
                .map(|agent| {
                    let words = request["text"].as_str();
                    let words = words.unwrap_or("Report progress and any blockers.");
                    json!({"agent": agent, "text": words, "chosen": true})
                })
                .collect();
            geni(json!({"result": "review", "review": {
                "ticket": "made-up", "lead": LEAD, "agents": rows,
            }}))
        }
        "check" => geni(json!({"result": "checked"})),
        "send" => geni(json!({"result": "sent", "turn": "made-up", "waits": false})),
        "pause" => {
            state.paused = request["paused"].as_bool()?;
            state.revision += 1;
            geni(json!({"result": "done"}))
        }
        "ask" | "discard" | "dismiss" => geni(json!({"result": "done"})),
        _ => None,
    }
}

fn waiting_chat(command: &str) -> Value {
    json!({
        "ready": false, "working": true, "disconnected": false, "messages": [],
        "notice": null, "draft": {"text": "", "version": 0}, "queued": [],
        "pending": [{"id": 41, "prompt": {
            "kind": "command",
            "command": command,
            "folder": "/fixture/storefront",
            "approve": true, "deny": true,
            "details": {"reason": "It reads the local changes and publishes nothing."},
        }}],
    })
}

impl State {
    /// The host lists a Geni session.
    pub(super) fn on(&mut self) {
        self.on = true;
    }

    /// The agent of the welcome screen wants to run this.
    pub(super) fn waits_with(&mut self, command: &'static str) {
        self.command = Some(command);
    }
}

impl Tour {
    pub(super) fn mentions(&self, words: &str) -> bool {
        self.texts().iter().any(|text| text.contains(words))
    }

    /// The button with this name can be pressed.
    #[track_caller]
    fn works(&self, name: &str) -> bool {
        let mut nodes = self.nodes.iter().map(|(_, node)| node);
        let button = nodes.find(|node| {
            node.role() == Role::Button && node.label().is_some_and(|label| label == name)
        });
        let button = button.unwrap_or_else(|| panic!("no “{name}”: {:#?}", self.texts()));
        !button.is_disabled()
    }

    fn team(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.host.work.lock().unwrap().team);
    }

    #[track_caller]
    fn asked_about(&self, op: &str) -> String {
        let asked = self.host.asked("geni_sessions");
        let words = format!("\"op\":\"{op}\"");
        let found = asked.iter().find(|one| one.contains(&words));
        found
            .cloned()
            .unwrap_or_else(|| panic!("no {op}: {asked:#?}"))
    }
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_a_geni_session() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    // New session opens with Geni, and needs a child before it can be made.
    let ctx = tour.ctx.clone();
    tour.window.folder = std::env::temp_dir().display().to_string();
    tour.window.new_lead(&ctx);
    tour.see("New Geni session");
    tour.see("Choose at least one existing session or create a child.");
    tour.picture("team-new");
    tour.press("New child");
    tour.see("New child 1");
    tour.picture("team-new-child");
    // The name of the new child is selected, so what someone types replaces it.
    tour.frame(vec![Event::Text("Export checks".into())]);
    tour.rest(0.2);
    // A second child scrolls into view, and can leave again.
    tour.press("New child");
    tour.rest(0.3);
    tour.frame(vec![Event::Text("Staging".into())]);
    tour.see("Staging");
    tour.rest(0.7);
    tour.picture("team-new-child-2");
    tour.press("Remove new child 2");
    // A child can start in a shared folder of a paired computer.
    tour.press("Change child 1 setup");
    tour.press("Project");
    tour.press("VEGA · api-server");
    tour.see("VEGA · api-server");
    tour.picture("team-new-child-away");
    tour.press("Create Geni session");
    let created = tour.asked_about("create");
    assert!(created.contains("\"children\":[{"), "{created}");
    assert!(created.contains("\"host\":\"vega\""), "{created}");
    assert!(created.contains("\"Export checks\""), "{created}");
    // The new session shows its chat.
    tour.see("Geni session created");
    tour.see("Storefront team");
    tour.see("Here’s the latest from your linked sessions.");
    tour.picture("team-chat");
    tour.press("Check progress");
    tour.asked_about("ask");
    tour.press("Assign work");
    tour.see("Review messages");
    tour.picture("team-review");
    tour.press("Cancel");
    tour.asked_about("discard");
    tour.press("1 linked session");
    tour.see("Linked sessions");
    tour.picture("team-linked");
    tour.press("Message Welcome screen");
    tour.see("Review messages");
    tour.press("Cancel");
    tour.press("Manage Geni session");
    tour.see("Manage Geni session");
    tour.picture("team-manage");
    tour.press("Cancel");
    tour.press("Pause");
    tour.see("Coordination paused.");
    tour.press("Resume");
    tour.see("Here’s the latest from your linked sessions.");
    tour.press("Terminal");
    tour.rest(1.);
    tour.picture("team-terminal");
    // The bar of a Geni session with a task also manages the link.
    tour.press("Manage task link");
    tour.see("Unlink task");
    tour.picture("team-unlink-task");
    tour.press("Cancel");
    // Another agent can become a Geni session from its menu.
    let ctx = tour.ctx.clone();
    tour.window.make_lead(&ctx, Place::Local(12));
    tour.see("Make this a Geni session");
    tour.picture("team-make");
    tour.press("Cancel");
    // A command of a linked agent is decided beside its terminal.
    tour.team(|state| state.waits_with("git diff -- docs/release-notes.md"));
    tour.press("1 linked session");
    tour.see("Linked sessions");
    tour.see("Manage session");
    assert!(
        !tour
            .texts()
            .iter()
            .any(|word| word == "Ask this Geni session")
    );
    tour.picture("team-terminal-linked");
    tour.press("Open Welcome screen terminal");
    tour.see("Back to Storefront team");
    // Sessions had the Geni session itself, so nothing lies over a page.
    assert_eq!(tour.count("Close Geni session"), 0, "{:#?}", tour.texts());
    tour.see("The agent needs permission for one command.");
    tour.press("Review command");
    tour.see("Only the first decision counts.");
    tour.picture("team-command");
    tour.press("Approve once");
    tour.rest(1.);
    let decided = tour.host.asked("codex_decide");
    assert!(
        decided.iter().any(|one| one.contains("\"allow\":true")),
        "{decided:#?}"
    );
    tour.picture("team-member");
    tour.press("Back to Storefront team");
    tour.see("1 linked session");
    println!("not answered: {:?}", tour.host.unknown());
}

/// A task whose agent a Geni session leads says so and opens that session.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_a_task_that_geni_leads() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.host.work.lock().unwrap().team.on = true;
    tour.rest(1.5);
    tour.open(Page::Tasks);
    tour.press("Review the welcome screen");
    tour.see("Open Geni");
    tour.picture("team-task");
    tour.press("Open Geni");
    tour.see("Storefront team");
    tour.see("Here’s the latest from your linked sessions.");
    // It stands where Ask Geni does, so the task stays beside it.
    tour.see("Mark as done");
    tour.picture("team-task-geni");
    // Its terminal has the work area, and its chat goes back beside the task.
    tour.press("Terminal");
    tour.rest(0.5);
    assert!(!tour.mentions("Mark as done"), "{:#?}", tour.texts());
    tour.press("Chat");
    tour.rest(0.5);
    tour.see("Mark as done");
    // The terminal of a linked session has the work area too.
    tour.press("Open Welcome screen terminal");
    tour.rest(1.);
    tour.see("Back to Storefront team");
    tour.picture("team-task-member");
    tour.press("Back to Storefront team");
    tour.rest(0.5);
    tour.see("Mark as done");
    tour.see("Here’s the latest from your linked sessions.");
    // The header leads to the task of the Geni session, and that task back.
    tour.press("Open task");
    tour.see("The fix is ready for review.");
    tour.press("Open Geni");
    tour.see("Here’s the latest from your linked sessions.");
    tour.press("Close Geni session");
    tour.see("The fix is ready for review.");
    // Ask Geni takes its room back.
    tour.press("Open Geni");
    tour.press("Ask Geni");
    tour.rest(0.5);
    let session = "Here’s the latest from your linked sessions.";
    assert!(!tour.mentions(session), "{:#?}", tour.texts());
    tour.see("Mark as done");
    println!("not answered: {:?}", tour.host.unknown());
}

/// Two Geni sessions lead the agent of a task, so someone picks one.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_a_task_that_two_geni_sessions_lead() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    {
        let mut work = tour.host.work.lock().unwrap();
        (work.team.on, work.team.two) = (true, true);
    }
    tour.rest(1.5);
    tour.open(Page::Tasks);
    tour.press("Review the welcome screen");
    tour.press("Open Geni");
    tour.see("Choose a Geni session");
    tour.see("Export audit");
    tour.picture("team-choose");
    // Closed, it leaves the task as it was.
    tour.press("Close Ask Geni");
    tour.rest(0.5);
    assert!(
        !tour.mentions("Choose a Geni session"),
        "{:#?}",
        tour.texts()
    );
    tour.press("Open Geni");
    tour.press("Export audit");
    tour.see("Here’s the latest from your linked sessions.");
    tour.see("Audit the export.");
    assert!(
        !tour.mentions("Choose a Geni session"),
        "{:#?}",
        tour.texts()
    );
    tour.picture("team-chosen");
    tour.press("Close Geni session");
    tour.see("Review the welcome screen");
    println!("not answered: {:?}", tour.host.unknown());
}

/// GEN-13, GEN-15 and GEN-21. What someone else changed, an agent that stopped
/// and the only child of another session stop a change before it goes out.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_what_a_geni_session_refuses() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.team(|team| team.on = true);
    tour.rest(1.5);
    let ctx = tour.ctx.clone();
    tour.window.make_lead(&ctx, Place::Local(12));
    tour.see("This is the only child of Storefront team.");
    tour.press("New child");
    tour.see("New child 1");
    assert!(!tour.works("Make Geni session"));
    tour.picture("team-only-child");
    tour.press("Cancel");
    tour.window.open_lead(&ctx, Place::Local(LEAD));
    tour.press("Chat");
    tour.see("1 linked session");
    // Another window saves the settings while the form is open.
    tour.press("Manage Geni session");
    tour.rest(0.5);
    assert!(tour.works("Save changes") && tour.works("Return to agent"));
    tour.team(|team| team.revision += 1);
    tour.see("The session changed. Open its settings again.");
    assert!(!tour.works("Save changes") && !tour.works("Return to agent"));
    tour.picture("team-changed");
    tour.press("Cancel");
    tour.press("Manage Geni session");
    tour.rest(0.5);
    assert!(tour.works("Save changes"));
    tour.press("Cancel");
    // Its agent ends. The linked agents go on, and nobody asks them.
    tour.team(|team| team.stopped = true);
    tour.see("The agent of this session stopped.");
    tour.see("Unavailable");
    assert!(!tour.works("Check progress") && !tour.works("Assign work"));
    tour.picture("team-stopped");
    tour.team(|team| team.stopped = false);
    tour.see("Here’s the latest from your linked sessions.");
    assert!(tour.works("Check progress"));
}

/// GEN-11. A new session that moves to another computer in the same account
/// takes its new child along.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_a_new_geni_session_that_moves() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    let ctx = tour.ctx.clone();
    tour.window.folder = std::env::temp_dir().display().to_string();
    tour.window.new_lead(&ctx);
    tour.see("New Geni session");
    tour.press("New child");
    tour.frame(vec![Event::Text("Export checks".into())]);
    tour.rest(0.7);
    tour.press("Change Geni setup");
    tour.press("Project");
    tour.press("VEGA · api-server");
    tour.rest(1.);
    tour.see("Export checks");
    tour.picture("team-moved");
    tour.press("Create Geni session");
    tour.rest(0.5);
    let sent = tour.host.asked("start_device_geni_sessions");
    let created = sent.iter().find(|one| one.contains("\"op\":\"create\""));
    let created = created.unwrap_or_else(|| panic!("no create: {sent:#?}"));
    assert!(created.contains("\"Export checks\""), "{created}");
}

/// The pages in a window as narrow as a phone's.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_a_geni_session_in_a_narrow_window() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.team(|team| team.on = true);
    tour.size = [700., 800.].into();
    tour.rest(1.5);
    let ctx = tour.ctx.clone();
    tour.window.open_lead(&ctx, Place::Local(LEAD));
    tour.press("Chat");
    tour.see("Here’s the latest from your linked sessions.");
    tour.picture("team-narrow");
    tour.press("1 linked session");
    tour.see("Linked sessions");
    tour.picture("team-narrow-linked");
    tour.press("Message Welcome screen");
    tour.see("Review messages");
    tour.picture("team-narrow-review");
    tour.press("Cancel");
    tour.press("Manage Geni session");
    tour.rest(0.5);
    tour.picture("team-narrow-manage");
    tour.press("Return to agent");
    tour.see("Return to a regular agent?");
    tour.picture("team-narrow-return");
    tour.press("Cancel");
    tour.rest(0.3);
    tour.press("Cancel");
    tour.window.folder = std::env::temp_dir().display().to_string();
    tour.window.new_lead(&ctx);
    tour.see("New Geni session");
    tour.picture("team-narrow-new");
}
