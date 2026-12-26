//! What the paired computer says when someone starts a session there, and
//! steps through its dialog.
use super::super::agents::{Spot, plan::Which};
use super::{Tour, sample::Work, sample::reply};
use serde_json::{Value, json};
use togle_native_terminal::pages::tree::start::Kind;
use togle_session::{DeviceAgentRequest as Ask, Provider};

/// Tickets for these answers begin here.
const ANSWERS: u64 = 5000;
/// The first session that starts there gets this key.
const STARTED: usize = 48;

/// The agents and folders of the paired computer.
#[derive(Default)]
pub struct State {
    /// It takes requests for new sessions. The other tours have none.
    pub open: bool,
    /// It turns every start down with these words.
    refuses: Option<&'static str>,
    /// It lets this computer start agents, but not use terminals.
    locked: bool,
    /// It has no agent profile.
    bare: bool,
    answers: Vec<Value>,
    /// What started there: the agent, or a terminal, and its title.
    running: Vec<(&'static str, String)>,
}

fn said(result: &str, data: Value) -> Value {
    json!({"result": result, "data": data})
}

impl State {
    fn setup(&self) -> Value {
        let agent = |provider: &str| {
            json!({
                "provider": provider, "installed": true, "can_install": false,
                "installing": false,
            })
        };
        let profile = |provider: &str, name: &str| {
            let id = format!("{provider}-{}", name.to_lowercase());
            json!({"provider": provider, "id": id, "name": name})
        };
        let profiles = match self.bare {
            true => Vec::new(),
            false => vec![
                profile("codex", "Work"),
                profile("codex", "Personal"),
                profile("claude", "Work"),
            ],
        };
        said(
            "setup",
            json!({
                "browse_folders": true, "folder": "projects", "terminals": !self.locked,
                "agents": [agent("codex"), agent("claude")], "profiles": profiles,
            }),
        )
    }

    fn start(&mut self, agent: &'static str, title: String) -> Value {
        if let Some(words) = self.refuses {
            return said("error", json!(words));
        }
        self.running.push((agent, title));
        let key = STARTED + self.running.len() - 1;
        said("started", json!(key.to_string()))
    }

    fn answer(&mut self, request: Ask) -> Value {
        match request {
            Ask::Folders { folder, .. } => {
                let names: &[&str] = match folder.as_str() {
                    "" => &["experiments", "storefront", "web"],
                    "web" => &["admin", "shop"],
                    "gone" => {
                        let words = "That shared folder is unavailable. Choose another folder.";
                        return said("error", json!(words));
                    }
                    _ => &[],
                };
                said("folders", json!({"path": folder, "names": names}))
            }
            Ask::Start {
                provider, title, ..
            } => {
                let agent = match provider {
                    Provider::Codex => "codex",
                    _ => "claude",
                };
                self.start(agent, title)
            }
            Ask::StartShell { title, .. } => self.start("terminal", title),
            _ => self.setup(),
        }
    }

    fn sessions(&self, now: i64) -> Value {
        let own = self
            .running
            .iter()
            .enumerate()
            .map(|(index, (agent, title))| {
                let asks = *agent != "terminal";
                json!({
                    "key": (STARTED + index).to_string(), "agent": agent, "profile_label": "Work",
                    "updated_at": now * 1000, "waiting": false, "title": title,
                    "folder": "/fixture/web", "state": "idle", "can_read": asks, "can_send": asks,
                    "terminal": true, "mine": asks,
                })
            });
        json!({
            "sessions": own.collect::<Vec<_>>(), "can_setup": true, "can_usage": true,
            "geni_sessions": false, "services": {"calendar": false},
        })
    }
}

/// Comes before the answers that all areas share.
pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    let now = work.now;
    let state = &mut work.starts;
    if !state.open {
        return None;
    }
    match name {
        "start_device_agent_request" => {
            let request = serde_json::from_value(action["request"].clone()).unwrap();
            let answer = state.answer(request);
            state.answers.push(answer);
            let ticket = ANSWERS + state.answers.len() as u64 - 1;
            reply("device_read_ticket", json!(ticket))
        }
        "device_read" => match action["ticket"].as_u64()? {
            1 => reply("paired_sessions", state.sessions(now)),
            ticket => {
                let at = usize::try_from(ticket.checked_sub(ANSWERS)?).ok()?;
                reply("device_agent_result", state.answers.get(at)?.clone())
            }
        },
        _ => None,
    }
}

/// A window beside a computer that takes new sessions.
fn began() -> Option<Tour> {
    let mut tour = Tour::begin()?;
    tour.host.work.lock().unwrap().starts.open = true;
    tour.until("VEGA takes new sessions", |tour| {
        !tour.window.paired.session_hosts().is_empty()
    });
    Some(tour)
}

/// The starts that the computer was asked for.
fn starts(tour: &Tour) -> Vec<Value> {
    let asked = tour.host.asked("start_device_agent_request").into_iter();
    let asked = asked.map(|one| serde_json::from_str::<Value>(&one).unwrap());
    let asked = asked.filter(|one| {
        let operation = one["request"]["operation"].as_str();
        operation.is_some_and(|name| name.starts_with("start"))
    });
    asked.collect()
}

