//! What the made-up computers say about Today, goals and the devices, and steps
//! through it.
use super::{
    Tour,
    sample::{HERE, Work, read},
};
use crate::phone::{Operation, Update};
use anyhow::Result;
use serde_json::{Value, json};
use togle_session::plans::{Answer, Command};

/// Marks the computers of the tour below in their log. Every other tour keeps
/// the answers that all areas share.
const GOALS: &str = "goals tour";

/// Comes before the answers that all areas share. It hands back what it does
/// not answer.
pub fn answer(work: &mut Work, operation: Operation) -> Result<Result<Update>, Box<Operation>> {
    if !work.asked.iter().any(|line| line == GOALS) {
        return Err(Box::new(operation));
    }
    match operation {
        Operation::TaskFeed(host, ..) if host == HERE => Ok(feed(work, host)),
        Operation::PlanSetup(host) => {
            let setup = json!({"result": "setup", "data": setup()});
            Ok(read(setup).map(|setup| Update::PlanSetup(host, Box::new(setup))))
        }
        Operation::Plans(host, command) if host == HERE => {
            change(work, &command);
            let plans = read(plans(work));
            Ok(plans.map(|plans| Update::Plans(host, Box::new(Answer::Plans(plans)))))
        }
        operation => Err(Box::new(operation)),
    }
}

fn plans(work: &Work) -> Value {
    json!({"plans": work.goals})
}

fn feed(work: &Work, host: String) -> Result<Update> {
    let sessions = work.sessions(&host)?;
    let mut tasks = work.tasks(&host);
    tasks["plans"] = plans(work);
    Ok(Update::TaskFeed(
        host,
        sessions,
        Some(read(tasks)?),
        Some(Vec::new()),
    ))
}

/// Two agents that this phone may start there.
fn setup() -> Value {
    let agent = |provider: &str| {
        json!({
            "provider": provider, "installed": true,
            "can_install": false, "installing": false,
        })
    };
    let profile = |provider: &str| json!({"provider": provider, "id": "work", "name": "Work"});
    json!({
        "create_tasks": true, "browse_folders": true, "plans": true, "folder": "storefront",
        "agents": [agent("claude"), agent("codex")],
        "profiles": [profile("claude"), profile("codex")],
    })
}

/// Does with the goals what a computer would.
fn change(work: &mut Work, command: &Command) {
    let now = work.now;
    let mut set = |id: &str, key: &str, value: Value| {
        for goal in work.goals.iter_mut().filter(|goal| goal["id"] == id) {
            goal[key] = value.clone();
            goal["changed"] = now.into();
        }
    };
    match command {
        Command::List | Command::Earlier { .. } => {}
        Command::Start { plan } => {
            let step = |worker: &togle_session::plans::Worker, task: Option<u64>| {
                json!({
                    "provider": worker.provider, "profile": worker.profile,
                    "instruction": worker.instruction, "account": "Work",
                    "task": task, "session": task.map(|_| 11),
                })
            };
            work.goals.push(json!({
                "id": plan.id, "title": plan.title, "folder": plan.folder, "project": "storefront",
                "implement": step(&plan.implement, Some(1)), "review": step(&plan.review, None),
                "phase": "implement", "started": now, "changed": now,
            }));
        }
        Command::Pause { id } => set(id, "paused", true.into()),
        Command::Resume { id } => set(id, "paused", false.into()),
        Command::Stop { id } => set(id, "phase", "stopped".into()),
        Command::Finish { id } => set(id, "phase", "done".into()),
    }
}

#[test]
#[ignore = "it draws pictures"]
fn tour_of_the_goals() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().asked.push(GOALS.into());
    tour.rest(2.);
    tour.see("Plan a goal");
    tour.press("Plan a goal");
    tour.see("Start plan");
    tour.rest(1.);
    tour.picture("goals-empty");
    tour.press("Close");

    tour.focus("Ask Geni or give your agents a goal");
    tour.write("Fix the CSV export, check the change on staging, then draft an update for Maya.");
    tour.press("Submit to Geni");
    tour.see("Start plan");
    tour.rest(1.5);
    tour.picture("goals-planner");
    tour.press("Start plan");
    tour.see("Geni is coordinating");
    tour.rest(1.);
    tour.picture("goals-card");

    // A task that the goal runs leads to it.
    tour.press("Tasks");
    tour.press("Fix dates in CSV exports");
    tour.see("Open Geni");
    tour.rest(1.);
    tour.picture("goals-task");
    tour.press("Open Geni");
    tour.see("Goal progress");
    tour.press("Close");
    tour.press("More");
    tour.see("Open agent");
    tour.picture("goals-task-menu");
    tour.press("Close dialog");
    tour.press("Today");
    tour.see("Geni is coordinating");

    tour.press("View plan");
    tour.see("Goal progress");
    tour.rest(1.);
    tour.picture("goals-progress");
    tour.press("Close");

    tour.press("Pause");
    tour.see("Plan paused");
    tour.rest(5.5);
    tour.picture("goals-paused");
    tour.press("Resume");
    tour.see("Geni is coordinating");

    tour.press("View plan");
    tour.press("Stop plan");
    tour.rest(1.5);
    tour.picture("goals-stopped");

    let asked = tour.asked("plans studio-pc");
    for part in ["start", "pause", "resume", "stop"] {
        let op = format!("\"op\":\"{part}\"");
        assert!(asked.iter().any(|line| line.contains(&op)), "{asked:#?}");
    }
}

#[test]
#[ignore = "it draws pictures"]
fn tour_of_the_notices() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(2.);
    tour.press("Ask Geni");
    tour.see("Temporary chat");
    tour.see("Decisions");
    tour.rest(1.5);
    tour.picture("notices-links");
    tour.press("Decisions");
    tour.see("Geni overview");
    tour.see("Opening an item leaves it here");
    tour.rest(1.);
    tour.picture("notices-decisions");
    tour.press("Activity");
    tour.see("Based on current access.");
    tour.rest(1.);
    tour.picture("notices-activity");
    tour.press("Decisions");
    tour.see("Opening an item leaves it here");
    tour.press("Answer");
    tour.rest(1.);
    tour.picture("notices-opened");
    println!("sent: {:?}", tour.asked("act"));
    let work = tour.work.lock().unwrap();
    println!("not answered: {:?}", work.unknown);
    assert!(!work.answered, "opening a row answers nothing");
}
