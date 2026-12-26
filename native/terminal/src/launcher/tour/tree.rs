//! What the made-up host says about the session tree and new work, and steps through it.
use super::super::computers::Place;
use super::sample::Work;
use serde_json::{Value, json};
use togle_native_terminal::pages::tree::search_id;

/// Comes before the answers that all areas share.
pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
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
