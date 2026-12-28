//! What the made-up host says about tasks, their agents and schedules, and
//! steps through the Tasks page: read a conversation, answer, reply, mark as
//! done, add, look for something, schedule and run.
use super::{
    Page, Tour,
    sample::{Work, reply},
};
use eframe::egui::{
    Event, Key, Modifiers,
    accesskit::{Action::Click, Role},
    pos2, vec2,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// What the window changed on this host, for the Tasks page.
#[derive(Default)]
pub struct Changes {
    tasks: Option<Vec<Value>>,
    pub(super) jobs: Option<Value>,
    talks: BTreeMap<u64, Talk>,
    /// What someone sent to the paired computer.
    paired: Vec<String>,
    /// How many sessions someone started. Each one is a session of its own.
    started: u64,
    /// The host turns every new start down with these words.
    pub(super) refuses_start: Option<&'static str>,
    /// The host does not answer a new start while this is set.
    pub(super) holds_start: bool,
    /// The list does not have the session that the next start makes.
    pub(super) loses_start: bool,
    /// The first started session runs in a new process now.
    pub(super) restarted: bool,
    /// The checks whose account agent someone opened.
    agents: BTreeSet<u64>,
    /// Their saved conversations can't open until someone starts again.
    pub(super) agents_gone: bool,
    /// Togle keeps no conversation of any check.
    pub(super) no_conversation: bool,
    /// More agents are open, of both accounts, and work on no task.
    free: bool,
    /// The sessions whose work someone stopped.
    stopped: BTreeSet<u64>,
    /// The paired computer lets this one read, and nothing else.
    reads_only: bool,
    /// Someone took the suggested task.
    accepted: bool,
    /// What the agent of the Inbox suggests.
    letter: Letter,
    /// The agent of the first task writes with formats, and someone sent it
    /// two pictures.
    formats: bool,
    /// The turn of the first agent is over, and a command of it still runs.
    left: bool,
    /// The sessions that someone archived.
    archived: BTreeSet<u64>,
    /// How often someone changed the groups.
    groups: u64,
}

/// Replies with formats: one line, one that wraps, and a list with code.
const FORMATS: [&str; 3] = [
    "**Three** checks are running for the export.",
    "The export now uses the **time zone of the report**, and `dates.rs` has a test for each city. \
     Two of the older reports still have the wrong day in their first row, so open them again before \
     you send the file to the customer.",
    "Next steps:\n\n1. Open the **export** page\n2. Compare the days\n\n```rust\nlet day = report.zone.day(row.time);\n```",
];

#[derive(Default, PartialEq)]
enum Letter {
    #[default]
    None,
    Suggested,
    Accepted,
}

/// The task that someone makes of the letter.
const FROM_LETTER: u64 = 92;

#[derive(Default)]
struct Talk {
    draft: String,
    version: u64,
    /// What someone sent, and how often the window read the conversation
    /// since then. The agent takes a moment to write it into its record.
    sent: Vec<(String, u32)>,
}

/// The first session that the window starts, such as for a task.
const STARTED: u64 = 71;

/// The session that a start makes after so many others.
fn started(now: i64, earlier: u64) -> Value {
    let id = STARTED + earlier;
    let label = match earlier {
        0 => "Checkout form".to_owned(),
        _ => format!("Later start {earlier}"),
    };
    json!({
        "id": id, "pid": id + 1000, "folder": "/fixture/storefront", "label": label,
        "cli": {"provider": "codex", "id": "codex-work", "name": "Work"},
        "updated_at": now * 1000, "waiting": 0, "working": false,
    })
}

/// The account agent of a check has this number and the check's own.
pub(super) const AGENT: u64 = 300;

/// No list of sessions has it.
fn agent(now: i64, job: u64) -> Value {
    let id = AGENT + job;
    json!({"job": job, "session": {
        "id": id, "pid": id + 1000, "folder": "/fixture/reading", "label": "Work",
        "cli": {"provider": "codex", "id": "codex-work", "name": "Work"},
        "updated_at": now * 1000, "waiting": 0, "working": false,
        "account_agent": true, "background_job": job,
    }})
}

/// The first agent that is open and works on no task.
const FREE: u64 = 81;

fn free(now: i64, id: u64, title: &str, [provider, name]: [&str; 2]) -> Value {
    json!({
        "id": id, "pid": id + 1000, "folder": "/fixture/storefront", "label": title,
        "cli": {
            "provider": provider, "id": format!("{provider}-{}", name.to_lowercase()), "name": name,
        },
        "updated_at": (now - 300) * 1000, "waiting": 0, "working": false,
    })
}

/// The agent has a message in its record after so many reads.
const RECORDED: u32 = 6;

fn ok() -> Option<Value> {
    Some(json!({"result": "ok"}))
}

fn number(action: &Value, key: &str) -> u64 {
    action[key].as_u64().unwrap_or_default()
}

/// The words that someone sent to a session, once its agent has them.
fn recorded(work: &Work, session: u64) -> usize {
    let talk = work.changes.talks.get(&session);
    let sent = talk.map_or(&[][..], |talk| &talk.sent);
    sent.iter().filter(|(_, reads)| *reads >= RECORDED).count()
}

fn tasks(work: &mut Work) -> &mut Vec<Value> {
    if work.changes.tasks.is_none() {
        let tasks = work.tasks().as_array().cloned();
        work.changes.tasks = tasks;
    }
    work.changes.tasks.get_or_insert_default()
}

fn jobs(work: &mut Work) -> &mut Value {
    if work.changes.jobs.is_none() {
        work.changes.jobs = Some(work.jobs());
    }
    work.changes.jobs.get_or_insert_default()
}

fn job(work: &mut Work, id: u64) -> Option<&mut Value> {
    let mut rows = jobs(work)["jobs"].as_array_mut()?.iter_mut();
    rows.find(|job| job["id"] == id)
}

/// Comes before the answers that all areas share.
pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    // The walks through meetings have suggestions and tasks of their own.
    let own = matches!(
        name,
        "tasks" | "task_suggestions" | "resolve_task_suggestion"
    );
    if own && work.calendar.full {
        return None;
    }
    let now = work.now;
    match name {
        "tasks" => reply("tasks", json!(tasks(work))),
        "save_task" => {
            let id = action["id"].as_u64();
            let rows = tasks(work);
            if id.is_none() {
                let id = rows.len() as u64 + 1;
                rows.push(json!({"id": id, "version": 0, "sessions": []}));
            }
            let id = id.unwrap_or(rows.len() as u64);
            let row = rows.iter_mut().find(|row| row["id"] == id)?;
            for key in ["title", "notes", "done"] {
                row[key] = action[key].clone();
            }
            row["version"] = json!(number(row, "version") + 1);
            row["updated_at"] = json!(now);
            reply("task", row.clone())
        }
        "remove_task" => {
            let id = number(action, "id");
            tasks(work).retain(|row| row["id"] != id);
            ok()
        }
        "list" => {
            let mut rows = work.sessions();
            for row in rows.as_array_mut()? {
                let id = number(row, "id");
                if recorded(work, id) > 0 {
                    row["working"] = json!(true);
                }
                if work.changes.stopped.contains(&id) {
                    row["working"] = json!(false);
                }
                if work.changes.left && id == 11 {
                    row["agent_status"] = json!("watching");
                    row["commands_running"] = json!(true);
                }
            }
            for earlier in 0..work.changes.started {
                let mut row = started(now, earlier);
                if work.changes.restarted && earlier == 0 {
                    row["pid"] = json!(2000 + STARTED);
                }
                rows.as_array_mut()?.push(row);
            }
            if work.changes.free {
                rows.as_array_mut()?.extend([
                    free(now, FREE, "Checkout review", ["claude", "Work"]),
                    free(now, FREE + 1, "Trip notes", ["codex", "Personal"]),
                ]);
            }
            reply("sessions", rows)
        }
        "codex_chat" => {
            let session = number(action, "session");
            let mut chat = work.chat(session);
            if session == 11 {
                chat["messages"] = json!([
                    {"id": "1", "user": true, "text": "Use the customer’s local date in exported reports."},
                    {"id": "2", "user": false, "text": "I found the wrong time zone in the export. Should I change old reports too?"},
                    {"id": "3", "user": true, "text": "No, only new ones."},
                    {"id": "4", "user": false, "text": "The fix is ready for review."},
                ]);
            }
            if session == 11 && work.changes.formats {
                let [one, two, three] = FORMATS;
                chat["messages"] = json!([
                    {"id": "1", "user": true, "text": "Start the checks."},
                    {"id": "2", "user": false, "text": one},
                    {"id": "3", "user": true, "text": "Use `main` **only**"},
                    {"id": "4", "user": false, "text": two},
                    {"id": "5", "user": true, "text": "", "images": [
                        {"id": 1, "name": "tokyo.png"}, {"id": 2, "name": "paris.png"},
                    ]},
                    {"id": "6", "user": false, "text": three},
                ]);
            }
            chat["queue"] = json!({"accepts": true});
            // An answered question leaves the agent at work.
            let answered = chat["pending"].as_array().is_some_and(Vec::is_empty);
            if session == 12 && answered {
                chat["working"] = json!(true);
                chat["can_interrupt"] = json!(true);
            }
            let talk = work.changes.talks.entry(session).or_default();
            chat["draft"] = json!({"text": talk.draft, "version": talk.version});
            for (index, (text, reads)) in talk.sent.iter_mut().enumerate() {
                *reads += 1;
                if *reads < RECORDED {
                    continue;
                }
                let row = json!({"id": format!("sent {index}"), "user": true, "text": text});
                chat["messages"].as_array_mut()?.push(row);
                chat["working"] = json!(true);
                chat["can_interrupt"] = json!(true);
            }
            if work.changes.stopped.contains(&session) {
                chat["working"] = json!(false);
                chat["can_interrupt"] = json!(false);
            }
            reply("chat", chat)
        }
        "codex_draft" => {
            let talk = work.changes.talks.entry(number(action, "session"));
            let talk = talk.or_default();
            talk.draft = action["text"].as_str()?.to_owned();
            talk.version += 1;
            reply(
                "draft",
                json!({"text": talk.draft, "version": talk.version}),
            )
        }
        "codex_send" => {
            let talk = work.changes.talks.entry(number(action, "session"));
            let talk = talk.or_default();
            let text = action["text"].as_str()?.to_owned();
            talk.sent.push((text, 0));
            talk.draft.clear();
            talk.version += 1;
            Some(json!({"result": "queued"}))
        }
        "control_turn" => {
            work.changes.stopped.insert(number(action, "session"));
            ok()
        }
        "agent_groups" | "change_agent_groups" => {
            let change = &action["change"];
            let Changes {
                archived, groups, ..
            } = &mut work.changes;
            if change["kind"] == "archive" {
                let session = number(change, "session");
                *groups += 1;
                if change["archived"] == true {
                    archived.insert(session);
                } else {
                    archived.remove(&session);
                }
            }
            reply(
                "agent_groups",
                json!({"version": 1 + *groups, "archived": archived}),
            )
        }
        "launch_profile" => {
            if let Some(words) = work.changes.refuses_start {
                return reply("error", json!(words));
            }
            let row = started(now, work.changes.started);
            if !work.changes.loses_start {
                work.changes.started += 1;
            }
            reply("started", row)
        }
        "open_account_agent" => {
            if let Some(words) = work.changes.refuses_start {
                return reply("error", json!(words));
            }
            let job = number(action, "job");
            let without = |state: &str, words: &str| {
                reply("account_agent", json!({"state": state, "words": words}))
            };
            if work.changes.no_conversation {
                return without(
                    "no_conversation",
                    "There is no conversation to open for this check. Details shows what it said and how it ended.",
                );
            }
            if work.changes.agents_gone && action["again"] != true {
                return without(
                    "gone",
                    "Togle can’t open the saved conversation of this account agent again. Details still shows what each check said.",
                );
            }
            work.changes.agents_gone = false;
            work.changes.agents.insert(job);
            reply(
                "account_agent",
                json!({"state": "open", "row": agent(now, job)}),
            )
        }
        "account_agents" => {
            let rows = work.changes.agents.iter().map(|&job| agent(now, job));
            reply("account_agents", json!(rows.collect::<Vec<_>>()))
        }
        "link_task_session" if action["linked"] == true => {
            let rows = tasks(work);
            let row = rows.iter_mut().find(|row| row["id"] == action["task"])?;
            row["sessions"] = json!([action["session"]]);
            row["version"] = json!(number(row, "version") + 1);
            reply("task", row.clone())
        }
        "add_run_task" => {
            let run = action["run"].as_u64()?;
            let row = json!({
                "id": 80, "version": 1, "title": "Follow up on release changes",
                "notes": "", "done": false, "updated_at": now, "sessions": [],
            });
            tasks(work).push(row.clone());
            jobs(work)["run_tasks"][run.to_string()] = json!(80);
            reply("task", row)
        }
        "task_suggestions" if work.changes.accepted => reply("task_suggestions", json!([])),
        "task_suggestions" => reply(
            "task_suggestions",
            json!([{
                "id": 91, "meeting": 7, "meeting_title": "Design review",
                "text": "Send Sofia the new headline",
            }]),
        ),
        "resolve_task_suggestion" => {
            let row = json!({
                "id": 91, "version": 1, "title": "Send Sofia the new headline",
                "notes": "Meeting follow-up: Design review",
                "done": false, "updated_at": now, "sessions": [],
            });
            work.changes.accepted = true;
            tasks(work).push(row.clone());
            reply("task_suggestion_resolved", json!({"task": row}))
        }
        "letter_suggestions" if work.changes.letter == Letter::Suggested => {
            let title = "Can we ship on Friday?";
            reply(
                "letter_suggestions",
                json!([{
                    "id": "step", "text": "Send Maya a release update", "letter": title,
                    "sender": "Maya Chen", "due": "3 PM", "service": "email", "account": "work",
                    "thread": format!("21-{title}"),
                    "update": {
                        "job": 21, "checked_at": now - 900, "published_run": 210, "index": 0,
                        "version": 1,
                    },
                }]),
            )
        }
        "resolve_letter_suggestion" => {
            let row = json!({
                "id": FROM_LETTER, "version": 1, "title": "Send Maya a release update",
                "notes": "Inbox follow-up: Can we ship on Friday?",
                "done": false, "updated_at": now, "sessions": [],
            });
            work.changes.letter = Letter::Accepted;
            tasks(work).push(row.clone());
            reply("task_suggestion_resolved", json!({"task": row}))
        }
        "service_reports" if work.changes.letter == Letter::Accepted && action["job"] == 21 => {
            let mut reports = work.reports(21);
            reports[0]["rows"]["items"][0]["task"] = json!(FROM_LETTER);
            reply("service_reports", reports)
        }
        "scheduled_jobs" => reply("scheduled_jobs", jobs(work).clone()),
        "connect_service" => {
            let service = action["service"].as_str()?.to_owned();
            let mut name = service.clone();
            name[..1].make_ascii_uppercase();
            let account = match action["profile"].as_str()?.ends_with("personal") {
                true => "Personal",
                false => "Work",
            };
            let rows = jobs(work)["jobs"].as_array_mut()?;
            let id = 60 + rows.len() as u64;
            let run = json!({
                "id": id * 10, "at": now, "state": "finished", "session": null, "notice": null,
            });
            rows.push(json!({
                "id": id, "version": 1, "enabled": action["recurring"], "next_at": null,
                "schedule": {
                    "title": format!("{name} · {account}"), "instructions": "",
                    "profile": action["profile"], "folder": action["folder"],
                    "first_day": "2026-09-15", "time": "08:00", "timezone": "Europe/Berlin",
                    "repeat": "every30_minutes", "service": service,
                },
                "latest": run.clone(),
            }));
            // What was read once has no schedule.
            if action["recurring"] == false {
                jobs(work)["ended"].as_array_mut()?.push(json!(id));
            }
            reply("service_connected", json!({"job": id, "run": run}))
        }
        "save_scheduled_job" if action["id"].is_u64() => {
            let row = job(work, number(action, "id"))?;
            row["schedule"] = action["schedule"].clone();
            row["version"] = json!(number(row, "version") + 1);
            reply("scheduled_job", row.clone())
        }
        "save_scheduled_job" => {
            let rows = jobs(work)["jobs"].as_array_mut()?;
            let row = json!({
                "id": 40, "version": 1, "enabled": true, "next_at": now + 7200,
                "schedule": action["schedule"], "latest": null,
            });
            rows.push(row.clone());
            reply("scheduled_job", row)
        }
        "set_schedule_enabled" => {
            let row = job(work, number(action, "id"))?;
            row["enabled"] = action["enabled"].clone();
            row["version"] = json!(number(row, "version") + 1);
            reply("scheduled_job", row.clone())
        }
        "run_scheduled_job" => {
            let run = json!({
                "id": 900, "at": now, "state": "working", "session": 13, "notice": null,
            });
            job(work, number(action, "id"))?["latest"] = run.clone();
            reply("job_run", run)
        }
        "end_checks" => {
            let id = number(action, "id");
            job(work, id)?["enabled"] = json!(false);
            jobs(work)["ended"].as_array_mut()?.push(json!(id));
            ok()
        }
        "remove_scheduled_job" => {
            let id = number(action, "id");
            jobs(work)["jobs"]
                .as_array_mut()?
                .retain(|row| row["id"] != id);
            ok()
        }
        // The conversation with an agent of the paired computer.
        "device_read" if action["ticket"] == 2 => {
            let mut messages = vec![
                json!({"user": true, "text": "Write the release notes.", "cursor": "1"}),
                json!({"user": false, "text": "The first draft covers the export fix.", "cursor": "2"}),
            ];
            let mut receipts = Vec::new();
            for (index, text) in work.changes.paired.iter().enumerate() {
                let cursor = format!("sent {index}");
                messages.push(json!({"user": true, "text": text, "cursor": cursor}));
                receipts.push(
                    json!({"id": format!("m{index}"), "state": "delivered", "cursor": cursor}),
                );
            }
            let chat = json!({
                "messages": messages, "can_send": !work.changes.reads_only, "pending": [],
                "receipts": receipts, "accepts_quotes": !work.changes.reads_only,
                "terminal": true, "state": "idle",
            });
            reply("paired_chat", chat)
        }
        "start_device_chat_action" => {
            let text = action["request"]["text"].as_str()?.to_owned();
            work.changes.paired.push(text);
            let sent = work.changes.paired.len() - 1;
            let ticket = json!({"ticket": 5, "message_id": format!("m{sent}")});
            reply("device_chat_ticket", ticket)
        }
        "device_read" if action["ticket"] == 5 => ok(),
        _ => None,
    }
}

