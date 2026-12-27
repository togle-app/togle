//! What the made-up computers say about tasks and schedules, and steps through it.
use super::{
    Tour,
    sample::{FORMATS, HERE, SERVER, Work, read},
};
use crate::phone::{Operation, Update, task_feeds::Edit};
use anyhow::Result;
use eframe::egui::{Key, accesskit::Role};
use serde_json::{Value, json};
use togle_session::{
    DeviceGeniRequest, DeviceGeniResult, DeviceGeniScope, ProjectTaskAddResult,
    checks::CheckCommand,
    task_launch::{Linked, Receipt},
};

/// Marks the computers of the tour below in their log. Every other tour keeps
/// the answers that all areas share.
pub const MARK: &str = "tasks tour";

/// Comes before the answers that all areas share. It hands back what it does
/// not answer.
pub fn answer(work: &mut Work, operation: Operation) -> Result<Result<Update>, Box<Operation>> {
    if !work.asked.iter().any(|line| line == MARK) {
        return Err(Box::new(operation));
    }
    match operation {
        Operation::TaskFeed(host, ..) => Ok(feed(work, host)),
        Operation::TaskChange(host, Edit::Create(_)) => Ok(Ok(Update::TaskSaved(host, true))),
        Operation::TaskChange(host, Edit::Add(add)) => {
            let id = 101 + work.added.len() as u64;
            if let Some(source) = &add.source
                && !work.letters.makes(source, id)
            {
                let result = ProjectTaskAddResult::Denied;
                return Ok(Ok(Update::TaskAdded(host, add, result)));
            }
            let row = json!({
                "id": id, "title": add.title, "done": false, "agents": [],
                "revision": {
                    "version": 1, "links": 1, "grant": "a".repeat(32), "can_rename": true,
                },
            });
            work.added.push((host.clone(), row));
            let result = ProjectTaskAddResult::Added { id };
            Ok(Ok(Update::TaskAdded(host, add, result)))
        }
        Operation::TaskChange(host, Edit::Start { .. }) => {
            let receipt = Receipt {
                master: "tour".into(),
                task: Some(Linked::Shared(1)),
            };
            Ok(Ok(Update::TaskStarted(host, receipt)))
        }
        Operation::GeniDiscover(host) if host == HERE => {
            Ok(Ok(Update::GeniDiscovery(host, ready())))
        }
        Operation::Geni(host, request @ DeviceGeniRequest::Status) if host == HERE => {
            Ok(Ok(Update::Geni(host, request, ready())))
        }
        Operation::Geni(host, request) if host == HERE => match &request {
            DeviceGeniRequest::Checks { command, .. } => {
                let reply = delegated(work, command);
                Ok(reply.map(|reply| Update::Geni(host, request, reply)))
            }
            _ => Err(Box::new(Operation::Geni(host, request))),
        },
        operation => Err(Box::new(operation)),
    }
}

/// The tasks of one computer, with the follow-ups of the design on this one and
/// the permission to schedule on the server.
fn feed(work: &Work, host: String) -> Result<Update> {
    let sessions = work.sessions(&host)?;
    let mut tasks = work.tasks(&host);
    tasks["task_add"] = json!({"grant": "e".repeat(32)});
    let added = work.added.iter().filter(|(on, _)| *on == host);
    if let Some(rows) = tasks["tasks"].as_array_mut() {
        rows.extend(added.map(|(_, row)| row.clone()));
    }
    let mut ideas: Vec<Value> = Vec::new();
    let setup = |zone: &str| {
        json!({
            "grant": "a".repeat(32), "folder": "storefront", "timezone": zone,
            "day": "2040-01-01", "time": "09:00", "reading": false,
            "workers": [
                {"key": "b".repeat(64), "name": "Codex", "remaining": 80, "automatic": true},
            ],
        })
    };
    if host == SERVER {
        tasks["schedule_setup"] = setup("UTC");
    } else {
        if work.schedules {
            tasks["schedule_setup"] = setup("Europe/Berlin");
        }
        tasks["task_start"] = json!({
            "grant": "c".repeat(64), "folder": "storefront",
            // This computer can also take a task that the phone keeps.
            "personal": true,
            "profiles": [
                {"key": "d".repeat(64), "name": "Codex · work-codex", "agent": "codex"},
                {"key": "f".repeat(64), "name": "Claude Code · personal", "agent": "claude"},
            ],
        });
        let letters = work.inbox(&host);
        for (at, source, next) in [
            (
                0,
                "Updated onboarding copy",
                "Follow up with Sofia on the new copy",
            ),
            (1, "Metrics check-in", "Review mobile checkout numbers"),
        ] {
            let mut idea = letters["items"][at].clone();
            idea["title"] = source.into();
            idea["next"] = next.into();
            ideas.push(idea);
        }
    }
    let ideas = read(Value::Array(ideas))?;
    Ok(Update::TaskFeed(
        host,
        sessions,
        Some(read(tasks)?),
        Some(ideas),
    ))
}

