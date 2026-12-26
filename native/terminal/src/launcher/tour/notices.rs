//! Two agents ask the same question while a cleanup works in their project,
//! and an allowance runs low: what Decisions says, and where its rows lead.
use super::{
    Page, Tour,
    sample::{Work, reply},
};
use eframe::egui::{Event, Modifiers, MouseWheelUnit, pos2, vec2};
use serde_json::{Value, json};

#[derive(Default)]
pub struct State {
    /// The second agent and the cleanup are there, and Geni reports the low
    /// allowance with an offer to move work.
    pub on: bool,
    /// Two agents work on one task, until someone dismisses that.
    pub doubled: bool,
}

const SAME: u64 = 14;
const CLEANUP: u64 = 15;

fn session(now: i64, id: u64, title: &str, waiting: u16, working: bool) -> Value {
    json!({
        "id": id, "pid": id + 1000, "folder": "/fixture/storefront", "label": title,
        "cli": {"provider": "claude", "id": "claude-work", "name": "Work"},
        "updated_at": (now - 300) * 1000, "waiting": waiting, "working": working,
    })
}

/// Comes before the answers that all areas share.
pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    if !work.notices.on {
        return None;
    }
    let now = work.now;
    match name {
        "list" => {
            let mut rows = work.sessions();
            let list = rows.as_array_mut()?;
            list.push(session(now, SAME, "Mobile welcome", 1, false));
            list.push(session(now, CLEANUP, "Clean up old assets", 0, true));
            reply("sessions", rows)
        }
        "codex_chat" if action["session"] == SAME => reply("chat", work.chat(12)),
        "geni_work"
            if matches!(
                action["request"]["op"].as_str(),
                Some("overview" | "dismiss")
            ) =>
        {
            if action["request"]["insight"] == "same-1" {
                work.notices.doubled = false;
            }
            let target = |session: u64| json!({"session": session, "version": "1"});
            let agent = |id: u64, title: &str| {
                json!({
                    "target": target(id), "title": title, "project": "storefront",
                    "agent": "claude", "state": "working", "can_send": true,
                })
            };
            let same = json!({
                "id": "same-1", "kind": "duplicate", "priority": 3,
                "title": "Two agents have the same task",
                "detail": "Check the export for every city",
                "action": "Compare sessions", "unread": true,
                "sources": [agent(12, "Welcome screen"), agent(CLEANUP, "Clean up old assets")],
                "wish": {"wish": "stop", "target": target(CLEANUP), "keep": target(12)},
            });
            let low = json!({
                "id": "low-1", "kind": "capacity", "priority": 5,
                "title": "Studio PC allowance is low",
                "detail": "Claude Code · Work · 9% remaining · 10% reserve",
                "action": "Review delegation", "unread": true,
                "wish": {"wish": "delegate", "kind": "release"},
                "show": {"action": "open", "place": "usage"},
            });
            let insights = if work.notices.doubled {
                vec![same, low]
            } else {
                vec![low]
            };
            let overview = json!({
                "host": "Studio PC", "headline": "1 thing needs you", "caption": "Checked just now",
                "insights": insights, "runs": [], "activity": [],
            });
            reply(
                "geni_work",
                json!({"result": "overview", "overview": overview}),
            )
        }
        _ => None,
    }
}

impl Tour {
    /// The window beside the two questions, the cleanup and the low allowance.
    fn noticing() -> Option<Self> {
        let mut tour = Self::begin()?;
        tour.host.work.lock().unwrap().notices.on = true;
        tour.rest(2.);
        Some(tour)
    }
}

/// NTC-01. A question that someone saw and answered is gone. The next one of
/// the same agent is new, also when the list stayed closed.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_notices_marks_the_next_question_of_an_agent_as_new() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let title = "Review the welcome screen";
    tour.open(Page::Tasks);
    assert_eq!(tour.window.is_new_decision(title), Some(true));
    tour.window.open_overview(&tour.ctx, false);
    tour.see("Answer · Review the welcome screen");
    tour.press("Close dialog");
    assert_eq!(tour.window.is_new_decision(title), Some(false));
    tour.host.work.lock().unwrap().answered = true;
    tour.rest(3.);
    assert_eq!(tour.window.is_new_decision(title), None);
    tour.host.work.lock().unwrap().answered = false;
    tour.rest(3.);
    assert_eq!(tour.window.is_new_decision(title), Some(true));
}

/// NTC-03. The two requests keep their own rows, and nothing is answered.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_notices_shows_a_repeated_question_and_shared_work() {
    let Some(mut tour) = Tour::noticing() else {
        return;
    };
    // From another page, so Today has read neither question.
    tour.open(Page::Tasks);
    tour.window.open_overview(&tour.ctx, false);
    let repeated = "Another agent asks the same question";
    tour.see(repeated);
    tour.rest(3.);
    let rows = tour.texts();
    let rows = rows.iter().filter(|text| {
        text.starts_with("Answer · ") && ["welcome", "Mobile"].iter().any(|w| text.contains(w))
    });
    assert_eq!(rows.count(), 2, "{:#?}", tour.texts());
    tour.see("Check overlap with");
    tour.picture("notices-overlap");
    tour.press("Compare · Clean up old assets");
    tour.window.open_overview(&tour.ctx, true);
    tour.see("Open · Clean up old assets");
    assert!(tour.host.asked("codex_answer").is_empty());
}

/// NTC-04. The row leads to the usage, also when Geni offers to move work.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_notices_opens_usage_for_a_low_allowance() {
    let Some(mut tour) = Tour::noticing() else {
        return;
    };
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.press("Decisions");
    tour.see("Studio PC · 10 open");
    // The allowance is the last row, below the edge of the dialog.
    let over = pos2(720., 600.);
    let wheel = Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0., -2000.),
        modifiers: Modifiers::NONE,
    };
    tour.frame(vec![Event::PointerMoved(over), wheel]);
    tour.rest(0.8);
    tour.picture("notices-allowance");
    tour.press("Usage · Studio PC allowance is low");
    tour.see("Agent usage");
    tour.picture("notices-usage");
    tour.press("Close dialog");
    tour.window.open_overview(&tour.ctx, true);
    // Running work and schedules are still listed.
    tour.see("Open · Summarize release changes");
    tour.see("Open · Clean up old assets");
    assert!(
        tour.host
            .asked("geni_work")
            .iter()
            .all(|asked| !asked.contains("prepare"))
    );
}

/// The page about a finding has all that someone can do about it. Nothing
/// happens before a review.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_notices_opens_and_dismisses_a_finding() {
    let Some(mut tour) = Tour::noticing() else {
        return;
    };
    tour.host.work.lock().unwrap().notices.doubled = true;
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.rest(2.);
    let title = "Two agents have the same task";
    tour.window.open_overview(&tour.ctx, false);
    // The findings are the last rows, below the edge of the dialog.
    tour.rest(0.6);
    tour.scroll_over([720., 600.], 2000.);
    tour.press(&format!("Review · {title}"));
    tour.see("Matching work");
    tour.see("Compare sessions");
    tour.see("Open session Welcome screen");
    tour.picture("notices-finding");
    tour.press("Dismiss");
    tour.window.open_overview(&tour.ctx, false);
    tour.rest(0.6);
    tour.scroll_over([720., 600.], 2000.);
    tour.see("Usage · Studio PC allowance is low");
    tour.lacks(title);
    let asked = tour.host.asked("geni_work");
    let has = |op: &str| asked.iter().any(|one| one.contains(op));
    assert!(has("\"op\":\"dismiss\"") && !has("\"op\":\"prepare\""));
}
