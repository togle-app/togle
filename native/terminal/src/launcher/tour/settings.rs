//! What the made-up host says about the settings, and steps through it.
use super::{Tour, sample::Work, sample::reply};
use crate::launcher::Page;
use eframe::egui::{
    Event, Key, Modifiers, MouseWheelUnit,
    accesskit::{Action, ActionRequest, Node},
    pos2, vec2,
};
use serde_json::{Map, Value, json};

/// What this host keeps between two requests.
#[derive(Default)]
pub struct State {
    /// The devices of this computer. None leaves the ones that all areas share.
    devices: Option<Value>,
    /// The checks behind the connected tools. None leaves the shared ones.
    pub checks: Option<Vec<Value>>,
    /// The checks of which Togle keeps a conversation.
    pub account_terminals: Vec<u64>,
    /// What each check says about the linked account that it reads.
    pub source_links: serde_json::Map<String, Value>,
    /// The earlier runs of each check.
    history: Map<String, Value>,
}

impl State {
    pub fn set_devices(&mut self, devices: Value) {
        self.devices = Some(devices);
    }
}

/// A check of one tool, as the host lists it.
fn check(id: u64, service: &str, title: &str, profile: &str, now: i64) -> Value {
    json!({
        "id": id, "version": 1, "enabled": false, "next_at": null,
        "schedule": {
            "title": title, "instructions": "", "profile": profile, "folder": "/fixture",
            "first_day": "2026-09-01", "time": "08:00", "timezone": "Europe/Berlin",
            "repeat": "weekdays", "service": service,
        },
        "latest": {"id": id * 10, "at": now - 900, "state": "finished", "session": null, "notice": null},
    })
}

/// The checks of the design: Work on Codex, Personal on Claude Code.
fn connections(now: i64) -> Vec<Value> {
    let work = "codex-work";
    let own = "claude:claude-personal";
    vec![
        check(21, "email", "Email · Work", work, now),
        check(22, "slack", "Slack · Work", work, now),
        check(23, "jira", "Jira · Work", work, now),
        check(24, "calendar", "Calendar · Work", work, now),
        check(25, "email", "Email · Personal", own, now),
        check(26, "calendar", "Calendar · Personal", own, now),
    ]
}

/// A computer of its own, signed in, with no other device.
pub fn alone() -> Value {
    json!({
        "available": true, "name": "My computer", "busy": false,
        "email": "alex@northstar.example", "paired": false, "membership_saved": false,
        "notice": null, "shared_project": true,
    })
}

/// The same computer with a phone that has Geni.
pub fn group() -> Value {
    let mut status = alone();
    let mut pixel = phone("Pixel");
    for on in ["chat", "project_tasks", "geni"] {
        pixel[on] = json!(true);
    }
    status["paired"] = json!(true);
    status["membership_saved"] = json!(true);
    status["manager"] = json!({"online": true, "invite": null});
    status["phones"] = json!([pixel]);
    status["hosts"] = json!([]);
    status
}

/// A device that answered the invitation and waits for a yes.
fn review(name: &str, role: &str) -> Value {
    json!({
        "stage": "review", "device": name.to_lowercase(), "name": name, "role": role,
        "expires_at": 4_000_000_000_u64,
    })
}

/// A phone that joined. Every switch starts off.
fn phone(name: &str) -> Value {
    json!({
        "device": name.to_lowercase(), "name": name, "online": true, "chat": false,
        "terminal": false, "project_tasks": false, "task_changes": false, "geni": false,
        "inbox": false, "calendar": false, "can_start_here": false, "task_checks": false,
        "schedule_control": false, "inbox_chat": false, "brief_requests": false,
        "agent_usage": false,
    })
}

fn computer(name: &str) -> Value {
    json!({
        "device": name.to_lowercase(), "name": name, "can_start_here": false,
        "chat_access": false, "terminal_access": false, "project_tasks": false,
        "task_changes": false, "agent_usage": false,
    })
}

/// A list of the devices, when it is there. Indexing it to change it would
/// put null where it is missing.
fn list_of<'a>(devices: &'a mut Value, list: &str) -> Option<&'a mut Vec<Value>> {
    devices.get_mut(list)?.as_array_mut()
}

