//! What the made-up host says about the session tree and new work, and steps through it.
use super::super::computers::Place;
use super::sample::Work;
use serde_json::{Value, json};
use togle_native_terminal::pages::tree::search_id;

#[derive(Default)]
pub struct State {
    /// Both computers have a session of each kind, and no others.
    kinds: bool,
}

/// One session of each kind and in each state. An open task belongs to the
/// first one of each computer.
fn kinds(now: i64, name: &str, action: &Value) -> Option<Value> {
    let reply = |result: &str, data: Value| Some(json!({"result": result, "data": data}));
    let cli = |provider: &str, account: &str| {
        let id = format!("{provider}-{}", account.to_lowercase());
        json!({"cli": {"provider": provider, "id": id, "name": account}})
    };
    let program = |id: &str, name: &str| json!({"program": {"id": id, "name": name}});
    let copied = json!({"provider": "claude", "profile": "claude", "thread": "copied"});
    let kinds = [
        ("Date export", "codex", cli("codex", "Work"), "working"),
        ("Welcome screen", "claude", cli("claude", "Work"), "waiting"),
        ("Night build", "hermes", cli("hermes", "Work"), "watching"),
        (
            "Map view",
            "Antigravity CLI",
            program("term-antigravity-cli", "Antigravity CLI"),
            "new",
        ),
        ("Price list", "Grok", program("term-grok", "Grok"), "ready"),
        (
            "Image search",
            "Gemini CLI",
            program("term-gemini-cli", "Gemini CLI"),
            "failed",
        ),
        (
            "House rules",
            "My helper",
            program("term-my-helper", "My helper"),
            "idle",
        ),
        ("Old notes", "archive", json!({"acp": true}), "idle"),
        ("Local shell", "terminal", json!({}), "idle"),
        // Only its own computer shows these.
        (
            "Codex setup · Personal",
            "",
            json!({"sign_in": true}),
            "idle",
        ),
        ("First draft", "", json!({"imported": copied}), "idle"),
    ];
    let task = |id: u64, title: &str| {
        json!({
            "id": id, "version": 1, "title": title, "notes": "", "done": false,
            "updated_at": now, "sessions": [], "agents": [],
        })
    };
    match (name, action["ticket"].as_u64()) {
        ("list", _) => {
            let rows = (11..).zip(kinds).map(|(id, (title, _, more, state))| {
                let mut row = json!({
                    "id": id, "pid": id + 1000, "folder": "/fixture/agents", "label": title,
                    "updated_at": (now - 60) * 1000,
                    "agent_status": if state == "new" { "idle" } else { state },
                });
                if state == "new" {
                    row["new_turn"] = json!(4);
                }
                row["waiting"] = json!(u8::from(state == "waiting"));
                let more = more.as_object()?.clone();
                row.as_object_mut()?.extend(more);
                Some(row)
            });
            reply("sessions", rows.collect())
        }
        ("tasks", _) => {
            let mut task = task(1, "Fix dates in CSV exports");
            task["sessions"] = json!([11]);
            reply("tasks", json!([task]))
        }
        ("device_read", Some(1)) => {
            let kinds = (41..).zip(kinds).filter(|(_, one)| !one.1.is_empty());
            let rows = kinds.map(|(key, (title, agent, _, state))| {
                json!({
                    "key": key.to_string(), "agent": agent, "title": title,
                    "folder": "agents", "state": state, "waiting": state == "waiting",
                    "updated_at": (now - 60) * 1000, "can_read": agent != "terminal",
                    "can_send": true, "terminal": true, "mine": true,
                })
            });
            let rows: Vec<_> = rows.collect();
            reply(
                "paired_sessions",
                json!({
                    "sessions": rows, "can_setup": true, "can_usage": true,
                    "geni_sessions": true, "services": {"calendar": false},
                }),
            )
        }
        ("device_read", Some(3)) => {
            let mut task = task(71, "Write the release notes");
            task["agents"] = json!(["41"]);
            let report = json!({"device": "vega", "scope": "work", "tasks": [task]});
            reply("paired_project_tasks", report)
        }
        _ => None,
    }
}