/// The computer starts the task that waits for an answer, and it works again.
fn delegated(work: &mut Work, command: &CheckCommand) -> Result<DeviceGeniResult> {
    work.answered = true;
    let more = !matches!(command, CheckCommand::StopWork { .. });
    let data = read(json!({
        "at": "1", "frequency": "hourly", "next": null, "note": "", "open": 0,
        "queued": [], "starting": false, "items": [], "folder": null, "workers": [],
        "reading_usage": false, "meeting": false,
        "automatic": {
            "request": "tour", "last": 2, "started": 1, "extra": 0, "more": more,
            "stopped": !more,
        },
    }))?;
    Ok(DeviceGeniResult::Checks { data })
}

/// A computer that answers this phone and may work through its to-dos.
fn ready() -> DeviceGeniResult {
    DeviceGeniResult::Ready {
        scope: DeviceGeniScope {
            grant: "tour".into(),
            connection: "tour".into(),
        },
        skills: false,
        goals: false,
        models: false,
        memory: false,
        history: false,
        assistant: None,
        checks: Some("tour".into()),
        scheduling: None,
        choose_schedule_host: false,
        manage: false,
        model: None,
        work: false,
        team: false,
    }
}

impl Tour {
    /// Types into the box of the chat and sends it.
    #[track_caller]
    pub(super) fn tell(&mut self, words: &str) {
        let mut texts = self.texts().into_iter();
        let field = texts.rfind(|text| text.starts_with("Ask on "));
        self.focus(&field.expect("the message box"));
        self.write(words);
        self.press("Send to Geni");
    }
}

#[test]
#[ignore = "it draws pictures"]
fn tour_of_the_tasks() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().asked.push(MARK.into());
    tour.rest(2.);
    tour.press("Tasks");
    tour.see("Fix dates in CSV exports");
    tour.rest(1.);
    tour.picture("tasks-all");

    tour.press("Suggested");
    tour.see("Follow up with Sofia");
    tour.picture("tasks-suggested");

    tour.press("Scheduled");
    tour.see("Summarize release changes");
    tour.picture("tasks-scheduled");
    tour.focus("What should Geni do and when?");
    tour.write("Review builds every weekday at 9 AM on VEGA");
    tour.press("Schedule task");
    tour.see("Weekdays");
    tour.picture("tasks-scheduled-said");
    tour.rest(3.5);

    tour.press("All");
    tour.press("Fix dates in CSV exports");
    tour.rest(1.5);
    tour.picture("tasks-detail");
    tour.press("Back");

    tour.press("Manage Tasks");
    tour.rest(0.5);
    tour.picture("tasks-manage");
    tour.press("Close");

    tour.press("Ask Geni");
    tour.see("Temporary chat");
    tour.tell("Review the release notes every weekday at 9 AM on VEGA");
    tour.see("View schedule");
    tour.rest(0.5);
    tour.picture("tasks-geni-scheduled");
    tour.tell("Work through my to-dos");
    tour.see("I’m working on");
    tour.rest(1.);
    tour.picture("tasks-geni-todos");
    tour.press("Stop after this task");
    tour.see("I won’t start another task.");
    tour.press("Open task");
    tour.see("Review the welcome screen");
    // Its question no longer waits, and this is not the page Today.
    tour.see("Today, 3 waiting for you");
    tour.rest(1.);
    tour.picture("tasks-opened");

    let created = tour.asked("task change vega create");
    assert_eq!(created.len(), 2, "{created:#?}");
    let work = tour.work.lock().unwrap();
    println!("not answered: {:?}", work.unknown);
}