/// The checks, and what changes them.
fn checks(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    let jobs = work.settings.checks.as_mut()?;
    match name {
        // An agent that never reached its tool has brought nothing.
        "service_reports" => {
            let job = jobs.iter().find(|job| job["id"] == action["job"])?;
            let earlier = &work.settings.history;
            let never =
                job["latest"]["state"] == "failed" && !earlier.contains_key(&job["id"].to_string());
            never.then(|| reply("service_reports", json!([])))?
        }
        "scheduled_jobs" => reply(
            "scheduled_jobs",
            json!({
                "jobs": jobs, "history": work.settings.history,
                "agent_removal": true, "schedule_removal": true, "limits": true,
                "account_terminals": work.settings.account_terminals,
                "source_links": work.settings.source_links,
                "today": "2026-09-15", "timezone": "Europe/Berlin",
            }),
        ),
        "save_scheduled_job" => {
            let job = jobs.iter_mut().find(|job| job["id"] == action["id"])?;
            job["schedule"] = action["schedule"].clone();
            job["version"] = json!(job["version"].as_u64()? + 1);
            reply("scheduled_job", job.clone())
        }
        "run_scheduled_job" => {
            let run = json!({
                "id": 900, "at": work.now, "state": "working", "session": null, "notice": null,
            });
            let job = jobs.iter_mut().find(|job| job["id"] == action["id"])?;
            job["latest"] = run.clone();
            reply("job_run", run)
        }
        _ => None,
    }
}

/// Comes before the answers that all areas share.
pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    if let Some(reply) = checks(work, name, action) {
        return Some(reply);
    }
    let devices = work.settings.devices.as_mut()?;
    let status = |devices: &Value| reply("device_setup", devices.clone());
    match name {
        "device_setup" => {
            let mut current = devices.clone();
            current["account_devices"] = json!([]);
            status(&current)
        }
        "pairing_devices" => status(devices),
        "set_device_sharing" => {
            let id = action["device"].as_str()?;
            devices["device_sharing"][id] = action["sharing"].clone();
            devices["shared_project"] = json!(
                devices["project_sharing"]["folder"].is_string()
                    || devices["device_sharing"]
                        .as_object()?
                        .values()
                        .any(|v| v["folder"].is_string())
            );
            status(devices)
        }
        "set_project_sharing" => {
            devices["project_sharing"] = action["sharing"].clone();
            devices["shared_project"] = json!(action["sharing"]["folder"].is_string());
            devices["all_projects"] = action["sharing"]["all_projects"].clone();
            status(devices)
        }
        "create_device_group" => {
            devices["paired"] = json!(true);
            devices["membership_saved"] = json!(true);
            devices["manager"] = json!({"online": true, "invite": null});
            status(devices)
        }
        "manage_devices" => {
            let request = &action["request"];
            match request["operation"].as_str()? {
                "invite" => {
                    devices["manager"]["invite"] = json!({
                        "stage": "share", "code": "made-up-invitation-of-the-tour",
                        "expires_at": 4_000_000_000_u64,
                    });
                }
                "cancel" => devices["manager"]["invite"] = Value::Null,
                "approve" => {
                    let joiner = devices["manager"]["invite"].take();
                    let called = joiner["name"].as_str()?;
                    if devices["device_sharing"].is_object() {
                        let id = joiner["device"].as_str()?;
                        devices["device_sharing"][id] = devices["project_sharing"].clone();
                    }
                    let list = if joiner["role"] == "Phone" {
                        ("phones", phone(called))
                    } else {
                        ("hosts", computer(called))
                    };
                    let mut all = devices[list.0].as_array().cloned().unwrap_or_default();
                    all.push(list.1);
                    devices[list.0] = json!(all);
                }
                "remove" => {
                    for list in ["phones", "hosts"] {
                        if let Some(all) = list_of(devices, list) {
                            all.retain(|one| one["device"] != request["device"]);
                        }
                    }
                }
                "rename" => {
                    if request["device"].is_null() {
                        devices["name"] = request["name"].clone();
                    }
                    for list in ["phones", "hosts"] {
                        for one in list_of(devices, list).into_iter().flatten() {
                            if one["device"] == request["device"] {
                                one["name"] = request["name"].clone();
                            }
                        }
                    }
                }
                _ => return None,
            }
            status(devices)
        }
        "set_device_chat" | "set_device_terminal" | "set_device_geni" => {
            let field = name.trim_start_matches("set_device_");
            for one in list_of(devices, "phones")? {
                if one["device"] == action["device"] {
                    one[field] = action["enabled"].clone();
                }
            }
            status(devices)
        }
        "set_device_workspace" => {
            let field = match action["view"].as_str()? {
                "tasks" => "project_tasks",
                view => view,
            };
            for one in list_of(devices, "phones")? {
                if one["device"] == action["device"] {
                    one[field] = action["enabled"].clone();
                }
            }
            status(devices)
        }
        _ => None,
    }
}