/// Comes before the answers that all areas share.
pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    if work.tree.kinds
        && let Some(own) = kinds(work.now, name, action)
    {
        return Some(own);
    }
    let reply = |result: &str, data: Value| Some(json!({"result": result, "data": data}));
    let task = |id: u64, sessions: &[u64]| {
        json!({
            "id": id, "version": 2, "title": "Local shell", "notes": "", "done": false,
            "updated_at": work.now, "sessions": sessions,
        })
    };
    match name {
        "start_agent_task" => {
            let session = json!({
                "id": 14, "pid": 1014, "folder": "/fixture/experiments", "label": "Local shell",
                "updated_at": work.now * 1000, "waiting": 0, "working": true,
            });
            reply(
                "agent_started",
                json!({
                    "session": session, "title": "Local shell",
                    "task": task(9, &[14]), "problem": null,
                }),
            )
        }
        "start_project_shell" => reply(
            "started",
            json!({
                "id": 72, "pid": 1072, "folder": action["folder"], "label": "storefront",
                "updated_at": work.now * 1000,
            }),
        ),
        "link_task_session" if action["linked"] == false => {
            reply("task", task(action["task"].as_u64()?, &[]))
        }
        _ => None,
    }
}

/// A folder is pinned from the recent ones and unpinned again.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_pins_and_unpins_a_folder() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    tour.window
        .open_folders(&tour.ctx.clone(), Default::default());
    tour.see("Folders on");
    tour.press("Pin /fixture/experiments");
    tour.picture("folders-pinned");
    tour.press("Unpin experiments");
    tour.see("Folder unpinned. Open sessions keep running.");
}

/// A terminal without an agent gets a task and an agent in its folder.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_links_a_task_to_a_terminal() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    tour.window.link_task(&tour.ctx.clone(), Place::Local(13));
    tour.see("Your terminals stay open.");
    tour.picture("link-task");
    tour.press("Create and start");
    tour.see("Task started in Local shell");
    let asked = tour.host.asked("start_agent_task");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("/fixture/experiments"), "{asked:?}");
    assert!(asked[0].contains("Local shell"), "{asked:?}");
}

/// The task of an agent is unlinked, and the session stays.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_unlinks_a_task() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    tour.window
        .manage_task_link(&tour.ctx.clone(), Place::Local(11));
    tour.see("Fix dates in CSV exports");
    tour.picture("unlink-task");
    tour.press("Unlink task");
    tour.see("Task unlinked. All tabs are still open.");
    let asked = tour.host.asked("link_task_session");
    assert!(asked[0].contains("\"linked\":false"), "{asked:?}");
}

/// The Geni sessions take the panel of Ask Geni, and an agent is picked to
/// become one.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_opens_the_geni_sessions() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    tour.window.browse_leads(&tour.ctx.clone());
    tour.see("Geni sessions");
    tour.rest(1.);
    tour.picture("library-geni");
    tour.press("Convert an agent");
    tour.see("Choose an agent to coordinate the work.");
    tour.picture("library-convert");
    tour.press("Inbox");
    tour.see("Ask about Inbox");
    tour.picture("library-inbox");
    tour.press("Back to Ask Geni");
    tour.rest(0.5);
    tour.picture("library-back");
}

/// Every session has the mark of its agent, and a terminal has its symbol. The
/// states, the linked task and the choice stay beside it.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_shows_the_mark_of_each_agent() {
    let mut work = Work::new();
    work.tree.kinds = true;
    let Some(mut tour) = super::Tour::beside(work) else {
        return;
    };
    tour.size = [1440., 1000.].into();
    tour.rest(2.);
    tour.open(super::Page::Today);
    for words in [
        "Map view, Agent, Antigravity CLI, Idle, New answer",
        "Date export, Linked task, Codex",
        "Welcome screen, Agent, Claude Code",
        "Local shell, Terminal",
        "Codex setup · Personal, Terminal, Sign in",
    ] {
        tour.see(words);
    }
    tour.picture("tree-kinds");
    let ctx = tour.ctx.clone();
    for (id, name) in [(14, "tree-kinds-chosen"), (12, "tree-kinds-claude")] {
        tour.window.enter_place(&ctx, Place::Local(id));
        tour.rest(1.);
        tour.picture(name);
    }
    tour.window.browse_sessions(&ctx);
    tour.see("New session");
    tour.rest(0.5);
    tour.picture("sessions-kinds");
    // A screen with more pixels.
    ctx.set_zoom_factor(1.5);
    tour.rest(0.5);
    tour.picture("sessions-kinds-large");
}

