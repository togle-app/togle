//! Lists that are longer than one part, and steps to the parts before the
//! newest one: messages, runs, goals, tasks, activity and conversations.
use super::{
    Page, Tour,
    sample::{Work, reply},
};
use chrono::{DateTime, Local};
use eframe::egui::{
    Event, Key, Modifiers, MouseWheelUnit, Pos2,
    accesskit::{Action::Click, ActionRequest, Node},
    pos2, vec2,
};
use serde_json::{Value, json};
use std::ops::Range;
use togle_session::{
    group_reports::Request as Service,
    plans::{Answer, Plans},
    schedules::remote::Request as Schedule,
};

#[derive(Default)]
pub struct State {
    /// Only the steps of this file have long lists.
    on: bool,
    /// The paired computer has some too.
    paired: bool,
}

const DAY: i64 = 86_400;
/// A schedule with its runs.
const RELEASE: &str = "27";

/// Comes before the answers that all areas share.
pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    if !work.earlier.on {
        return None;
    }
    // The others answer as always, and this only makes their lists longer.
    work.earlier.on = false;
    let own = longer(work, name, action);
    work.earlier.on = true;
    own
}

fn longer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    let now = work.now;
    let run = |id: i64| {
        json!({
            "id": id, "at": now - DAY * (270 - id), "state": "finished", "session": null,
            "notice": null,
        })
    };
    let turn = |id: i64| {
        json!({
            "id": format!("turn-{id}"), "at": (now - (100 - id) * 600) * 1000,
            "question": format!("Question {id} about the release"),
            "answer": format!("Answer {id}. The checks passed."), "model": "GPT-5.4",
        })
    };
    match name {
        "host_info" => {
            let mut all = work.answer(name, action)?;
            all["data"]["earlier_data"] = json!("/fixture/togle/data-before-update-2026-09-15");
            Some(all)
        }
        "scheduled_jobs" => {
            let mut all = work.answer(name, action)?;
            let runs: Vec<_> = (250..270).map(run).collect();
            all["data"]["history"] = json!({ RELEASE: runs });
            all["data"]["earlier"] = json!({ RELEASE: 70 });
            Some(all)
        }
        "start_paired_plans" => {
            let first = action["command"]["before"].is_null();
            reply("device_read_ticket", json!(if first { 31 } else { 32 }))
        }
        "start_paired_service" if work.earlier.paired => {
            let request = serde_json::from_value(action["request"].clone()).ok()?;
            let ticket = match request {
                Service::Schedule(Schedule::List) => 33,
                Service::Schedule(Schedule::Earlier(query)) if query.before.is_none() => 34,
                Service::Schedule(Schedule::Earlier(_)) => 35,
                _ => return None,
            };
            reply("device_read_ticket", json!(ticket))
        }
        "device_read" if work.earlier.paired => {
            // One run on each day, as many days ago.
            let runs = |days: Range<i64>| -> Vec<_> {
                let run = |day: i64| json!({"at": now - DAY * day, "state": "finished"});
                days.map(run).collect()
            };
            let service = |result: &str, data: Value| {
                let schedule = json!({"result": result, "data": data});
                let response = json!({"operation": "schedule", "data": schedule});
                let answer = json!({"device": "vega", "scope": "work", "response": response});
                reply("paired_service", answer)
            };
            let goals = |days: &[u32], earlier| Plans {
                plans: days
                    .iter()
                    .map(|day| super::goals::finished(10 + day, now - DAY * i64::from(*day)))
                    .collect(),
                earlier,
                ..Plans::default()
            };
            let answer = |plans| serde_json::to_value(Answer::Plans(plans)).ok();
            match action["ticket"].as_u64()? {
                3 => {
                    let mut all = work.answer(name, action)?;
                    all["data"]["plans"] = serde_json::to_value(goals(&[1], true)).ok()?;
                    Some(all)
                }
                31 => reply("paired_plans", answer(goals(&[2, 3], true))?),
                32 => reply("paired_plans", answer(goals(&[4], false))?),
                33 => {
                    let target = json!({"id": 5, "version": 1, "grant": "b".repeat(32)});
                    let details = json!({
                        "target": target, "repeat": "daily", "time": "06:00", "timezone": "UTC",
                        "history": runs(1..13), "earlier": true,
                    });
                    let schedule = json!({
                        "title": "Check the backups", "enabled": true, "next": now + DAY,
                        "state": null, "details": details,
                    });
                    service("report", json!({"scheduled": [schedule]}))
                }
                34 => service("earlier", json!({"runs": runs(13..21), "next": 20})),
                35 => service("earlier", json!({"runs": runs(21..25)})),
                _ => None,
            }
        }
        "earlier_runs" => {
            let before = action["before"].as_i64()?;
            let first = (before - 60).max(180);
            let runs: Vec<_> = (first..before).rev().map(run).collect();
            reply("earlier_runs", json!({"runs": runs, "more": first > 180}))
        }
        "geni_history" => {
            let view = match action["command"]["before"].as_str() {
                None => json!({"at": "r1", "turns": [turn(8), turn(9)], "earlier": true}),
                Some("turn-8") => {
                    json!({"at": "r1", "turns": [turn(5), turn(6), turn(7)], "earlier": true})
                }
                Some(_) => json!({"at": "r1", "turns": [turn(3), turn(4)], "earlier": false}),
            };
            reply("geni_history", view)
        }
        "geni_sessions" => {
            let asked = |id: i64| {
                json!({
                    "id": format!("turn-{id}"), "at": (now - (100 - id) * 600) * 1000,
                    "asked": format!("Question {id} about the release"),
                    "answer": {"state": "said", "text": format!("Answer {id}.")}, "items": [],
                })
            };
            if action["request"]["op"] == "earlier" {
                let part =
                    json!({"result": "earlier", "turns": [asked(6), asked(7)], "more": false});
                return reply(name, part);
            }
            let mut all = work.answer(name, action)?;
            if action["request"]["op"] == "open" {
                all["data"]["view"]["turns"] = json!([asked(8), asked(9)]);
                all["data"]["view"]["earlier"] = json!(true);
            }
            Some(all)
        }
        "geni_threads" => conversations(now, &action["command"]),
        "geni_work" if action["request"]["op"] == "activity" => {
            // One goal on each day, as many days ago.
            let part = |days: Range<i64>, next: Option<&str>| {
                let entry = |day: i64| {
                    json!({
                        "at": (now - DAY * day) * 1000, "label": "Goal finished",
                        "detail": format!("Release checks {day}"),
                    })
                };
                let entries: Vec<_> = days.map(entry).collect();
                json!({"result": "activity", "entries": entries, "next": next})
            };
            let answer = match action["request"]["before"].as_str()? {
                "" => part(1..5, Some("4")),
                "4" => part(5..8, None),
                _ => return None,
            };
            reply(name, answer)
        }
        "geni_work" => {
            let mut all = work.answer(name, action)?;
            if all["data"]["result"] == "overview" {
                all["data"]["overview"]["earlier"] = json!(true);
            }
            Some(all)
        }
        "tasks" => {
            let mut all = work.answer(name, action)?;
            let rows = all["data"].as_array_mut()?;
            rows.extend((0..240).map(|index| {
                json!({
                    "id": 1000 + index, "version": 1, "title": format!("Old task {index}"),
                    "notes": "", "done": false, "updated_at": now - DAY - index, "sessions": [],
                })
            }));
            Some(all)
        }
        "meetings" => {
            let mut all = work.answer(name, action)?;
            for meeting in all["data"].as_array_mut()? {
                meeting["holds"]["chat"] = true.into();
            }
            Some(all)
        }
        "meeting" => {
            let mut one = work.answer(name, action)?;
            let words = (1..=45).flat_map(|at| {
                [
                    json!({"user": true, "text": format!("Private question {at}")}),
                    json!({"user": false, "text": format!("Private answer {at}")}),
                ]
            });
            one["data"]["geni_history"] = words.collect();
            Some(one)
        }
        // The conversation with an agent itself, and not about a message.
        "inbox" if action["target"]["update"].is_null() => {
            let asked = |from: i64, to: i64| -> Vec<Value> {
                let pair = |at: i64| {
                    [
                        json!({"role": "question", "text": format!("Inbox question {at}"),
                            "at": now - DAY * (20 - at)}),
                        json!({"role": "answer", "text": format!("Inbox answer {at}"),
                            "at": now - DAY * (20 - at)}),
                    ]
                };
                (from..to).flat_map(pair).collect()
            };
            let (turns, earlier) = match action["command"]["before"].as_str() {
                None => (asked(6, 9), Some("6")),
                Some("6") => (asked(3, 6), Some("3")),
                Some(_) => (asked(1, 3), None),
            };
            reply(
                "inbox_discussion",
                json!({
                    "channel": "agent", "revision": "r1", "turns": turns, "waiting": false,
                    "can_ask": true, "task": null, "notice": null, "earlier": earlier,
                }),
            )
        }
        _ => None,
    }
}