const PAGES: [(&str, &str); 11] = [
    ("General", "general"),
    ("Account & plan", "account"),
    ("Connected tools", "tools"),
    ("Devices & access", "devices"),
    ("Ask Geni", "geni"),
    ("Agent profiles", "profiles"),
    ("Tasks & terminal", "terminal"),
    ("Usage & reserve", "usage"),
    ("Voice & meetings", "voice"),
    ("Keyboard shortcuts", "keys"),
    ("Updates", "updates"),
];

/// Opens the settings over Today.
fn opened() -> Option<Tour> {
    let mut tour = Tour::begin()?;
    tour.rest(1.);
    tour.open(Page::AiConnection);
    tour.see("Search settings");
    Some(tour)
}

/// Every page of the settings, beside its menu and without one.
#[test]
#[ignore = "it draws pictures"]
fn tour_settings_pages() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    {
        let mut work = tour.host.work.lock().unwrap();
        let now = work.now;
        work.settings.checks = Some(connections(now));
        work.settings.devices = Some(alone());
    }
    tour.rest(1.);
    tour.open(Page::AiConnection);
    tour.see("Search settings");
    for (title, name) in PAGES {
        tour.press(title);
        tour.picture(&format!("settings-{name}"));
        tour.scroll(4000.);
        tour.picture(&format!("settings-{name}-end"));
    }
    tour.size.x = 700.;
    tour.rest(0.5);
    for (title, name) in PAGES {
        if tour.texts().iter().any(|text| text == "All settings") {
            tour.press("All settings");
        }
        tour.press(title);
        tour.picture(&format!("settings-{name}-narrow"));
    }
    println!("not answered: {:?}", tour.host.unknown());
}

/// The dialog lies over the page that was open and gives it back.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_settings_open_and_close() {
    let Some(mut tour) = opened() else {
        return;
    };
    assert_eq!(tour.window.in_view(), Page::Today);
    tour.press("Close dialog");
    assert_eq!(tour.window.page, Page::Today);
    tour.open(Page::AiConnection);
    tour.key(Key::Escape, Modifiers::NONE);
    assert_eq!(tour.window.page, Page::Today);
    tour.open(Page::AiConnection);
    tour.click(pos2(60., 860.));
    assert_eq!(tour.window.page, Page::Today);
    tour.press("Agent usage");
    tour.see("Keep in reserve");
    assert_eq!(tour.window.page, Page::AiConnection);
}

/// The settings on the page of the devices, for a computer of its own.
fn devices_of(status: Value) -> Option<Tour> {
    let mut tour = Tour::begin()?;
    tour.host.work.lock().unwrap().settings.devices = Some(status);
    tour.rest(1.);
    tour.open(Page::AiConnection);
    tour.see("Search settings");
    tour.press("Devices & access");
    Some(tour)
}

impl Tour {
    /// Types into the field that has the keyboard.
    fn enter(&mut self, words: &str) {
        self.frame(vec![Event::Text(words.to_owned())]);
        self.rest(0.4);
    }

    /// Puts the cursor into this field.
    #[track_caller]
    fn focus(&mut self, name: &str) {
        let field = |node: &Node| node.supports_action(Action::Focus) && node.label() == Some(name);
        let target = self.nodes.iter().find(|(_, node)| field(node));
        let target = target.expect("the field").0;
        self.frame(vec![Event::AccessKitActionRequest(ActionRequest {
            action: Action::Focus,
            target,
            data: None,
        })]);
        self.rest(0.2);
    }

