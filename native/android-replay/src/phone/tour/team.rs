//! The made-up Geni session of the design, and steps through its phone pages.
use super::{Tour, sample::HERE, sample::Work};
use crate::phone::{Operation, Update};
use anyhow::Result;
use eframe::egui::{
    Event,
    accesskit::{Action, ActionRequest},
};
use serde_json::{Value, json};
use std::time::Duration;
use togle_session::{DeviceGeniRequest, DeviceGeniResult};

/// The session of the made-up computer that leads others.
pub const LEAD: u64 = 14;
const SECOND: u64 = 15;

/// The command that its agent waits with.
pub fn command() -> Value {
    json!({
        "id": "6", "kind": "command", "command": "git log --oneline -5",
        "folder": "D:/Projects/northstar", "approval": "a".repeat(43),
    })
}

fn agent(session: u64, title: &str, project: &str, provider: &str) -> Value {
    json!({
        "key": {"session": session}, "title": title, "provider": provider,
        "account": "Work", "computer": "Studio PC", "project": project, "status": "ready",
    })
}

fn lead() -> Value {
    json!({
        "session": LEAD, "name": "Friday release", "purpose": "Ship the release on Friday.",
        "revision": 3, "paused": false, "provider": "codex", "account": "Work",
        "status": "ready", "members": [{"session": 11}, {"session": 12}],
    })
}

/// Another one, which has one agent of the first as well.
fn second() -> Value {
    json!({
        "session": SECOND, "name": "Export audit", "purpose": "Check every export.",
        "revision": 1, "paused": false, "provider": "claude", "account": "Work",
        "status": "ready", "members": [{"session": 11}],
    })
}

fn view(session: u64) -> Value {
    if session == SECOND {
        return json!({
            "lead": second(), "computer": "Studio PC", "project": "storefront",
            "members": [{"agent": agent(11, "Storefront", "storefront", "codex")}],
            "turns": [], "writes": true,
        });
    }
    json!({
        "lead": lead(), "computer": "Studio PC", "project": "northstar",
        "members": [
            {"agent": agent(11, "Storefront", "storefront", "codex")},
            {"agent": agent(12, "Welcome screen", "web", "claude")},
        ],
        "turns": [], "writes": true,
    })
}

pub fn answer(work: &mut Work, operation: Operation) -> Result<Result<Update>, Box<Operation>> {
    let Operation::Geni(host, DeviceGeniRequest::Team { scope, request }) = operation else {
        return Err(Box::new(operation));
    };
    if !work.team || host != HERE {
        return Err(Box::new(Operation::Geni(
            host,
            DeviceGeniRequest::Team { scope, request },
        )));
    }
    let asked = serde_json::to_value(&request).unwrap_or_default();
    let said = match asked["op"].as_str() {
        Some("list") => {
            let mut leads = vec![lead()];
            leads.extend(work.second_team.then(second));
            json!({"result": "leads", "leads": leads, "writes": true})
        }
        Some("open") => {
            let session = asked["lead"].as_u64().unwrap_or_default();
            json!({"result": "open", "view": view(session)})
        }
        Some("places") => json!({
            "result": "places", "computer": "Studio PC", "shared": "northstar",
            "folders": ["", "storefront", "web"],
            "profiles": [{"provider": "codex", "id": "work", "name": "Work"}],
        }),
        Some("choices") => json!({"result": "choices", "agents": [
            agent(11, "Storefront", "storefront", "codex"),
            agent(12, "Welcome screen", "web", "claude"),
        ]}),
        Some("create" | "save") => json!({"result": "saved", "lead": LEAD}),
        _ => json!({"result": "done"}),
    };
    let request = DeviceGeniRequest::Team { scope, request };
    Ok(serde_json::from_value(said)
        .map(|data| {
            let result = DeviceGeniResult::Team {
                data: Box::new(data),
            };
            Update::Geni(host, request, result)
        })
        .map_err(Into::into))
}

/// Presses the control with this name that lies in front.
pub(super) fn press_last(tour: &mut Tour, name: &str) {
    let offers = tour
        .nodes
        .iter()
        .filter(|(_, node)| node.supports_action(Action::Click) && node.label() == Some(name));
    let target = offers.map(|(id, _)| *id).next_back();
    let target = target.expect("It can be pressed.");
    tour.frame(vec![Event::AccessKitActionRequest(ActionRequest {
        action: Action::Click,
        target,
        data: None,
    })]);
    tour.rest(0.4);
}

/// A Geni session in the list, its page, its settings and a new one.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_a_geni_session() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().team = true;
    tour.rest(2.);
    tour.press("Browse sessions");
    tour.rest(1.5);
    tour.see("Friday release");
    tour.picture("team-list");
    tour.press("Friday release");
    tour.see("2 linked sessions");
    tour.see("Back to list");
    tour.see("The agent needs permission for one command.");
    tour.see("Review command");
    tour.picture("team-session");
    // The whole command is there to read before it is decided.
    tour.press("Review command");
    tour.rest(1.);
    tour.see("git log --oneline -5");
    tour.picture("team-command");
    // The review of YOLO says which command it would approve at once.
    tour.press("YOLO off");
    tour.rest(0.5);
    tour.see("Enable YOLO for this session?");
    tour.see("Pending command included");
    tour.picture("team-yolo");
    tour.press("Cancel");
    tour.rest(0.5);
    tour.press("Deny");
    let decided = tour.asks("act studio-pc 14", 0, Duration::ZERO);
    assert_eq!(decided, ["act studio-pc 14 decide 6 false"]);
    tour.press("Back to Friday release");
    tour.see("Back to list");
    tour.press("2 linked sessions");
    tour.see("Welcome screen");
    tour.picture("team-linked");
    tour.press("2 linked sessions");
    // The terminal of its agent keeps the header of the session.
    tour.press("Terminal");
    tour.see("Back to list");
    tour.see("YOLO off");
    tour.picture("team-terminal");
    tour.press("Chat");
    tour.see("Ship the release on Friday.");
    // A linked session leads back to it.
    tour.press("2 linked sessions");
    tour.press("Open Welcome screen terminal");
    tour.see("Back to Friday release");
    tour.picture("team-member");
    tour.press("Back to Friday release");
    tour.see("2 linked sessions");
    tour.press("Manage Geni session");
    tour.see("Storefront");
    tour.picture("team-manage");
    tour.press("Cancel");
    tour.press("Back to list");
    tour.press("New session");
    tour.see("Start agent");
    tour.picture("new-session-kinds");
    press_last(&mut tour, "Geni");
    tour.see("Child sessions");
    tour.press("New child");
    tour.rest(0.5);
    tour.picture("team-new");
    tour.press("Create Geni session");
    tour.see("Geni session created");
    tour.picture("team-created");
    let asked = tour.asked("geni studio-pc");
    let created = asked.iter().any(|one| one.contains("\"op\":\"create\""));
    assert!(created, "{asked:#?}");
}