#[test]
#[ignore = "it draws pictures"]
fn tour_of_a_copy_for_a_computer() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().asked.push(MARK.into());
    tour.rest(2.);
    tour.press("Tasks");
    tour.see("Fix dates in CSV exports");
    tour.press("New task");
    tour.focus("Task name");
    tour.write("Check the launch copy");
    tour.press("Details");
    tour.press("Device");
    tour.press("This phone only");
    tour.see("Private checklist on this phone.");
    tour.press("Create task");
    tour.see("Check the launch copy");
    tour.press("Check the launch copy");
    tour.see("This checklist stays on your phone.");
    tour.rest(1.);
    tour.picture("copy-private");

    tour.press("Send to computer");
    tour.see("Only this name and these details");
    tour.rest(1.);
    tour.picture("copy-dialog");
    tour.press("Cancel");
    assert_eq!(tour.asked("task change"), Vec::<String>::new());
    tour.press("Send to computer");
    tour.press("Copy task");
    tour.see("Copied to");
    tour.rest(1.5);
    tour.picture("copy-made");

    tour.press("Back");
    // The list has both now. Only the original is on this phone.
    tour.press("Filter by device");
    tour.see("Status: All statuses");
    tour.rest(0.5);
    tour.picture("copy-filters");
    tour.press("Device: All devices");
    tour.press("This phone");
    tour.rest(0.5);
    tour.press("Check the launch copy");
    tour.see("Open computer task");
    tour.rest(1.);
    tour.picture("copy-original");
    tour.press("Open computer task");
    tour.rest(1.);
    let sent = tour.asked("task change");
    assert_eq!(sent.len(), 1, "{sent:#?}");

    // A suggestion becomes a task on the computer with the message.
    tour.press("Back");
    tour.press("Suggested");
    tour.press("Follow up with Sofia");
    tour.see("You decide when to start it.");
    tour.see("This is the next step for “");
    tour.picture("suggestion");
    tour.press("Add to Tasks");
    tour.see("Added to All as a to-do");
    tour.rest(1.5);
    tour.picture("suggestion-added");
    let sent = tour.asked("task change studio-pc add");
    assert_eq!(sent.len(), 2, "{sent:#?}");
    assert!(sent[1].contains("\"source\""), "{}", sent[1]);
    let listed = tour.texts();
    assert!(
        listed
            .iter()
            .all(|words| !words.starts_with("Follow up with Sofia")),
        "{listed:#?}"
    );
}

/// A new task goes to a computer as a to-do, or an agent starts on it there.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_new_tasks_for_a_computer() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().asked.push(MARK.into());
    tour.rest(2.);
    tour.press("Tasks");
    tour.see("Fix dates in CSV exports");
    tour.press("New task");
    tour.focus("Task name");
    tour.write("Check the pickup times");
    tour.see("Work · Studio PC");
    tour.press("Details");
    tour.see("Start an agent now");
    tour.rest(1.);
    tour.picture("new-to-do");
    tour.press("Create task");
    tour.see("Task added on Studio PC");
    tour.see("Check the pickup times");
    let sent = tour.asked("task change studio-pc add");
    assert_eq!(sent.len(), 1, "{sent:#?}");

    tour.press("Back");
    tour.press("New task");
    tour.focus("Task name");
    tour.write("Fix the pickup form");
    tour.press("Details");
    tour.press("Start an agent");
    tour.see("Codex · work-codex starts in a new terminal.");
    tour.press("New session · storefront");
    tour.press("Master agent profile");
    tour.press("Claude Code · personal");
    tour.see("Claude Code · personal starts in a new terminal.");
    tour.rest(1.);
    tour.picture("new-with-agent");
    tour.press("Create and start");
    tour.rest(1.);
    let sent = tour.asked("task change studio-pc start");
    assert_eq!(sent.len(), 1, "{sent:#?}");
    assert!(sent[0].contains(&"f".repeat(64)), "{}", sent[0]);
    assert!(sent[0].contains("Fix the pickup form"), "{}", sent[0]);
    tour.picture("new-started");
}