fn folder(path: &str) -> Spot {
    Spot {
        device: Some("vega".into()),
        path: Some(path.into()),
        account: Some("Work".into()),
        ..Spot::default()
    }
}

/// The dialog of this computer leads to the same one for another computer. A
/// start that fails keeps what someone chose and says why.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_starts_an_agent_on_another_computer() {
    const FOLDER: &str = "Project folder: VEGA · web";
    const AGENT: &str = "Agent profile: Claude Code · Work";
    let Some(mut tour) = began() else {
        return;
    };
    tour.window
        .new_session(&tour.ctx.clone(), Spot::default(), Kind::Agent);
    tour.see("New session");
    tour.press("Project folder");
    tour.press("On VEGA…");
    tour.see("Project folder: VEGA · projects");
    tour.see("Agent profile: Codex · Work");
    tour.picture("start-far");
    tour.press("Project folder");
    tour.see("On Studio PC…");
    tour.picture("start-far-folders");
    tour.press("VEGA · web");
    tour.press("Agent profile");
    tour.press("Claude Code · Work");
    tour.see(FOLDER);
    let words = "The agent could not start in this folder.";
    tour.host.work.lock().unwrap().starts.refuses = Some(words);
    tour.press("Start agent");
    tour.see(words);
    tour.see(FOLDER);
    tour.see(AGENT);
    tour.picture("start-far-refused");
    tour.host.work.lock().unwrap().starts.refuses = None;
    tour.press("Start agent");
    tour.until("the dialog closes", |tour| tour.count("Start agent") == 0);
    tour.until("the new session shows", |tour| {
        tour.window.paired.in_use() && tour.count("web") > 0
    });
    tour.rest(1.);
    tour.picture("start-far-started");
    let asked = starts(&tour);
    assert_eq!(asked.len(), 2, "{asked:?}");
    for one in &asked {
        assert_eq!(one["device"], "vega");
        assert_eq!(
            one["request"],
            json!({
                "operation": "start", "provider": "claude", "profile": "claude-work",
                "folder": "web", "title": "web",
            })
        );
    }
    assert!(tour.host.asked("launch_profile").is_empty());
}

/// A folder of the computer takes a terminal where its owner allows it. One
/// that is gone makes room for no other folder unseen.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_starts_a_terminal_in_a_folder_of_another_computer() {
    let Some(mut tour) = began() else {
        return;
    };
    let ctx = tour.ctx.clone();
    tour.host.work.lock().unwrap().starts.locked = true;
    tour.window.new_session(&ctx, folder("web"), Kind::Terminal);
    tour.see("New terminal");
    tour.see("Terminal input is off for this computer. On VEGA, turn on Allow terminal input under Settings → Devices & access.");
    assert!(!tour.offers("Open terminal"), "{:#?}", tour.texts());
    tour.picture("start-far-off");
    tour.press("Cancel");
    tour.host.work.lock().unwrap().starts.locked = false;
    tour.window
        .new_session(&ctx, folder("gone"), Kind::Terminal);
    tour.see("That shared folder is unavailable. Choose another folder.");
    tour.see("Project folder");
    assert!(!tour.offers("Open terminal"), "{:#?}", tour.texts());
    tour.press("Cancel");
    tour.window.new_session(&ctx, folder("web"), Kind::Terminal);
    tour.see("Open terminal");
    // The folder is known, so nothing asks for one.
    assert_eq!(tour.count("Project folder"), 0, "{:#?}", tour.texts());
    tour.picture("start-far-terminal");
    tour.press("Open terminal");
    tour.until("the dialog closes", |tour| tour.count("Open terminal") == 0);
    let asked = starts(&tour);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let request = json!({"operation": "start_shell", "folder": "web", "title": "web"});
    assert_eq!(asked[0]["request"], request);
    assert!(tour.host.asked("start_project_shell").is_empty());
}

/// A computer without agent profiles leads to its own page of them, and its
/// page in Settings leads to its sessions.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_adds_an_agent_profile_on_another_computer() {
    let Some(mut tour) = began() else {
        return;
    };
    let ctx = tour.ctx.clone();
    tour.host.work.lock().unwrap().starts.bare = true;
    tour.window.new_session(&ctx, folder("web"), Kind::Agent);
    tour.see("Add an agent profile");
    assert!(!tour.offers("Start agent"), "{:#?}", tour.texts());
    tour.picture("start-far-bare");
    tour.press("Add an agent profile");
    tour.see("Agent profiles");
    tour.see("VEGA");
    tour.picture("start-far-profiles");
    assert!(starts(&tour).is_empty());

    tour.window.open_device_settings(&ctx, Some("vega".into()));
    tour.press("View sessions");
    assert!(tour.window.lists_sessions());
    assert_eq!(tour.window.agents.which, Which::Paired("vega".into()));
    tour.picture("start-far-sessions");
}
