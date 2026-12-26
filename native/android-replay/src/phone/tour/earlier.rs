//! Lists of the made-up computer that are longer than one part, and steps to
//! the parts before the newest one.
use super::{
    Tour,
    sample::{HERE, Work, read},
};
use crate::phone::{Operation, Update};
use anyhow::Result;
use eframe::egui::{Event, Modifiers, MouseWheelUnit, vec2};
use serde_json::{Value, json};
use togle_native_terminal::ui::agenda::chrono::{DateTime, Local};
use togle_session::{DeviceGeniRequest, DeviceGeniResult, InboxCommand};

const DAY: i64 = 86_400;

/// Comes before the answers that all areas share. It hands back what it does
/// not answer.
pub fn answer(work: &mut Work, operation: Operation) -> Result<Result<Update>, Box<Operation>> {
    if !work.long {
        return Err(Box::new(operation));
    }
    // The others answer as always, and this only makes their lists longer.
    work.long = false;
    let own = longer(work, operation);
    work.long = true;
    own
}

fn runs(work: &Work, from: i64, to: i64) -> Vec<Value> {
    let run = |at: i64| json!({"at": work.now - DAY * at, "state": "finished"});
    (from..to).map(run).collect()
}

fn longer(work: &mut Work, operation: Operation) -> Result<Result<Update>, Box<Operation>> {
    let now = work.now;
    match operation {
        Operation::TaskFeed(host, ..) if host == HERE => {
            let sessions = work.sessions(&host);
            let mut tasks = work.tasks(&host);
            tasks["scheduled"][0]["details"]["history"] = json!(runs(work, 1, 13));
            tasks["scheduled"][0]["details"]["earlier"] = json!(true);
            Ok(sessions.and_then(|sessions| {
                let tasks = read(tasks)?;
                Ok(Update::TaskFeed(
                    host,
                    sessions,
                    Some(tasks),
                    Some(Vec::new()),
                ))
            }))
        }
        Operation::EarlierRuns(host, query) => {
            let part = match query.before {
                None => json!({"runs": runs(work, 13, 33), "next": 33}),
                Some(_) => json!({"runs": runs(work, 33, 40)}),
            };
            Ok(read(part).map(|part| Update::EarlierRuns(host, query.target.id, Some(part))))
        }
        Operation::Geni(host, DeviceGeniRequest::Team { scope, request }) => {
            let asked = serde_json::to_value(&request).unwrap_or_default();
            let turn = |id: i64| {
                json!({
                    "id": format!("turn-{id}"), "at": (now - (100 - id) * 600) * 1000,
                    "asked": format!("Question {id} about the release"),
                    "answer": {"state": "said", "text": format!("Answer {id}.")}, "items": [],
                })
            };
            let request = DeviceGeniRequest::Team { scope, request };
            if asked["op"] == "earlier" {
                let part = json!({"result": "earlier", "turns": [turn(6), turn(7)], "more": false});
                let update = read(part).map(|data| {
                    let result = DeviceGeniResult::Team {
                        data: Box::new(data),
                    };
                    Update::Geni(host, request, result)
                });
                return Ok(update);
            }
            let update = super::team::answer(work, Operation::Geni(host, request))?;
            Ok(update.and_then(|update| match update {
                Update::Geni(host, request, DeviceGeniResult::Team { data })
                    if asked["op"] == "open" =>
                {
                    let mut said = serde_json::to_value(data)?;
                    said["view"]["turns"] = json!([turn(8), turn(9)]);
                    said["view"]["earlier"] = json!(true);
                    let result = DeviceGeniResult::Team {
                        data: Box::new(read(said)?),
                    };
                    Ok(Update::Geni(host, request, result))
                }
                update => Ok(update),
            }))
        }
        // The conversation with an agent itself, and not about a message.
        Operation::Inbox(host, request) if request.access.target.update.is_none() => {
            let asked = |from: i64, to: i64| -> Vec<Value> {
                let turn = |at: i64| {
                    let day = now - DAY * (20 - at);
                    [
                        json!({"role": "question", "text": format!("Inbox question {at}"), "at": day}),
                        json!({"role": "answer", "text": format!("Inbox answer {at}"), "at": day}),
                    ]
                };
                (from..to).flat_map(turn).collect()
            };
            let (turns, earlier) = match &request.command {
                InboxCommand::Earlier { before } if before == "held 3" => (asked(3, 6), Some("")),
                InboxCommand::Earlier { .. } => (asked(1, 3), None),
                _ => (asked(6, 9), Some("held 3")),
            };
            let view = read(json!({
                "result": "discussion", "data": {
                    "channel": "agent", "revision": "r1", "turns": turns, "waiting": false,
                    "can_ask": true, "task": null, "notice": null, "earlier": earlier,
                },
            }));
            Ok(view.map(|view| Update::Inbox(host, request, view)))
        }
        operation => Err(Box::new(operation)),
    }
}

