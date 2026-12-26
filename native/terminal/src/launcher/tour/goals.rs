//! What the made-up host does with plans, and a walk through one: from the box
//! on Today to the result that someone marks done.
use super::{
    super::person::Someone,
    Page, Tour,
    sample::{Work, reply},
};
use eframe::egui::{Event, Key, Modifiers, vec2};
use serde_json::Value;
use togle_session::plans::{Command, Draft, Phase, Plan, Plans, Step, Worker};

/// Comes before the answers that all areas share.
pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    if name != "plans" {
        return None;
    }
    let command: Command = serde_json::from_value(action["command"].clone()).ok()?;
    let now = work.now;
    let mut change = |id: &str, to: &dyn Fn(&mut Plan)| {
        let found = work.plans.iter_mut().find(|plan| plan.id == id);
        if let Some(plan) = found {
            to(plan);
            plan.changed = now;
        }
    };
    match command {
        Command::List => {}
        Command::Earlier { before } => {
            let older = work.past_plans.iter().filter(|plan| {
                before
                    .as_ref()
                    .is_none_or(|mark| (plan.started, &plan.id) < (mark.started, &mark.id))
            });
            let older: Vec<_> = older.cloned().collect();
            let plans = Plans {
                earlier: older.len() > 2,
                plans: older.into_iter().take(2).collect(),
                read_only: false,
            };
            return reply("plans", serde_json::to_value(plans).ok()?);
        }
        Command::Start { plan } => work.plans.push(started(*plan, now)),
        Command::Pause { id } => change(&id, &|plan| plan.paused = true),
        Command::Resume { id } => change(&id, &|plan| plan.paused = false),
        Command::Stop { id } => change(&id, &|plan| plan.phase = Phase::Stopped),
        Command::Finish { id } => change(&id, &|plan| plan.phase = Phase::Done),
    }
    let plans = Plans {
        plans: work.plans.clone(),
        read_only: false,
        earlier: !work.past_plans.is_empty(),
    };
    reply("plans", serde_json::to_value(plans).ok()?)
}

/// A goal that someone marked done or stopped on another day.
pub fn finished(number: u32, at: i64) -> Plan {
    let worker = || Worker {
        provider: togle_session::Provider::Codex,
        profile: "work".into(),
        instruction: "Fix the CSV export.".into(),
    };
    let draft = Draft {
        id: format!("past-{number}"),
        title: format!("Past goal {number}"),
        folder: "storefront".into(),
        implement: worker(),
        review: worker(),
    };
    Plan {
        phase: match number {
            3 => Phase::Stopped,
            _ => Phase::Done,
        },
        ..started(draft, at)
    }
}

fn started(draft: Draft, now: i64) -> Plan {
    let step = |worker: Worker, task| Step {
        worker,
        account: None,
        task,
        session: None,
        report: None,
    };
    Plan {
        id: draft.id,
        title: draft.title,
        project: "storefront".into(),
        folder: draft.folder,
        implement: step(draft.implement, Some(901)),
        review: step(draft.review, None),
        phase: Phase::Implement,
        paused: false,
        held: None,
        started: now,
        changed: now,
    }
}

impl Tour {
    /// Waits until the host was asked this many times to do this to a plan.
    #[track_caller]
    fn asked_of_a_plan(&mut self, what: &str, times: usize) {
        let asked = |tour: &Tour| {
            let rows = tour.host.asked("plans");
            let what = format!("\"op\":\"{what}\"");
            rows.iter().filter(|row| row.contains(&what)).count()
        };
        for _ in 0..80 {
            if asked(self) >= times {
                return;
            }
            self.rest(0.1);
        }
        panic!("“{what}” was not asked: {:#?}", self.host.asked("plans"));
    }

    fn gone(&self, words: &str) -> bool {
        !self.texts().iter().any(|text| text.contains(words))
    }
}

#[test]
#[ignore = "needs TOGLE_TOUR and an empty TOGLE_NATIVE_DEV_DATA"]
fn tour_of_a_goal() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.window.around.person = Someone::named("Alex Morgan");
    tour.size = vec2(1440., 900.);
    tour.open(Page::Today);
    tour.see("Plan a goal");
    tour.press("Plan a goal");
    tour.see("Review goal");
    // The goal has the keyboard, so someone can write it at once.
    tour.frame(vec![Event::Text("Fix the checkout layout".to_owned())]);
    tour.rest(0.5);
    tour.see("Geni will coordinate the work and review");
    tour.press("Customize plan");
    tour.see("Project folder");
    tour.picture("goal-review");
    tour.press("Start plan");
    tour.asked_of_a_plan("start", 1);
    tour.see("Plan started");
    tour.see("Geni is coordinating");
    tour.picture("goal-working");

    tour.press("View plan");
    tour.see("Goal progress");
    tour.see("Waiting for implementation");
    tour.picture("goal-progress");
    tour.press("Pause");
    tour.asked_of_a_plan("pause", 1);
    tour.see("Plan paused");
    tour.press("Resume");
    tour.asked_of_a_plan("resume", 1);
    tour.see("Geni is coordinating");
    tour.key(Key::Escape, Modifiers::NONE);
    assert!(tour.gone("Goal progress"));

    // The agents are done.
    {
        let mut work = tour.host.work.lock().unwrap();
        for plan in &mut work.plans {
            plan.phase = Phase::Ready;
            plan.review.task = Some(902);
            plan.review.report = Some("No problems found. The layout is fixed.".into());
        }
    }
    tour.see("Ready for review");
    tour.picture("goal-ready");
    tour.press("Review result");
    tour.see("Mark goal done");
    tour.press("Mark goal done");
    tour.asked_of_a_plan("finish", 1);
    tour.see("Goal completed");
    // The list of what is done is at the foot of the page.
    tour.size = vec2(1440., 1700.);
    tour.see("Done today");
    tour.picture("goal-done");
    assert!(tour.host.unknown().iter().all(|name| name != "plans"));
}