impl Tour {
    /// The Tasks page in a window of this size.
    fn tasks(width: f32, height: f32) -> Option<Self> {
        let mut tour = Self::begin()?;
        tour.size = vec2(width, height);
        tour.rest(1.5);
        tour.open(Page::Tasks);
        Some(tour)
    }

    pub(super) fn type_in(&mut self, words: &str) {
        self.frame(vec![Event::Text(words.to_owned())]);
        self.rest(0.2);
    }

    /// How often these words show. The parts of a text that someone can
    /// select are nodes of their own.
    pub(super) fn count(&self, words: &str) -> usize {
        let nodes = self.nodes.iter().map(|(_, node)| node);
        nodes
            .filter(|node| node.role() != Role::TextRun)
            .filter_map(|node| node.label().or_else(|| node.value()))
            .filter(|text| text.contains(words))
            .count()
    }

    /// The lines that show these words, from the first to the last one.
    fn rows_of(&self, words: &str) -> Vec<String> {
        let rows = self.nodes.iter().map(|(_, node)| node);
        let mut rows: Vec<_> = rows
            .filter(|node| node.role() == Role::TextRun)
            .filter_map(|node| Some((node.bounds()?.y0, node.value()?.trim().to_owned())))
            .filter(|(_, row)| row.len() > 3 && words.contains(&**row))
            .collect();
        rows.sort_by(|one, two| one.0.total_cmp(&two.0));
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// Whether a control with this name can be pressed.
    pub(super) fn offers(&self, name: &str) -> bool {
        let mut nodes = self.nodes.iter().map(|(_, node)| node);
        nodes.any(|node| {
            let press = node.supports_action(Click);
            press && !node.is_disabled() && node.label() == Some(name)
        })
    }

    /// How wide the list of tasks is now.
    #[track_caller]
    fn list_width(&self) -> f64 {
        let mut nodes = self.nodes.iter().map(|(_, node)| node);
        let divider = nodes.find(|node| node.label() == Some("Resize task list"));
        divider.and_then(|node| node.numeric_value()).unwrap()
    }

    #[track_caller]
    fn asked(&self, action: &str, times: usize) -> Vec<String> {
        let asked = self.host.asked(action);
        assert_eq!(asked.len(), times, "{action}: {asked:?}");
        asked
    }
}

/// Someone reads what the agent of a task said, writes back and marks the
/// task as done.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_writes_to_an_agent() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.press("Fix dates in CSV exports");
    tour.see("The fix is ready for review.");
    tour.see("Should I change old reports too?");
    tour.picture("tasks-conversation");
    // The keyboard is in the reply box, because someone chose the task.
    tour.type_in("Add a test for Paris");
    tour.key(Key::Enter, Modifiers::NONE);
    let asked = tour.asked("codex_send", 1);
    assert!(asked[0].contains("Add a test for Paris"), "{asked:?}");
    // The host has not recorded it yet, and it shows already.
    assert_eq!(tour.count("Add a test for Paris"), 1, "{:#?}", tour.texts());
    assert_eq!(tour.count("Mark as done"), 0);
    tour.picture("tasks-sent");
    tour.rest(4.);
    assert_eq!(tour.count("Add a test for Paris"), 1, "{:#?}", tour.texts());
    tour.see("Stop working");
}