/// Sixty conversations about messages, of which the list has the newest forty,
/// and two older ones about events. The calendar still has the first event.
fn conversations(now: i64, command: &Value) -> Option<Value> {
    const ALL: i64 = 62;
    let topic = |at: i64| {
        let (id, service, title) = match at {
            60 => (
                "event/Google/release".into(),
                "calendar",
                "Release review".into(),
            ),
            61 => ("event/Google/move".into(), "calendar", "Office move".into()),
            _ => (format!("mail-{at}"), "email", format!("Letter {at}")),
        };
        json!({"id": id, "service": service, "account": "Work", "title": title})
    };
    let row = |at: i64| {
        json!({
            "topic": topic(at), "at": (now - DAY * at) * 1000, "turns": 1,
            "last": format!("Question about letter {at}"), "notes": [],
        })
    };
    let rows = |from: i64, to: i64| (from..to).map(row).collect::<Vec<_>>();
    let list = |rows: Vec<Value>, older: i64| {
        reply(
            "geni_threads",
            json!({"kind": "list", "at": "r1", "rows": rows, "older": older, "finds": true}),
        )
    };
    match command["action"].as_str()? {
        "list" => list(rows(0, 40), ALL - 40),
        "older" if command["after"].is_null() => list(rows(40, 55), ALL - 55),
        "older" => list(rows(55, ALL), 0),
        "find" => {
            let mut found = rows(0, ALL);
            found.retain(|row| row["topic"]["id"] == command["id"]);
            list(found, 0)
        }
        "open" => {
            let (question, answer) = match command["topic"]["service"].as_str() {
                Some("calendar") => ("Who takes part?", "Maya and Leo take part."),
                _ => ("What does Maya need?", "She needs the release date."),
            };
            reply(
                "geni_threads",
                json!({"kind": "turns", "view": {"at": "r1", "turns": [{
                    "id": "turn-1", "at": now * 1000, "question": question,
                    "answer": answer, "model": "GPT-5.4",
                }]}}),
            )
        }
        _ => None,
    }
}