fn begin() -> Option<Tour> {
    let tour = Tour::begin()?;
    {
        let mut work = tour.work.lock().unwrap();
        (work.long, work.team) = (true, true);
    }
    Some(tour)
}

impl Tour {
    /// Up when it is above zero.
    fn scroll(&mut self, by: f32) {
        self.frame(vec![
            Event::PointerMoved((self.size / 2.).to_pos2()),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., by),
                modifiers: Modifiers::NONE,
            },
        ]);
        self.rest(0.6);
        self.frame(vec![Event::PointerGone]);
    }

    #[track_caller]
    fn lacks(&self, words: &str) {
        let texts = self.texts();
        assert!(!texts.iter().any(|text| text.contains(words)), "{texts:#?}");
    }
}

#[test]
#[ignore = "it draws pictures"]
fn tour_earlier_runs_of_a_schedule() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.rest(2.);
    tour.press("Tasks");
    tour.press("Scheduled");
    tour.press("Summarize release changes");
    tour.press("Details");
    let now = tour.work.lock().unwrap().now;
    // Each part ends one day before the next one begins.
    let day = |days: i64| {
        let at = DateTime::from_timestamp(now - DAY * days, 0).unwrap();
        at.with_timezone(&Local).format("%Y-%m-%d").to_string()
    };
    tour.scroll(-9000.);
    tour.see(&day(12));
    tour.lacks(&day(13));
    tour.picture("earlier-runs-offered");
    tour.press("Show earlier runs");
    tour.rest(1.);
    tour.scroll(-9000.);
    tour.see(&day(32));
    tour.picture("earlier-runs");
    tour.press("Show earlier runs");
    tour.rest(1.);
    tour.scroll(-9000.);
    tour.see(&day(39));
    tour.lacks("Show earlier runs");
    // The next report of the computer leaves them there.
    tour.rest(9.);
    tour.see(&day(39));
}

#[test]
#[ignore = "it draws pictures"]
fn tour_earlier_messages_of_a_geni_session() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.rest(2.);
    tour.press("Browse sessions");
    tour.rest(1.5);
    tour.press("Friday release");
    tour.see("Question 9 about the release");
    tour.lacks("Question 7 about the release");
    tour.press("Show earlier messages");
    tour.see("Question 7 about the release");
    tour.see("Question 9 about the release");
    tour.scroll(9000.);
    tour.see("Question 6 about the release");
    tour.lacks("Show earlier messages");
    tour.picture("earlier-session");
}

#[test]
#[ignore = "it draws pictures"]
fn tour_earlier_messages_of_an_inbox_agent() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.rest(2.);
    tour.press("Inbox");
    tour.see("Can we ship on Friday?");
    tour.press("Manage Inbox");
    tour.press("Choose Inbox agent");
    tour.press("Open Work");
    tour.see("Work Inbox agent");
    tour.see("Inbox question 8");
    tour.lacks("Inbox question 5");
    tour.picture("earlier-inbox-agent-newest");
    tour.scroll(9000.);
    tour.picture("earlier-inbox-agent-offered");
    tour.press("Show earlier messages");
    tour.scroll(-9000.);
    tour.see("Inbox answer 8");
    tour.scroll(9000.);
    tour.see("Inbox question 3");
    tour.press("Show earlier messages");
    tour.scroll(9000.);
    tour.see("Inbox question 1");
    tour.picture("earlier-inbox-agent");
    tour.lacks("Show earlier messages");
    // It asks for the newest part every few seconds, and the others stay.
    tour.rest(5.);
    tour.see("Inbox question 1");
    tour.press("Back to Manage Inbox");
    tour.see("Account agents");
}