/// An agent whose turn is over waits for the command that it started. The
/// task says so and can be closed, and the Waiting list has its session.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_a_task_with_a_command_that_still_runs() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().left = true;
    tour.rest(2.);
    tour.press("Tasks");
    tour.press("Fix dates in CSV exports");
    tour.see("Waiting");
    tour.see("Mark as done");
    tour.picture("tasks-waiting-command");
    tour.press("Back");
    tour.press("Today");
    tour.press("Browse sessions");
    tour.rest(1.5);
    tour.press("Working");
    tour.rest(0.5);
    let listed = |tour: &Tour| {
        let nodes = tour.nodes.iter().map(|(_, node)| node);
        let names = nodes.filter_map(|node| node.label());
        names.filter(|name| name.starts_with("Storefront")).count()
    };
    assert_eq!(listed(&tour), 0);
    tour.press("Waiting");
    tour.rest(0.5);
    assert!(listed(&tour) > 0);
    tour.picture("sessions-waiting-command");
    tour.press("Storefront");
    tour.see("Open terminal");
    tour.see("Waiting");
    tour.picture("session-waiting-command");
}

/// A reply with bold words and code uses the width of the phone.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_a_task_with_formats() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().formats = true;
    tour.rest(2.);
    tour.press("Tasks");
    tour.press("Fix dates in CSV exports");
    tour.see("time zone of the report");
    tour.rest(1.);
    tour.picture("tasks-formats");
    let whole = FORMATS.replace("**", "").replace('`', "");
    let nodes = tour.nodes.iter().map(|(_, node)| node);
    let rows: Vec<_> = nodes
        .filter(|node| node.role() == Role::TextRun)
        .filter_map(|node| node.value().map(str::trim))
        .filter(|row| row.len() > 3 && whole.contains(row))
        .collect();
    let full = &rows[..rows.len() - 1];
    assert!(
        full.len() > 1 && full.iter().all(|row| row.chars().count() >= 20),
        "{rows:#?}"
    );
}

/// A task of this phone goes to an agent only after someone reviews it, and
/// the earlier app's tasks come in the same kind of dialog.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_a_task_on_this_phone() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().asked.push(MARK.into());
    tour.rest(2.);
    tour.press("Tasks");
    tour.press("New task");
    tour.focus("Task name");
    tour.write("Check the pickup times");
    tour.press("Details");
    tour.press("Device");
    tour.press("This phone only");
    tour.press("Create task");
    tour.press("Check the pickup times");
    tour.see("More");
    tour.rest(0.5);
    tour.picture("own-task");
    tour.press("More");
    tour.see("Task options");
    tour.picture("own-task-menu");
    tour.press("Start with an agent");
    tour.see("Start task");
    tour.rest(0.5);
    tour.picture("own-task-start");
    assert_eq!(
        tour.asked("task change").len(),
        0,
        "nothing starts by itself"
    );
    tour.press("Cancel");
    tour.press("Back");
    tour.see("Filter by device: All devices");
    tour.turn(-900.);
    tour.press("Import phone tasks");
    tour.see("Copy transfer request");
    tour.rest(0.5);
    tour.picture("own-task-import");
    tour.press("Cancel");
}