    /// Turns the wheel over the settings until this far down.
    pub(super) fn scroll(&mut self, down: f32) {
        self.scroll_over([826., 500.], down);
    }

    /// Turns the wheel over this place of the window.
    pub(super) fn scroll_over(&mut self, [x, y]: [f32; 2], down: f32) {
        let over = pos2(x, y);
        let wheel = Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., -down),
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(over), wheel]);
        self.rest(0.8);
    }

    /// The device that answers the invitation now.
    fn answers(&mut self, name: &str, role: &str) {
        let mut work = self.host.work.lock().unwrap();
        if let Some(devices) = &mut work.settings.devices {
            devices["manager"]["invite"] = review(name, role);
        }
        drop(work);
        self.see("Confirm this name");
    }
}

/// Changing project sharing requires a review on this computer.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_settings_devices_shares_one_folder_or_all_projects() {
    let mut status = group();
    status["shared_project"] = json!(false);
    status["project_sharing"] = json!({"folder":null, "all_projects":false});
    let Some(mut tour) = devices_of(status) else {
        return;
    };
    let dialog = crate::file_dialog::MadeUp::over(&tour.ctx);
    tour.press("One folder");
    dialog.choose(["/Users/alex/Code"]);
    tour.see("Share this folder?");
    tour.scroll(260.);
    tour.picture("settings-share-folder");
    assert!(tour.host.asked("set_project_sharing").is_empty());
    tour.press("Share folder");
    tour.see("Only /Users/alex/Code");
    tour.press("All projects");
    tour.see("Share all projects?");
    tour.scroll(120.);
    assert_eq!(dialog.asked().len(), 1);
    tour.press("Share all projects");
    tour.see("All projects. New sessions");
    tour.press("Stop sharing");
    tour.see("Stop sharing projects?");
    tour.press("Stop sharing");
    tour.see("Off. This computer stays online");
    assert_eq!(tour.host.asked("set_project_sharing").len(), 3);
}

/// Choose what a single recipient sees without applying the choice to everyone.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_settings_devices_limits_sharing_to_the_selected_phone() {
    let mut status = group();
    status["phones"] = json!([phone("Pixel")]);
    status["hosts"] = json!([computer("Studio")]);
    status["shared_project"] = json!(false);
    let off = json!({"folder": null, "all_projects": false});
    status["project_sharing"] = off.clone();
    status["device_sharing"] = json!({"pixel": off, "studio": off});
    let Some(mut tour) = devices_of(status) else {
        return;
    };
    let dialog = crate::file_dialog::MadeUp::over(&tour.ctx);
    tour.press("Pixel Online");
    tour.see("Share My computer with Pixel");
    tour.see("Off. This computer stays online");
    tour.press("One folder");
    dialog.choose(["/Users/alex/Code"]);
    tour.see("Pixel will see sessions and chats");
    assert!(tour.host.asked("set_device_sharing").is_empty());
    tour.press("Share folder");
    tour.see("Only /Users/alex/Code");
    tour.picture("settings-phone-folder");
    tour.press("All projects");
    tour.see("Changing this selection resets permissions for this device only.");
    assert_eq!(dialog.asked().len(), 1);
    tour.press("Share all projects");
    tour.see("All projects. New sessions");
    tour.press("Stop sharing");
    tour.see("Pixel will lose access");
    tour.press("Stop sharing");
    tour.see("Off. This computer stays online");
    assert!(tour.host.asked("set_project_sharing").is_empty());
    let sent = tour.host.asked("set_device_sharing");
    assert_eq!(sent.len(), 3);
    let actions: Vec<Value> = sent
        .iter()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert!(actions.iter().all(|a| a["device"] == "pixel"));
    assert_eq!(
        actions[0]["sharing"],
        json!({"folder": "/Users/alex/Code", "all_projects": false})
    );
    assert_eq!(
        actions[1]["sharing"],
        json!({"folder": "/Users/alex/Code", "all_projects": true})
    );
    assert_eq!(actions[2]["sharing"], off);
}