/// CLI-08. A computer without sessions offers a first action and shows nothing
/// as running.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_starts_from_an_empty_list_of_sessions() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.host.work.lock().unwrap().bare = true;
    tour.rest(2.);
    tour.open(super::Page::Today);
    tour.see("New session");
    tour.picture("tree-no-sessions");
    assert_eq!(tour.count("Local shell"), 0, "{:#?}", tour.texts());
    tour.press("New session");
    tour.rest(1.);
    tour.picture("tree-first-session");
    assert!(tour.window.page != super::Page::Today || tour.count("Cancel") > 0);
    tour.press("Cancel");
    tour.open(super::Page::Agents);
    tour.see("Open a terminal");
    tour.see("Choose an agent or start with a plain shell.");
    tour.picture("sessions-none");
}

/// CLI-01. The two buttons beside a folder start one session each, on that
/// computer and in that folder. A terminal alone makes no task.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_starts_from_a_project_folder() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    tour.window
        .open_folders(&tour.ctx.clone(), Default::default());
    tour.see("Folders on");
    tour.press("Pin /fixture/storefront");
    let here = std::env::current_dir().unwrap();
    let name = here.file_name().unwrap().to_str().unwrap().to_owned();
    let field = togle_native_terminal::pages::tree::folders::path();
    tour.ctx.memory_mut(|memory| memory.request_focus(field));
    tour.rest(0.2);
    tour.type_in(here.to_str().unwrap());
    tour.press_only("Pin");
    tour.press("Done");
    // This folder isn't on the disk, so the dialog asks for another one.
    tour.press("New terminal in storefront on Studio PC");
    tour.see("This folder is gone. Choose another one.");
    tour.see("Project folder");
    tour.press("Cancel");
    tour.press(&format!("New terminal in {name} on Studio PC"));
    tour.see("New terminal");
    tour.see("Open terminal");
    // The folder is known, so nothing asks for one.
    assert_eq!(tour.count("Project folder"), 0, "{:#?}", tour.texts());
    tour.picture("tree-new-terminal");
    tour.press("Agent");
    tour.see("Agent profile");
    tour.see("New agent");
    tour.press("Terminal");
    tour.press("Open terminal");
    let asked = tour.host.asked("start_project_shell");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains(&name), "{asked:?}");
    // The host gives the terminal its title. Nothing names it afterwards.
    assert!(asked[0].contains(r#""title":""#), "{asked:?}");
    assert!(tour.host.asked("change_agent_groups").is_empty());
    for action in ["save_task", "start_agent_task", "launch_profile"] {
        assert!(tour.host.asked(action).is_empty(), "{action}");
    }
    tour.rest(1.);
    tour.press(&format!("New agent in {name} on Studio PC"));
    tour.see("Start agent");
    tour.picture("tree-new-agent");
    tour.press("Start agent");
    let asked = tour.host.asked("launch_profile");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains(&name), "{asked:?}");
    assert_eq!(tour.host.asked("start_project_shell").len(), 1);
}

/// CLI-10. The task of a working agent can't be unlinked.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_keeps_the_task_of_a_working_agent() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.host.work.lock().unwrap().answered = true;
    tour.rest(2.);
    tour.window
        .manage_task_link(&tour.ctx.clone(), Place::Local(12));
    tour.see("Review the welcome screen");
    tour.see("Finish or stop the current work in Tasks before unlinking.");
    tour.picture("unlink-working");
    assert!(!tour.offers("Unlink task"), "{:#?}", tour.texts());
    tour.press("Cancel");
    assert!(tour.host.asked("link_task_session").is_empty());
}

/// CLI-11. The list of sessions finds nothing, says so and shows everything
/// again.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_recovers_from_a_search_without_matches() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    tour.window.browse_sessions(&tour.ctx.clone());
    tour.see("Release checks");
    tour.press("Waiting");
    tour.see("Welcome screen");
    assert_eq!(tour.count("Release checks"), 0, "{:#?}", tour.texts());
    tour.picture("sessions-waiting");
    tour.ctx
        .memory_mut(|memory| memory.request_focus(search_id()));
    tour.rest(0.3);
    tour.type_in("Release checks");
    tour.press("Clear session filters");
    tour.see("Release checks");
    tour.see("Welcome screen");
    tour.picture("sessions-cleared");
}