/// Work with a time goes to the server. "On this computer" means the computer
/// that answers Geni: in the chat, over the schedules and in the New task form.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_a_schedule_on_this_computer() {
    const UNNAMED: &str = "Review builds on staging every weekday at 9 AM";
    const NAMED: &str = "Review builds on staging every weekday at 9 AM on this computer";
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    {
        let mut work = tour.work.lock().unwrap();
        work.asked.push(MARK.into());
        work.schedules = true;
    }
    let made = |tour: &mut Tour, on_server: usize, here: usize| {
        // The last schedule can already show the same time zone. Wait for
        // this request to reach its computer before counting both of them.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        for (host, count) in [("vega", on_server), ("studio-pc", here)] {
            let kind = format!("task change {host} create");
            while tour.asked(&kind).len() < count && std::time::Instant::now() < deadline {
                tour.rest(0.1);
            }
        }
        for (host, count) in [("vega", on_server), ("studio-pc", here)] {
            let made = tour.asked(&format!("task change {host} create"));
            assert_eq!(made.len(), count, "{host}: {made:#?}");
            for one in made {
                let kept = "\"instructions\":\"Review builds on staging\"";
                assert!(one.contains(kept), "{one}");
            }
        }
    };
    tour.rest(2.);
    tour.press("Ask Geni");
    tour.see("Temporary chat");
    tour.tell(UNNAMED);
    tour.see("at 09:00 UTC · VEGA");
    made(&mut tour, 1, 0);
    tour.tell(NAMED);
    tour.see("at 09:00 Europe/Berlin · Studio PC");
    made(&mut tour, 1, 1);
    tour.rest(0.5);
    tour.picture("schedule-geni");

    tour.press("View schedule");
    tour.focus("What should Geni do and when?");
    tour.write(NAMED);
    tour.press("Schedule task");
    tour.see("Europe/Berlin · Studio PC");
    made(&mut tour, 1, 2);
    tour.rest(3.5);

    tour.press("New task");
    tour.press("Details");
    tour.press("Device");
    tour.press("VEGA");
    tour.focus("Task name");
    tour.write(UNNAMED);
    tour.see("Scheduled run · Work · VEGA");
    tour.write(" on this computer");
    tour.see("Scheduled run · Work · Studio PC");
    tour.rest(0.5);
    tour.picture("schedule-form");
    tour.key(Key::Enter);
    tour.rest(1.);
    made(&mut tour, 1, 3);
}

/// A task whose agent a Geni session leads opens that session.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_a_task_that_geni_leads() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().team = true;
    tour.rest(2.);
    tour.press("Tasks");
    tour.press("Fix dates in CSV exports");
    tour.see("Open Geni");
    tour.rest(1.);
    tour.picture("tasks-led");
    tour.press("Open Geni");
    tour.see("2 linked sessions");
    tour.rest(0.5);
    tour.picture("tasks-led-session");
    // The terminal of the session is a step further, and the way back from the
    // session leads to the task.
    tour.press("Terminal");
    tour.see("Back to task");
    tour.press("Chat");
    tour.see("Ship the release on Friday.");
    tour.press("Terminal");
    tour.press("Back to task");
    tour.see("Fix dates in CSV exports");
    tour.see("Open Geni");
    // The list of sessions opens the same session without a task.
    tour.press("Today");
    tour.press("Browse sessions");
    tour.press("Friday release");
    tour.see("2 linked sessions");
    tour.press("Back to list");
    tour.see("Welcome screen");
}

/// Someone chooses between two Geni sessions that lead the agent of a task.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_a_task_that_two_geni_sessions_lead() {
    const CHOOSE: &str = "Choose a Geni session";
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    {
        let mut work = tour.work.lock().unwrap();
        work.team = true;
        work.second_team = true;
    }
    let there = |tour: &Tour, words: &str| tour.texts().iter().any(|text| text.contains(words));
    tour.rest(2.);
    tour.press("Tasks");
    tour.press("Fix dates in CSV exports");
    tour.see("Open Geni");
    tour.rest(1.);
    tour.press("Open Geni");
    tour.see(CHOOSE);
    tour.see("Codex · Studio PC · 2 linked");
    tour.see("Claude Code · Studio PC · 1 linked");
    tour.rest(0.5);
    tour.picture("tasks-choose-lead");
    tour.press("Close Ask Geni");
    tour.see("Open Geni");
    assert!(!there(&tour, CHOOSE));

    tour.press("Open Geni");
    tour.focus("Search Geni sessions");
    tour.write("audit");
    tour.see("Export audit");
    assert!(!there(&tour, "Friday release"), "{:#?}", tour.texts());
    tour.press("Export audit");
    tour.see("1 linked session");
    tour.see("Back to task");
    tour.rest(0.5);
    tour.picture("tasks-chosen-lead");
    tour.press("Back to task");
    tour.see("Fix dates in CSV exports");
    tour.see("Open Geni");
    assert!(!there(&tour, CHOOSE));
}