/// Pairs a phone by its name, as the pictures of the design do.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_settings_devices_pairs_a_phone() {
    let Some(mut tour) = devices_of(alone()) else {
        return;
    };
    tour.see("One computer");
    tour.picture("dev-one");
    tour.press("Manage");
    tour.see("Folders on My computer");
    tour.picture("dev-folders");
    tour.key(Key::Escape, Modifiers::NONE);
    tour.see("One computer");
    tour.press("Add device");
    tour.picture("dev-add");
    tour.press("Phone");
    tour.picture("dev-add-phone");
    // The invitation needs no nickname. The phone supplies its own.
    tour.press("Review pairing");
    tour.see("Pairing invitation");
    assert_eq!(tour.host.asked("create_device_group").len(), 1);
    assert!(tour.host.asked("manage_devices")[0].contains("\"invite\""));
    tour.answers("Personal phone", "Phone");
    tour.picture("dev-pair");
    tour.press("Approve phone");
    tour.see("Share My computer with Personal phone");
    let asked = tour.host.asked("manage_devices");
    assert!(asked.last().unwrap().contains("\"approve\""), "{asked:?}");
    tour.picture("dev-paired");
    tour.scroll(4000.);
    tour.see("Phone paired");
    tour.picture("dev-paired-end");
    tour.scroll(-4000.);
    tour.press("Personal phone");
    tour.see("Shared computers");
    tour.picture("dev-phone");
    tour.press("Rename");
    tour.picture("dev-rename");
    tour.press("Cancel");
    tour.scroll(4000.);
    tour.press("Recovery options");
    tour.scroll(4000.);
    tour.picture("dev-recover");
    tour.press("Done");
    tour.press("Review the removal of Personal phone");
    tour.scroll(4000.);
    tour.picture("dev-remove");
    tour.press("Remove phone");
    let asked = tour.host.asked("manage_devices");
    assert!(asked.last().unwrap().contains("\"remove\""), "{asked:?}");
    tour.scroll(4000.);
    tour.see("Phone removed");
}

/// A pasted invitation is enough, even if someone cleared the suggested name.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_settings_devices_joins_with_the_suggested_name() {
    let Some(mut tour) = devices_of(alone()) else {
        return;
    };
    tour.press("Use this computer in an existing group");
    tour.scroll(4000.);
    tour.see("Join device group");
    assert!(!tour.offers("Join device group"));
    tour.fill("Invitation", "togle://pair?made-up");
    assert!(tour.offers("Join device group"));
    tour.focus("Name for this computer");
    tour.key(Key::A, Modifiers::COMMAND);
    tour.key(Key::Backspace, Modifiers::NONE);
    tour.focus("Invitation");
    tour.picture("dev-join-ready");
    tour.press("Join device group");
    let sent = tour.host.asked("join_device_group");
    assert_eq!(sent.len(), 1);
    let action: Value = serde_json::from_str(&sent[0]).unwrap();
    assert_eq!(action["name"], "My computer");
    assert_ne!(action["replace"], true);
}

/// Discover the other computer by its own signed-in name and check it on approval.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_settings_devices_adds_a_computer() {
    let mut status = alone();
    status["account_directory"] = json!("ready");
    status["shared_project"] = json!(false);
    status["project_sharing"] = json!({"folder": null, "all_projects": false});
    status["device_sharing"] = json!({});
    status["account_devices"] = json!([
        {"name":"DESKTOP-RIVER", "phone":false},
        {"name":"River phone", "phone":true}
    ]);
    let Some(mut tour) = devices_of(status) else {
        return;
    };
    tour.press("Add device");
    tour.press("Phone");
    tour.press("Show devices");
    tour.see("River phone");
    assert!(!tour.offers("DESKTOP-RIVER"));
    tour.picture("dev-suggest-phone");
    tour.press("River phone");
    assert!(tour.host.asked("create_device_group").is_empty());
    tour.press("Computer");
    tour.focus("Device name (optional)");
    tour.enter("riv");
    tour.see("DESKTOP-RIVER");
    assert!(!tour.offers("River phone"));
    assert!(!tour.host.asked("pairing_devices").is_empty());
    tour.picture("dev-suggest");
    tour.press("DESKTOP-RIVER");
    assert!(tour.host.asked("create_device_group").is_empty());
    tour.picture("dev-add-typed");
    tour.press("Add computer");
    tour.see("Pairing invitation for DESKTOP-RIVER");
    tour.answers("DESKTOP-RIVER", "Computer");
    tour.press("Approve computer");
    tour.see("DESKTOP-RIVER Online");
    let asked = tour.host.asked("manage_devices");
    assert!(asked.last().unwrap().contains("\"approve\""), "{asked:?}");
    assert!(!asked.iter().any(|a| a.contains("\"rename\"")));
    tour.picture("dev-two");
    tour.fill("Find a device", "my comp");
    tour.picture("dev-find");
    tour.key(Key::Enter, Modifiers::NONE);
    tour.see("Managing computer");
    assert_eq!(tour.host.asked("manage_devices"), asked);
}