fn begin() -> Option<Tour> {
    let tour = Tour::begin()?;
    tour.host.work.lock().unwrap().earlier.on = true;
    Some(tour)
}

impl Tour {
    /// These words are somewhere on the page, also below the edge.
    fn finds(&self, words: &str) -> bool {
        self.texts().iter().any(|text| text.contains(words))
    }

    /// Turns the wheel over this place, up when it is above zero.
    fn wheel(&mut self, at: Pos2, by: f32) {
        self.frame(vec![
            Event::PointerMoved(at),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., by),
                modifiers: Modifiers::NONE,
            },
        ]);
        self.rest(0.6);
        self.frame(vec![Event::PointerGone]);
    }

    /// Turns to a section of the list of conversations. The navigation has a
    /// page with this name as well, and it comes first.
    fn choose_section(&mut self, name: &str) {
        let named = |node: &Node| node.label() == Some(name) && node.supports_action(Click);
        let sections = self.nodes.iter().filter(|(_, node)| named(node));
        let target = sections.map(|(id, _)| *id).next_back().unwrap();
        self.frame(vec![Event::AccessKitActionRequest(ActionRequest {
            action: Click,
            target,
            data: None,
        })]);
        self.rest(0.4);
    }

    #[track_caller]
    pub fn lacks(&self, words: &str) {
        assert!(!self.finds(words), "“{words}” shows: {:#?}", self.texts());
    }
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_earlier_runs_of_a_schedule() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.rest(1.);
    tour.open(Page::Tasks);
    tour.press("Scheduled");
    tour.press("Summarize release changes");
    tour.press("Details");
    let now = tour.host.work.lock().unwrap().now;
    let day = |id: i64| {
        let at = DateTime::from_timestamp(now - DAY * (270 - id), 0).unwrap();
        at.with_timezone(&Local).format("%Y-%m-%d").to_string()
    };
    let end = pos2(900., 600.);
    tour.wheel(end, -9000.);
    tour.see("Show earlier runs");
    tour.lacks(&day(249));
    tour.picture("earlier-runs-offered");
    // The first parts are the runs that the list of schedules has already.
    let mut parts = 0;
    while tour.finds("Show earlier runs") {
        tour.press("Show earlier runs");
        tour.wheel(end, -90_000.);
        parts += 1;
        assert!(parts < 12);
    }
    tour.see(&day(180));
    tour.picture("earlier-runs");
    assert_eq!(tour.host.asked("earlier_runs").len(), 2);
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_earlier_runs_of_a_paired_schedule() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.host.work.lock().unwrap().earlier.paired = true;
    tour.rest(1.);
    tour.open(Page::Tasks);
    tour.press("Scheduled");
    tour.press("Check the backups");
    let now = tour.host.work.lock().unwrap().now;
    let day = |ago: i64| {
        let at = DateTime::from_timestamp(now - DAY * ago, 0).unwrap();
        at.format("%Y-%m-%d").to_string()
    };
    let end = pos2(900., 600.);
    tour.wheel(end, -9000.);
    tour.see(&day(12));
    tour.lacks(&day(13));
    tour.picture("earlier-paired-runs-offered");
    for (last, next) in [(20, 21), (24, 25)] {
        tour.press("Show earlier runs");
        tour.rest(2.);
        tour.wheel(end, -9000.);
        tour.see(&day(last));
        tour.lacks(&day(next));
    }
    tour.lacks("Show earlier runs");
    tour.picture("earlier-paired-runs");
    let asked = tour.host.asked("start_paired_service").into_iter();
    assert_eq!(asked.filter(|one| one.contains("\"earlier\"")).count(), 2);
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_earlier_messages_with_geni() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.rest(1.);
    tour.window.geni.open = true;
    tour.see("Question 9 about the release");
    tour.lacks("Question 7 about the release");
    tour.press("Show earlier messages");
    tour.see("Question 5 about the release");
    tour.see("Question 9 about the release");
    tour.picture("earlier-geni");
    tour.press("Show earlier messages");
    tour.wheel(pos2(1250., 450.), 9000.);
    tour.see("Question 3 about the release");
    tour.lacks("Show earlier messages");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_earlier_messages_of_a_coordinator() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.host.work.lock().unwrap().team.on = true;
    tour.rest(1.5);
    tour.open(Page::Tasks);
    tour.press("Review the welcome screen");
    tour.press("Open Geni");
    tour.see("Question 9 about the release");
    tour.press("Show earlier messages");
    tour.see("Question 6 about the release");
    tour.see("Question 9 about the release");
    tour.lacks("Show earlier messages");
    tour.picture("earlier-coordinator");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_earlier_goals() {
    let Some(mut tour) = begin() else {
        return;
    };
    {
        let mut work = tour.host.work.lock().unwrap();
        let now = work.now;
        work.past_plans = (1..=5)
            .map(|at| super::goals::finished(at, now - DAY * i64::from(at)))
            .collect();
    }
    tour.rest(1.5);
    tour.lacks("Past goal 1");
    let end = pos2(700., 600.);
    tour.wheel(end, -9000.);
    tour.press("Show earlier goals");
    tour.see("Past goal 2");
    tour.lacks("Past goal 3");
    tour.wheel(end, -9000.);
    tour.press("Show earlier goals");
    tour.wheel(end, -9000.);
    tour.see("Past goal 4");
    tour.picture("earlier-goals");
    tour.press("Show earlier goals");
    tour.wheel(end, -9000.);
    tour.see("Past goal 5");
    tour.lacks("Show earlier goals");
    tour.press("Done: Past goal 5");
    tour.see("Close");
    tour.picture("earlier-goal");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_earlier_goals_of_a_paired_computer() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.host.work.lock().unwrap().earlier.paired = true;
    tour.rest(1.5);
    let end = pos2(700., 600.);
    tour.wheel(end, -9000.);
    tour.press("Show earlier goals");
    // Its list still has the first one, and the first part has two more.
    tour.see("Past goal 11");
    tour.rest(2.);
    tour.wheel(end, -9000.);
    tour.see("Past goal 13");
    tour.lacks("Past goal 14");
    tour.picture("earlier-paired-goals");
    tour.press("Show earlier goals");
    tour.rest(2.);
    tour.wheel(end, -9000.);
    tour.see("Past goal 14");
    tour.lacks("Show earlier goals");
    assert_eq!(tour.host.asked("start_paired_plans").len(), 2);
    tour.press("Done: Past goal 14");
    tour.see("Close");
    tour.see("VEGA");
    tour.picture("earlier-paired-goal");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_more_tasks_than_one_list_shows() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.rest(1.);
    tour.open(Page::Tasks);
    tour.see("Old task 1");
    tour.lacks("Old task 200");
    let list = pos2(400., 600.);
    tour.wheel(list, -90_000.);
    tour.press("Show 100 more");
    tour.wheel(list, -90_000.);
    tour.picture("earlier-tasks");
    tour.press("Show 4");
    tour.wheel(list, -90_000.);
    tour.see("Old task 239");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_finds_an_old_conversation() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.rest(2.);
    let older = |tour: &Tour| {
        let asked = tour.host.asked("geni_threads").into_iter();
        asked.filter(|one| one.contains("\"older\"")).count()
    };
    assert_eq!(older(&tour), 0, "nobody opened the list");
    let ctx = tour.ctx.clone();
    tour.window.browse_leads(&ctx);
    tour.see("No Geni sessions yet");
    tour.choose_section("Inbox");
    tour.see("Letter 1");
    tour.wheel(pos2(1250., 500.), -90_000.);
    tour.see("Letter 59");
    assert_eq!(older(&tour), 2);
    tour.picture("earlier-conversations");
    // The search is above the list and scrolls with it.
    tour.wheel(pos2(1250., 500.), 90_000.);
    tour.click(pos2(1250., 300.));
    tour.type_in("Letter 57");
    tour.rest(0.5);
    tour.lacks("Letter 12");
    tour.press("Letter 57");
    tour.see("She needs the release date.");
    tour.see("No longer in the Inbox");
    tour.lacks("Open message");
    tour.picture("earlier-conversation");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_finds_an_old_conversation_about_an_event() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.host.work.lock().unwrap().calendar = super::calendar::State::full();
    tour.rest(2.);
    // This page names no event itself.
    tour.open(Page::Tasks);
    let ctx = tour.ctx.clone();
    tour.window.browse_leads(&ctx);
    tour.see("No Geni sessions yet");
    tour.choose_section("Calendar");
    tour.press("Office move");
    tour.see("Maya and Leo take part.");
    tour.see("No longer in the calendar");
    tour.lacks("Open event");
    assert_eq!(tour.window.page, Page::Tasks);
    tour.picture("earlier-conversation-event");
    // An event that the calendar still has opens beside its conversation.
    tour.window.browse_leads(&ctx);
    tour.see("No Geni sessions yet");
    tour.choose_section("Calendar");
    tour.press("Release review");
    tour.see("Maya and Leo take part.");
    tour.lacks("No longer in the calendar");
    assert_eq!(tour.window.page, Page::Meetings);
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_earlier_activity() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.rest(1.5);
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.rest(1.5);
    let ctx = tour.ctx.clone();
    tour.window.open_overview(&ctx, true);
    tour.see("Running work, schedules and recent results");
    // Every source has its row before the messages.
    tour.wheel(pos2(720., 500.), -9000.);
    // It says all that there is, so nothing opens.
    tour.see("Message sent");
    tour.see("Run the export tests");
    tour.lacks("Release checks 1");
    tour.press("Show earlier activity");
    tour.see("Release checks 1");
    let end = pos2(720., 500.);
    tour.wheel(end, -9000.);
    tour.see("Release checks 4");
    tour.lacks("Release checks 5");
    tour.picture("earlier-activity");
    tour.press("Show earlier activity");
    tour.see("Release checks 5");
    tour.wheel(end, -9000.);
    tour.see("Release checks 7");
    tour.lacks("Show earlier activity");
    let asked = tour.host.asked("geni_work").into_iter();
    let parts = asked.filter(|one| one.contains("\"op\":\"activity\""));
    assert_eq!(parts.count(), 2);
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_earlier_questions_of_a_meeting() {
    let Some(mut tour) = super::calendar::steps::begin() else {
        return;
    };
    tour.host.work.lock().unwrap().earlier.on = true;
    tour.rest(1.5);
    tour.press("Release review");
    tour.press("Private questions");
    let end = pos2(1050., 600.);
    tour.wheel(end, -90_000.);
    tour.see("Private question 45");
    tour.lacks("Private question 25");
    for first in [6, 1] {
        tour.wheel(end, 90_000.);
        tour.wheel(end, -400.);
        tour.press("Show earlier questions");
        tour.see(&format!("Private question {first}"));
    }
    tour.lacks("Show earlier questions");
    tour.picture("earlier-questions");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_earlier_messages_of_an_inbox_agent() {
    use togle_native_terminal::pages::accounts::Area;
    let Some(mut tour) = begin() else {
        return;
    };
    tour.open(Page::Inbox);
    let ctx = tour.ctx.clone();
    tour.window.manage(&ctx, Area::Inbox);
    tour.rest(1.);
    tour.press("Choose Inbox agent");
    tour.press("Open Personal Inbox agent");
    tour.see("Personal · Inbox");
    tour.lacks("Inbox question 8");
    // The first part is the newest.
    tour.press("Show earlier messages");
    tour.see("Inbox question 8");
    tour.lacks("Inbox question 5");
    let chat = pos2(1250., 450.);
    tour.wheel(chat, 9000.);
    tour.press("Show earlier messages");
    tour.see("Inbox question 5");
    tour.picture("earlier-inbox-agent");
    tour.wheel(chat, -9000.);
    tour.see("Inbox question 8");
    tour.wheel(chat, 9000.);
    tour.press("Show earlier messages");
    tour.wheel(chat, 9000.);
    tour.see("Inbox question 1");
    tour.lacks("Show earlier messages");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_says_that_an_update_copies_the_data() {
    const WORDS: &str = "Togle copies your data before this update.";
    let Some(mut tour) = begin() else {
        return;
    };
    let home = togle_native_host::dev_home().unwrap();
    let partial = home.join("data-before-update.partial");
    tour.rest(1.);
    tour.host.work.lock().unwrap().gone = true;
    // The system closes every connection of a host that ends. This one of the
    // window would rest and keep the place of the host taken.
    assert!(
        tour.window
            .client
            .call(togle_session::Action::HostInfo)
            .is_err()
    );
    tour.rest(2.);
    tour.lacks(WORDS);
    std::fs::create_dir_all(&partial).unwrap();
    tour.see(WORDS);
    tour.picture("copying-data");
    // The host is through with the copy, and the window finds it again.
    let before = tour.host.asked("list").len();
    std::fs::remove_dir(partial).unwrap();
    tour.host.work.lock().unwrap().gone = false;
    tour.until("the window reads the sessions again", |tour| {
        tour.host.asked("list").len() > before && !tour.window.session_read.silent()
    });
    tour.lacks(WORDS);
    tour.lacks("Reconnecting. Showing the last session list.");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_shows_the_copy_of_earlier_data() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.rest(1.);
    tour.open(Page::AiConnection);
    tour.see("Search settings");
    tour.press("Updates");
    tour.see("Copy of your data from before this update");
    tour.see("data-before-update-2026-09-15");
    tour.picture("earlier-data");
    tour.key(Key::Escape, Modifiers::NONE);
}