/// How many things wait for a person.
#[track_caller]
fn asks(tour: &Tour) -> usize {
    let texts = tour.texts();
    let mut counts = texts.iter().filter_map(|text| {
        let text = text.strip_prefix("Today, ")?;
        text.strip_suffix(" waiting for you")?.parse().ok()
    });
    counts.next().unwrap_or_else(|| panic!("{texts:#?}"))
}

/// A session whose turn is over waits for the command that it started. Its
/// task, its row and its header say so, and nothing asks a person for input.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_waits_for_a_command_that_still_runs() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    // What a page says, apart from the filter with the same name.
    let says = |tour: &Tour, words: &str| {
        tour.nodes.iter().any(|(_, node)| {
            let text = node.label().or_else(|| node.value());
            !node.supports_action(Click) && text == Some(words)
        })
    };
    tour.press("Fix dates in CSV exports");
    tour.see("The fix is ready for review.");
    tour.see("Storefront, Linked task, Codex, Work, Idle");
    assert!(!says(&tour, "Waiting"), "{:#?}", tour.texts());
    let before = asks(&tour);
    tour.host.work.lock().unwrap().changes.left = true;
    tour.until("the task waits", |tour| says(tour, "Waiting"));
    tour.see("Storefront, Linked task, Codex, Work, Waiting");
    tour.rest(1.);
    // Its result counts again once the command ended.
    assert_eq!(asks(&tour), before - 1);
    // The turn is over, so someone can close the task.
    assert!(tour.offers("Mark as done"), "{:#?}", tour.texts());
    assert!(!tour.offers("Stop working"), "{:#?}", tour.texts());
    tour.picture("tasks-waiting-command");
    tour.session("Storefront, Linked task");
    tour.until("the session waits", |tour| {
        says(tour, "Waiting") && tour.offers("End the running command")
    });
    tour.picture("session-waiting-command");
    tour.press("Working");
    assert_eq!(
        tour.count("Storefront, Linked task"),
        0,
        "{:#?}",
        tour.texts()
    );
    tour.press("Waiting");
    tour.see("Storefront, Linked task");
    tour.picture("sessions-waiting-command");
    tour.host.work.lock().unwrap().changes.left = false;
    tour.until("the command ended", |tour| {
        !says(tour, "Waiting") && !tour.offers("End the running command")
    });
    tour.until("the result counts again", |tour| asks(tour) == before);
}