/// Gives all tools of one account to another agent.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_settings_tools_change_the_agent() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    {
        let mut work = tour.host.work.lock().unwrap();
        let now = work.now;
        work.settings.checks = Some(connections(now));
        work.settings.devices = Some(alone());
    }
    tour.rest(1.);
    tour.open(Page::AiConnection);
    tour.see("Search settings");
    tour.press("Connected tools");
    tour.see("Codex · My computer");
    tour.picture("tools-one");
    // The line that opens the tools of Work.
    tour.click(pos2(625., 446.));
    tour.picture("tools-open");
    tour.scroll(160.);
    tour.press("Work Calendar agent");
    tour.see("Calendar agent");
    tour.picture("tools-agent");
    tour.press("Close dialog");
    tour.scroll(-4000.);
    tour.press("Choose one agent for Work");
    tour.see("Work connections");
    tour.picture("tools-account");
    tour.press("Agent: ");
    tour.press("Claude Code · My computer");
    tour.press("Use Claude Code");
    tour.see("Work tools updated.");
    let saved = tour.host.asked("save_scheduled_job");
    assert_eq!(saved.len(), 4, "{saved:?}");
    assert!(
        saved.iter().all(|sent| sent.contains("claude:claude-work")),
        "{saved:?}"
    );
    assert_eq!(tour.host.asked("run_scheduled_job").len(), 4);
}

/// MCP-07 and MCP-08. The agent of the calendar lost its sign-in, and the one
/// of Slack never had its tool. The setup opens the CLI, and then the agent
/// looks again.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_settings_tools_repair_a_connection() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    {
        let mut work = tour.host.work.lock().unwrap();
        let now = work.now;
        let mut checks = connections(now);
        for at in [1, 3] {
            checks[at]["latest"]["state"] = json!("failed");
            checks[at]["latest"]["notice"] = json!("Check the MCP sign-in for this profile");
        }
        let earlier = json!([{
            "id": 230, "at": now - 86_400, "state": "finished", "session": null, "notice": null,
        }]);
        work.settings.history.insert("24".into(), earlier);
        work.settings.checks = Some(checks);
        work.settings.devices = Some(alone());
    }
    tour.rest(1.);
    tour.open(Page::AiConnection);
    tour.see("Search settings");
    tour.press("Connected tools");
    tour.see("Check connections");
    tour.picture("tools-broken");
    tour.press("Work Slack agent");
    tour.see("Slack MCP · Tool setup required");
    tour.see("Set up in Codex");
    tour.press("Close dialog");
    tour.press("Work Calendar agent");
    tour.see("Calendar MCP · Connection expired");
    tour.picture("tools-expired");
    tour.press("Reconnect in Codex");
    tour.see("Your other agents and sessions keep running.");
    tour.picture("tools-reconnect");
    tour.press("Open Codex setup");
    let started = tour.host.asked("launch_profile");
    assert_eq!(started.len(), 1, "{started:?}");
    assert!(started[0].contains(r#""id":"codex-work""#), "{started:?}");
    tour.rest(1.);
    tour.open(Page::AiConnection);
    tour.press("Connected tools");
    tour.press("Work Calendar agent");
    tour.see("Agent setup");
    tour.picture("tools-recheck");
    tour.press("Recheck agent tools");
    tour.see("The agent checks for new messages.");
    tour.picture("tools-rechecks");
    let asked = tour.host.asked("run_scheduled_job");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains(r#""id":24"#), "{asked:?}");
}

/// TSK-16 on this computer. Turning off the input of a phone is saved at once.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_settings_devices_takes_terminal_input_from_a_phone() {
    let mut status = alone();
    let mut pixel = phone("Pixel");
    pixel["chat"] = json!(true);
    pixel["terminal"] = json!(true);
    status["paired"] = json!(true);
    status["membership_saved"] = json!(true);
    status["manager"] = json!({"online": true, "invite": null});
    status["phones"] = json!([pixel]);
    status["hosts"] = json!([]);
    let Some(mut tour) = devices_of(status) else {
        return;
    };
    tour.press("Pixel");
    tour.press("Manage access on My computer");
    // The switches begin below the devices.
    tour.scroll(400.);
    tour.picture("settings-phone-access");
    tour.see("Allow phone terminal input");
    tour.press("Allow phone terminal input");
    let asked = tour.host.asked("set_device_terminal");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains(r#""enabled":false"#), "{asked:?}");
}

/// BND-02, BND-05 and BND-07 on this computer. A phone that reads the tasks
/// gets neither the Inbox nor the usage until each is shared, and the Inbox
/// can be taken back and shared again.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_settings_devices_shares_the_inbox_and_usage_with_a_phone() {
    let mut status = alone();
    let mut pixel = phone("Pixel");
    pixel["chat"] = json!(true);
    pixel["project_tasks"] = json!(true);
    pixel["inbox_chat"] = json!(false);
    status["paired"] = json!(true);
    status["membership_saved"] = json!(true);
    status["manager"] = json!({"online": true, "invite": null});
    status["phones"] = json!([pixel]);
    status["hosts"] = json!([]);
    let Some(mut tour) = devices_of(status) else {
        return;
    };
    tour.press("Pixel");
    tour.press("Manage access on My computer");
    tour.scroll(700.);
    tour.picture("settings-phone-sources");
    assert!(tour.host.asked("set_device_workspace").is_empty());
    for _ in 0..3 {
        tour.press("Share Inbox with phone");
        tour.rest(0.8);
    }
    tour.scroll(320.);
    tour.press("Share agent usage");
    tour.rest(0.8);
    let asked = tour.host.asked("set_device_workspace");
    let sent: Vec<_> = asked
        .iter()
        .map(|sent| {
            let sent: Value = serde_json::from_str(sent).unwrap();
            let view = sent["view"].as_str().unwrap().to_owned();
            (view, sent["enabled"].as_bool().unwrap())
        })
        .collect();
    let inbox = "inbox".to_owned();
    let wanted = [
        (inbox.clone(), true),
        (inbox.clone(), false),
        (inbox, true),
        ("agent_usage".to_owned(), true),
    ];
    assert_eq!(sent, wanted, "{asked:?}");
}

/// SET-08. The search narrows the menu to a section, and a word that matches
/// none leaves the open page as it is.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_settings_search_narrows_the_menu() {
    let Some(mut tour) = opened() else {
        return;
    };
    tour.click(pos2(400., 202.));
    tour.enter("microphone");
    tour.picture("settings-search");
    assert_eq!(tour.count("Keyboard shortcuts"), 0, "{:#?}", tour.texts());
    tour.press("Voice & meetings");
    tour.see("Voice typing");
    tour.click(pos2(400., 202.));
    tour.key(Key::A, Modifiers::COMMAND);
    tour.enter("zzzz");
    tour.picture("settings-search-empty");
    assert_eq!(tour.count("Keyboard shortcuts"), 0, "{:#?}", tour.texts());
    tour.see("Voice typing");
}