/// Someone archives a session whose result waits for them. Today stops asking
/// for it, and its task stays in the list.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_today_leaves_out_archived_sessions() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    let result = "Fix dates in CSV exports";
    tour.press("Today");
    tour.see("Needs your attention");
    tour.see(result);
    let before = asks(&tour);
    tour.picture("today-before-archive");
    tour.session("Storefront, Linked task");
    tour.press("Manage session");
    tour.press("Archive session");
    tour.until("nobody has to look at it", |tour| asks(tour) == before - 1);
    tour.press("Today");
    tour.see("Needs your attention");
    assert_eq!(tour.count(result), 0, "{:#?}", tour.texts());
    tour.see("Review the welcome screen");
    tour.picture("today-after-archive");
    // The task stays in its list, and it has nothing to review.
    tour.press("Tasks");
    tour.see(result);
    assert_eq!(tour.count("Ready for review"), 0, "{:#?}", tour.texts());
    tour.picture("tasks-after-archive");
}

/// The question of an agent stands in the conversation with its answers.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_answers_a_question() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.press("Review the welcome screen");
    tour.see("Should I focus on first-time visitors");
    tour.see("Needs input");
    tour.picture("tasks-question");
    tour.press("First-time visitors");
    let asked = tour.asked("codex_answer", 1);
    assert!(asked[0].contains("First-time visitors"), "{asked:?}");
    tour.rest(1.5);
    tour.asked("codex_answer", 1);
    assert_eq!(tour.count("First-time visitors"), 1, "{:#?}", tour.texts());
    tour.see("Working");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_marks_one_as_done_and_takes_it_back() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.press("Check the checkout form");
    tour.see("Review the checkout form on a small screen");
    tour.see("Reply to task");
    tour.see("Add agent");
    tour.press("Mark as done");
    let asked = tour.asked("save_task", 1);
    assert!(asked[0].contains(r#""done":true"#), "{asked:?}");
    tour.see("Marked as done");
    tour.press("Undo");
    let asked = tour.asked("save_task", 2);
    assert!(asked[1].contains(r#""done":false"#), "{asked:?}");
    tour.press("Mark as done");
    tour.asked("save_task", 3);
    tour.picture("tasks-done");
    // The button turned once and stays.
    for _ in 0..12 {
        tour.rest(0.2);
        let buttons = ["Mark as done", "Reopen task"].map(|name| tour.count(name));
        assert_eq!(buttons, [0, 1], "{:#?}", tour.texts());
    }
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_adds_and_finds_one() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.press("New task");
    tour.press("Details");
    tour.see("Start an agent now");
    tour.type_in("Order new chairs");
    tour.picture("tasks-new");
    tour.press("Create task");
    let asked = tour.asked("save_task", 1);
    assert!(asked[0].contains("Order new chairs"), "{asked:?}");
    tour.see("Order new chairs");
    tour.press("Search tasks");
    tour.type_in("chairs");
    assert_eq!(tour.count("Fix dates in CSV exports"), 0);
    assert!(tour.count("Order new chairs") > 0);
    tour.key(Key::Escape, Modifiers::NONE);
    tour.see("Fix dates in CSV exports");
    // What finds nothing says so on the page too, and offers the way back.
    tour.press("Search tasks");
    tour.type_in("zebra");
    tour.see("Try a different search or device.");
    tour.press("Clear filters");
    tour.see("Fix dates in CSV exports");
    tour.press("Filter by device");
    tour.picture("tasks-filter");
    // The computer in the menu. The sidebar has a row of the same name.
    tour.click(pos2(312., 292.));
    tour.see("Write the release notes");
    assert_eq!(tour.count("Fix dates in CSV exports"), 0);
}

/// A task of the paired computer has its conversation too.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_writes_to_a_paired_computer() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.press("Write the release notes");
    tour.see("The first draft covers the export fix.");
    tour.picture("tasks-paired");
    tour.type_in("Name the cities");
    tour.key(Key::Enter, Modifiers::NONE);
    let asked = tour.asked("start_device_chat_action", 1);
    assert!(asked[0].contains("Name the cities"), "{asked:?}");
    assert_eq!(tour.count("Name the cities"), 1, "{:#?}", tour.texts());
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_schedules_and_runs_one() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.press("Suggested");
    tour.see("Send Sofia the new headline");
    tour.picture("tasks-suggested");
    tour.press("Add to Tasks");
    let asked = tour.asked("resolve_task_suggestion", 1);
    assert!(asked[0].contains(r#""add":true"#), "{asked:?}");
    assert_eq!(tour.count("Could not update this suggestion."), 0);
    // The new to-do stands in All.
    tour.see("Added to All as a to-do");
    tour.press("Scheduled");
    tour.press("Summarize release changes");
    tour.see("Next run");
    tour.see("16:30 Europe/Berlin");
    tour.picture("tasks-scheduled");
    tour.press("Pause");
    let asked = tour.asked("set_schedule_enabled", 1);
    assert!(asked[0].contains(r#""enabled":false"#), "{asked:?}");
    tour.see("Resume");
    tour.press("Details");
    tour.press("Run now");
    tour.see("Run once now on");
    tour.press("Confirm run");
    tour.asked("run_scheduled_job", 1);
    tour.see("Run history");
    tour.see("Working");
    tour.picture("tasks-scheduled-run");
    // The box of an edit holds the sentence of the schedule.
    tour.press("Edit");
    tour.see("every weekday at 16:30");
    tour.press("Cancel");
    // What someone writes over the list is scheduled at once, and what it
    // lacks is said under the box.
    tour.click(pos2(400., 260.));
    tour.type_in("Review builds");
    tour.press("Schedule task");
    tour.see("When should I do that?");
    tour.asked("save_scheduled_job", 0);
    tour.type_in(" daily at 9 AM");
    tour.press("Schedule task");
    let asked = tour.asked("save_scheduled_job", 1);
    assert!(asked[0].contains(r#""repeat":"daily""#), "{asked:?}");
    assert!(asked[0].contains(r#""title":"Review builds""#), "{asked:?}");
    tour.see("Scheduled with Geni");
    tour.picture("tasks-scheduled-new");
    assert_eq!(tour.count("Could not"), 0, "{:#?}", tour.texts());
}

/// Manage Tasks answers beside the page, turns with the tabs and leaves every
/// task as it was.
/// Remove agent on Scheduled ends the checks of a source. Check status still
/// has its last report and starts the checks again.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_ends_the_checks_of_a_source() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.press("Scheduled");
    tour.press("Work Email checks");
    tour.see("Last update");
    tour.picture("tasks-source");
    tour.press("Remove agent");
    tour.see("Remove this background agent?");
    tour.see("This ends only these Email checks for Work.");
    tour.rest(0.5);
    tour.picture("tasks-source-review");
    tour.press("Cancel");
    tour.asked("end_checks", 0);
    tour.press("Remove agent");
    tour.press("Confirm removal");
    let ended = tour.asked("end_checks", 1);
    tour.rest(1.5);
    assert!(ended[0].contains("\"id\":21"), "{ended:?}");
    tour.asked("remove_scheduled_job", 0);
    let listed = tour.texts();
    let listed = |words: &str| listed.iter().any(|text| text.starts_with(words));
    assert!(!listed("Work Email checks") && listed("Work Slack checks"));

    // The list can show one computer. The choice stays on the other tabs.
    tour.press("Filter by device: All devices");
    tour.picture("tasks-scheduled-devices");
    // The sidebar has its name too.
    tour.click(pos2(312., 292.));
    tour.see("Filter by device: VEGA");
    assert!(
        !tour
            .texts()
            .iter()
            .any(|text| text.starts_with("Work Slack"))
    );
    tour.press("Suggested");
    tour.see("No matching suggestions");
    tour.press("Clear filters");
    tour.press("Scheduled");

    // The page of another source opens its own status and stays.
    tour.press("Work Slack checks");
    tour.press("Check status");
    assert!(tour.window.page == Page::Tasks);
    tour.see("All Inbox sources");
    tour.picture("tasks-source-status");
    tour.press("All Inbox sources");
    tour.press("Work · Studio PC Email check status");
    tour.see("Not scheduled");
    tour.see("Check now and schedule");
    tour.picture("tasks-source-ended");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_manages_without_changing_anything() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.press("Manage Tasks");
    tour.see("open task");
    tour.press("What needs me?");
    tour.see("Tasks that need input or review come first.");
    tour.picture("tasks-manage");
    // Each tab keeps its own questions.
    tour.press("Suggested");
    tour.see("I can explain each idea and show where it came from.");
    tour.press("Review my suggestions");
    tour.see("I’ll wait for you to start them.");
    tour.press("All");
    tour.see("Tasks that need input or review come first.");
    tour.press("Clear conversation");
    tour.see("open tasks");
    // The buttons of Ask Geni are here as well.
    tour.press("Decisions");
    tour.picture("tasks-manage-decisions");
    tour.press("Close");
    tour.press("Geni sessions");
    tour.see("Back to Ask Geni");
    tour.press("Back to Ask Geni");
    tour.press("Manage Tasks");
    tour.press("Back to Ask Geni");
    assert_eq!(tour.count("Manage Tasks"), 1, "{:#?}", tour.texts());
    tour.asked("save_task", 0);
    tour.asked("resolve_task_suggestion", 0);
}

/// Every tab keeps the page in its place, and a narrow window shows the list
/// or the entry.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_in_smaller_windows() {
    let Some(mut tour) = Tour::tasks(900., 700.) else {
        return;
    };
    for (name, size) in [("small", vec2(900., 700.)), ("narrow", vec2(700., 700.))] {
        tour.size = size;
        tour.rest(0.5);
        for tab in ["Suggested", "Scheduled", "All"] {
            tour.press(tab);
            tour.picture(&format!("tasks-{}-{name}", tab.to_lowercase()));
        }
    }
    tour.press("Fix dates in CSV exports");
    tour.see("The fix is ready for review.");
    assert_eq!(tour.count("Review the welcome screen"), 0);
    tour.picture("tasks-task-narrow");
    tour.press("Back to list");
    tour.see("Review the welcome screen");
    // Escape goes back as well, once nothing has the keyboard.
    tour.press("Review the welcome screen");
    tour.see("Should I focus on first-time visitors");
    tour.key(Key::Escape, Modifiers::NONE);
    tour.key(Key::Escape, Modifiers::NONE);
    tour.see("Fix dates in CSV exports");
}

/// TSK-04. Words for a task without an agent open Start task, and only the new
/// session gets them.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_starts_an_agent_for_a_to_do() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.press("Check the checkout form");
    tour.see("Reply to task");
    tour.type_in("Check it on a small screen");
    tour.key(Key::Enter, Modifiers::NONE);
    tour.see("Start task");
    tour.picture("tasks-start");
    tour.asked("launch_profile", 0);
    tour.press("New session · ");
    tour.see("Master agent profile: Codex · Work");
    tour.picture("tasks-start-new");
    tour.press("Start task");
    tour.rest(2.5);
    tour.asked("launch_profile", 1);
    let linked = tour.asked("link_task_session", 1);
    assert!(linked[0].contains(r#""session":71"#), "{linked:?}");
    let sent = tour.asked("codex_send", 1);
    assert!(sent[0].contains(r#""session":71"#), "{sent:?}");
    assert!(sent[0].contains("Check it on a small screen"), "{sent:?}");
    tour.see("Open agent");
    tour.picture("tasks-started");
}

/// TSK-04. An agent that is open takes the to-do. The list has only those of
/// the same account without a task, and no new session starts.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_gives_a_to_do_to_an_open_agent() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.host.work.lock().unwrap().changes.free = true;
    tour.rest(1.5);
    tour.press("Check the checkout form");
    tour.type_in("Check it on a small screen");
    tour.key(Key::Enter, Modifiers::NONE);
    tour.press("New session · ");
    tour.press("Terminal group");
    tour.see("Checkout review · storefront · Claude Code");
    // Both of these have a task.
    assert_eq!(tour.count("Welcome screen · storefront"), 0);
    assert_eq!(tour.count("Storefront · storefront"), 0);
    // This one belongs to the other account.
    assert_eq!(tour.count("Trip notes · storefront"), 0);
    tour.picture("tasks-start-groups");
    tour.press("Checkout review · storefront · Claude Code");
    tour.see("This running agent will work on the task.");
    tour.picture("tasks-start-open-agent");
    tour.press("Start task");
    tour.rest(1.5);
    tour.asked("launch_profile", 0);
    let linked = tour.asked("link_task_session", 1);
    assert!(linked[0].contains(r#""session":81"#), "{linked:?}");
    let sent = tour.asked("codex_send", 1);
    assert!(sent[0].contains(r#""session":81"#), "{sent:?}");
    assert!(sent[0].contains("Check it on a small screen"), "{sent:?}");
    tour.see("Open agent");
    tour.picture("tasks-started-open-agent");
}

/// TSK-06. Stop ends the work of this agent and of no other.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_stops_a_running_agent() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.press("Review the welcome screen");
    tour.press("Returning users");
    tour.press("Stop working");
    tour.rest(3.);
    let asked = tour.asked("control_turn", 1);
    assert!(asked[0].contains(r#""session":12"#), "{asked:?}");
    assert_eq!(tour.count("Stop working"), 0, "{:#?}", tour.texts());
    tour.asked("codex_answer", 1);
    tour.asked("codex_send", 0);
    // What was said stays on the task.
    tour.see("Returning users");
    tour.picture("tasks-stopped");
    tour.press("Open agent");
    assert_eq!(tour.window.page, Page::Agents);
}

/// TSK-14. A quote stays with its task until it is sent or removed.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_quotes_a_reply() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.press("Fix dates in CSV exports");
    tour.see("The fix is ready for review.");
    tour.press("Message options");
    tour.press("Quote");
    tour.see("Remove quote");
    tour.type_in("Add a test for Paris");
    tour.see("Quote excluded");
    tour.press("Review the welcome screen");
    assert_eq!(tour.count("Quote excluded"), 0);
    tour.press("Fix dates in CSV exports");
    tour.see("Quote excluded");
    tour.see("Add a test for Paris");
    tour.press("Remove quote");
    assert_eq!(tour.count("Remove quote"), 0, "{:#?}", tour.texts());
    tour.see("Add a test for Paris");
    tour.press("Message options");
    tour.press("Quote");
    tour.picture("tasks-quoted");
    tour.key(Key::Enter, Modifiers::NONE);
    let sent = tour.asked("codex_send", 1);
    assert!(sent[0].contains(r#""quote":""#), "{sent:?}");
    assert!(sent[0].contains("Add a test for Paris"), "{sent:?}");
    assert_eq!(tour.count("Remove quote"), 0, "{:#?}", tour.texts());
}

/// Every line of a reply with formats has room for its words, beside the menu
/// and in every width of the window.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_reads_a_reply_with_formats() {
    let Some(mut tour) = Tour::tasks(1536., 1016.) else {
        return;
    };
    tour.host.work.lock().unwrap().changes.formats = true;
    tour.press("Fix dates in CSV exports");
    tour.see("checks are running");
    let sizes = [
        ("wide", 1536., 1016., 60),
        ("middle", 1180., 1000., 40),
        ("small", 900., 1000., 36),
        ("narrow", 700., 1000., 36),
        ("phone", 400., 1400., 22),
        ("again", 1536., 1016., 60),
    ];
    for (name, width, height, least) in sizes {
        tour.size = vec2(width, height);
        tour.rest(0.6);
        tour.picture(&format!("tasks-formats-{name}"));
        let rows = tour.rows_of(&FORMATS[1].replace("**", "").replace('`', ""));
        let (_, full) = rows.split_last().expect("the long reply is on the page");
        assert!(!full.is_empty(), "{name}: {rows:?}");
        for row in full {
            assert!(row.chars().count() >= least, "{name}: {rows:?}");
        }
        let rows = tour.rows_of("Three checks are running for the export.");
        assert!((1..=2).contains(&rows.len()), "{name}: {rows:?}");
        assert_eq!(tour.rows_of("Use main only").len(), 1, "{name}");
    }
    // The menu of a short reply works.
    tour.press("Message options");
    tour.picture("tasks-formats-menu");
    tour.press("Quote");
    tour.see("Remove quote");
}

/// TSK-15, on a computer that may only read. A reply can be copied, and
/// nothing can be quoted or sent.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_copies_a_reply_it_may_only_read() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.host.work.lock().unwrap().changes.reads_only = true;
    tour.press("Write the release notes");
    tour.see("The first draft covers the export fix.");
    tour.press("Message options");
    assert_eq!(tour.count("Quote"), 0, "{:#?}", tour.texts());
    tour.press("Copy");
    let reply = "The first draft covers the export fix.";
    assert_eq!(tour.copied.as_deref(), Some(reply));
    tour.type_in("Name the cities");
    tour.key(Key::Enter, Modifiers::NONE);
    tour.rest(1.);
    tour.asked("start_device_chat_action", 0);
}

/// TSK-19. A report of a schedule makes one task, and pausing the schedule
/// leaves it.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_adds_a_follow_up() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    {
        let mut work = tour.host.work.lock().unwrap();
        jobs(&mut work)["follow_ups"] = json!(true);
    }
    tour.press("Scheduled");
    tour.press("Summarize release changes");
    tour.press("Add follow-up");
    tour.asked("add_run_task", 1);
    // The new task opens in All, with the way back to its schedule.
    tour.see("Follow up on release changes");
    tour.press("View schedule");
    tour.see("Next run");
    // One report makes one task.
    assert_eq!(tour.count("Add follow-up"), 0, "{:#?}", tour.texts());
    tour.press("Open task");
    tour.see("View schedule");
    tour.press("View schedule");
    tour.press("Pause");
    tour.asked("set_schedule_enabled", 1);
    tour.press("All");
    tour.see("Follow up on release changes");
    tour.picture("tasks-follow-up");
    tour.asked("add_run_task", 1);
}

/// TSK-20 on this computer. An accepted suggestion leaves Suggested, is found
/// in All and keeps where it came from.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_accepts_a_suggestion_once() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.press("Suggested");
    tour.press("Add to Tasks");
    tour.asked("resolve_task_suggestion", 1);
    tour.rest(1.);
    assert_eq!(tour.count("Add to Tasks"), 0, "{:#?}", tour.texts());
    tour.press("All");
    tour.press("Search tasks");
    tour.type_in("Sofia");
    assert_eq!(tour.count("Fix dates in CSV exports"), 0);
    tour.press("Send Sofia the new headline");
    tour.see("Meeting");
    tour.picture("tasks-source");
    tour.press("Meeting");
    assert_eq!(tour.window.page, Page::Meetings);
}

/// TSK-07. The next step of a letter becomes one task that leads back to the
/// letter. A dismissal can be taken back, and the host hears of it later.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_takes_a_step_from_a_letter() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.host.work.lock().unwrap().changes.letter = Letter::Suggested;
    tour.press("Suggested");
    tour.rest(1.2);
    tour.see("Meeting recap");
    tour.press("Send Maya a release update");
    tour.see("Why Geni suggested this");
    tour.see("from Maya Chen in Email. Due 3 PM.");
    tour.picture("tasks-suggested-letter");
    tour.press("Can we ship on Friday?");
    assert_eq!(tour.window.page, Page::Inbox);
    tour.see("Maya needs a release update before her 3 PM customer call.");
    tour.open(Page::Tasks);
    tour.press("Dismiss");
    tour.see("Suggestion dismissed");
    assert_eq!(tour.count("Send Maya a release update"), 0);
    tour.press("Undo");
    tour.see("Send Maya a release update");
    tour.asked("resolve_letter_suggestion", 0);
    tour.press("Add to Tasks");
    let asked = tour.asked("resolve_letter_suggestion", 1);
    assert!(asked[0].contains(r#""add":true"#), "{asked:?}");
    tour.see("Added to All as a to-do");
    // The letter says that it has a task once its report is read again.
    tour.rest(7.);
    tour.see("Source");
    tour.picture("tasks-source-letter");
    tour.press("Source");
    assert_eq!(tour.window.page, Page::Inbox);
    tour.see("Open task");
    tour.open(Page::Tasks);
    tour.press("Suggested");
    assert_eq!(tour.count("Send Maya a release update"), 0);
    tour.see("Send Sofia the new headline");
}

/// The task that a plan made leads to the plan. Once the plan is stopped, the
/// bar opens the agent and the plan keeps a link of its own.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_leads_to_the_plan_of_one() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    let step = |task: Value| {
        json!({
            "provider": "codex", "profile": "codex-work",
            "instruction": "Fix the dates in the export.", "task": task,
        })
    };
    let now = tour.host.work.lock().unwrap().now;
    let plan = json!({
        "id": "plan-1", "title": "Fix the export", "folder": "/fixture/storefront",
        "project": "storefront", "implement": step(json!(1)), "review": step(json!(null)),
        "phase": "implement", "started": now, "changed": now,
    });
    let plan = serde_json::from_value(plan).unwrap();
    tour.host.work.lock().unwrap().plans.push(plan);
    tour.press("Fix dates in CSV exports");
    for _ in 0..80 {
        if tour.offers("Open Geni") {
            break;
        }
        tour.rest(0.2);
    }
    assert!(!tour.offers("View plan"), "{:#?}", tour.texts());
    // TSK-05: while the plan runs, the plan says when its task is done.
    tour.see(togle_session::plans::KEEPS);
    assert!(!tour.offers("Mark as done"), "{:#?}", tour.texts());
    tour.see("Open terminal");
    tour.press("Open Geni");
    tour.see("Goal progress");
    tour.see("Fix the export");
    tour.picture("tasks-plan");
    tour.key(Key::Escape, Modifiers::NONE);
    tour.host.work.lock().unwrap().plans[0].phase = togle_session::plans::Phase::Stopped;
    tour.rest(6.);
    assert!(tour.offers("Open agent"), "{:#?}", tour.texts());
    let waits = |text: &String| text.contains(togle_session::plans::KEEPS);
    assert!(tour.offers("Mark as done") && !tour.texts().iter().any(waits));
    tour.press("View plan");
    tour.see("Goal progress");
}

/// TSK-16. A computer that stops taking replies leaves a quote and its words
/// where they are, and sends nothing by itself when it takes them again.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_keeps_a_quote_when_input_is_revoked() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    tour.press("Write the release notes");
    tour.see("The first draft covers the export fix.");
    tour.press("Message options");
    tour.press("Quote");
    tour.see("Remove quote");
    tour.type_in("Name the cities");
    tour.host.work.lock().unwrap().changes.reads_only = true;
    tour.rest(4.);
    tour.see("Name the cities");
    tour.picture("tasks-quote-revoked");
    tour.key(Key::Enter, Modifiers::NONE);
    tour.rest(1.);
    tour.asked("start_device_chat_action", 0);
    tour.press("Remove quote");
    assert_eq!(tour.count("Remove quote"), 0, "{:#?}", tour.texts());
    tour.see("Name the cities");
    tour.host.work.lock().unwrap().changes.reads_only = false;
    tour.rest(4.);
    tour.see("Name the cities");
    tour.asked("start_device_chat_action", 0);
    tour.press("Send task reply");
    let sent = tour.asked("start_device_chat_action", 1);
    assert!(sent[0].contains("Name the cities"), "{sent:?}");
}

/// TSK-21. One width for the three lists, set by the pointer and by keys.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_resizes_the_list() {
    let Some(mut tour) = Tour::tasks(1440., 900.) else {
        return;
    };
    let first = tour.list_width();
    tour.press("Resize task list");
    tour.key(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(tour.list_width(), first + 16.);
    tour.key(Key::End, Modifiers::NONE);
    let widest = tour.list_width();
    assert!(widest > first, "{widest}");
    for tab in ["Suggested", "Scheduled", "All"] {
        tour.press(tab);
        assert_eq!(tour.list_width(), widest, "{tab}");
    }
    tour.press("Resize task list");
    tour.key(Key::Home, Modifiers::NONE);
    assert_eq!(tour.list_width(), 260.);
    tour.key(Key::Enter, Modifiers::NONE);
    assert_eq!(tour.list_width(), first);
    tour.key(Key::ArrowLeft, Modifiers::NONE);
    tour.press("Manage Tasks");
    tour.picture("tasks-resized-managing");
    tour.press("Back to Ask Geni");
    assert_eq!(tour.list_width(), first - 16.);
}

/// SET-01. A task asked of Geni opens once it is created. Today then has one
/// place to write, and Geni shows the decisions without any connection.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_tasks_creates_one_from_ask_geni() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.rest(1.5);
    tour.window
        .geni
        .ask("Create a task to Check the preview".into());
    tour.see("Task name");
    tour.picture("setup-new-task");
    tour.press("Create task");
    tour.asked("save_task", 1);
    tour.rest(1.);
    assert!(tour.window.page == Page::Tasks);
    tour.see("Check the preview");
    tour.picture("setup-task-saved");

    // The open panel is the place to write, and Today has its own without it.
    let today = "Ask Geni or give your agents a goal";
    tour.open(Page::Today);
    assert_eq!(tour.count(today), 0, "{:#?}", tour.texts());
    tour.window.geni.open = false;
    tour.rest(0.8);
    assert_eq!(tour.count(today), 1, "{:#?}", tour.texts());
    tour.window.geni.ask("What needs my attention?".into());
    tour.rest(2.);
    tour.picture("setup-attention");
    tour.see("Review the welcome screen");
}