/// The voice page with a made-up microphone: a switch, a new word, the sample
/// text and the dictations that this computer kept.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_settings_voice_page() {
    use togle_session::voice::{
        Receipt, SpeechState, Vocabulary, VocabularyEdit, VoiceCommand, VoiceSettings, VoiceState,
    };
    let Some(mut tour) = opened() else {
        return;
    };
    let state = VoiceState {
        settings: VoiceSettings {
            keep_history: true,
            ..VoiceSettings::default()
        },
        vocabulary: Vocabulary::default(),
        speech: SpeechState::Asleep,
        online: None,
        editor: None,
        setup: None,
    };
    let kept = Receipt {
        id: 1,
        at: 1_800_000_000,
        heard: "the export check passed".into(),
        text: "The export check passed.".into(),
        destination: "Notepad".into(),
        entered: true,
    };
    let (voice, mut host) = crate::voice::Pretend::start(&tour.ctx, state, vec![kept]);
    tour.window.voice = Some(voice);
    tour.press("Voice & meetings");
    host.answer();
    tour.see("Speech is heard on this computer");
    tour.picture("voice-page");
    host.answer();
    tour.press("Clean up what I say");
    // The switch turns before the host has answered.
    tour.see("Keep the original words and apply saved spellings and snippets.");
    let saves =
        |command: &VoiceCommand| matches!(command, VoiceCommand::Save(new) if !new.clean_up);
    assert!(host.answer().iter().any(saves));
    tour.scroll(300.);
    tour.press("Names and terms · 0 / 100");
    tour.scroll(300.);
    tour.focus("Spelling");
    tour.enter("Northstar");
    tour.picture("voice-page-word");
    tour.press("Add term");
    let word = VoiceCommand::Edit(VocabularyEdit::Word {
        id: None,
        word: "Northstar".into(),
        heard_as: String::new(),
    });
    assert!(host.answer().contains(&word));
    tour.see("Names and terms · 1 / 100");
    tour.scroll(4000.);
    tour.press("Try sample text");
    tour.scroll(4000.);
    tour.press("Recent dictations · 1");
    tour.scroll(4000.);
    tour.picture("voice-page-end");
    tour.press("Copy the dictation");
    assert_eq!(tour.copied.as_deref(), Some("The export check passed."));
    tour.press("Clear dictations");
    host.answer();
    tour.rest(0.4);
    assert_eq!(tour.count("Recent dictations"), 0, "{:#?}", tour.texts());
}

/// BND-01 on this computer. Signing out is confirmed first and says that the
/// work here keeps running.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_settings_signs_out_after_a_second_press() {
    let Some(mut tour) = opened() else {
        return;
    };
    tour.host.work.lock().unwrap().settings.devices = Some(alone());
    tour.press("Account & plan");
    tour.see("alex@northstar.example");
    tour.press("Sign out");
    tour.see("Your sessions, schedules and history work without signing in.");
    assert!(tour.host.asked("sign_out_devices").is_empty());
    tour.press("Sign out of device group");
    tour.rest(1.);
    assert_eq!(tour.host.asked("sign_out_devices").len(), 1);
}

/// CHT-06 on this computer. A phone gets Geni and loses it again. Its terminal
/// is another switch, and Geni goes on answering here.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_settings_devices_gives_a_phone_geni() {
    let mut status = alone();
    let mut pixel = phone("Pixel");
    pixel["chat"] = json!(true);
    pixel["project_tasks"] = json!(true);
    status["paired"] = json!(true);
    status["membership_saved"] = json!(true);
    status["manager"] = json!({"online": true, "invite": null});
    status["phones"] = json!([pixel]);
    status["hosts"] = json!([]);
    let Some(mut tour) = devices_of(status) else {
        return;
    };
    tour.press("Pixel");
    tour.press("Manage access on My computer");
    tour.scroll(400.);
    tour.see("Allow Geni on phone");
    tour.picture("settings-phone-geni");
    for enabled in [true, false, true] {
        tour.press("Allow Geni on phone");
        if enabled {
            // Someone reads first what the phone gets.
            assert!(tour.count("Questions use its allowance.") > 0);
            tour.press("Allow access");
        }
        tour.rest(0.8);
        let asked = tour.host.asked("set_device_geni");
        let wanted = format!("\"enabled\":{enabled}");
        assert!(asked.last().unwrap().contains(&wanted), "{asked:?}");
    }
    assert!(tour.host.asked("set_device_terminal").is_empty());
    tour.press("Close dialog");
    tour.window.geni.open = true;
    tour.rest(1.);
    tour.window.geni.ask("What needs attention first?".into());
    tour.see("Maya needs a release update");
}
