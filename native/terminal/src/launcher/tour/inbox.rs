//! What the made-up host says about the Inbox and its accounts, and steps through it.
use super::{
    Page, Tour,
    sample::{Work, reply},
};
use eframe::egui::{
    Event, Key, Modifiers,
    accesskit::{Action, ActionRequest},
};
use serde_json::{Value, json};

/// The reply that this host keeps.
#[derive(Default)]
pub struct State {
    reply: String,
    version: u64,
    turns: Vec<Value>,
    /// Another device set the checks up and lost its right to.
    withdrawn: bool,
}

/// The one agent that the host offers for a check.
fn service_agent(now: i64, state: &str, request: &Value) -> Option<Value> {
    let change = &request["confirm"]["change"];
    let data = if change.is_null() {
        json!({"result": "options", "data": {
            "service": request["service"], "issued": now, "folder": "fixture",
            "timezone": "Europe/Berlin", "reading": false,
            "choices": [{
                "key": "a".repeat(64), "offer": "b".repeat(64), "name": "Work · Codex",
                "remaining": 80, "ready": true, "state": state,
            }],
        }})
    } else {
        json!({"result": "accepted", "data": change})
    };
    reply("service_agent", data)
}

/// Comes before the answers that all areas share.
pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    if name == "service_agent" {
        let jobs = work.changes.jobs.as_ref();
        let ended = jobs.and_then(|jobs| jobs["ended"].as_array());
        let state = match ended {
            Some(ended) if !ended.is_empty() => "available",
            _ if work.inbox.withdrawn => "reauthorize",
            _ => "scheduled",
        };
        // The connection counts again once someone verified it.
        if action["request"]["confirm"]["change"] == "schedule" {
            work.inbox.withdrawn = false;
            work.changes.jobs = None;
        }
        return service_agent(work.now, state, &action["request"]);
    }
    let state = &mut work.inbox;
    let command = &action["command"];
    if name != "inbox" {
        return None;
    }
    if command["operation"] == "ask" {
        let draft = command["draft"] == true;
        let role = if draft { "draft" } else { "answer" };
        state.turns.push(json!({
            "role": "question", "text": command["text"], "at": work.now,
        }));
        state.turns.push(json!({
            "role": role, "text": "We can ship on Friday after the checks pass.",
            "at": work.now,
        }));
    }
    if command["operation"] == "write" {
        state.reply = command["text"].as_str().unwrap_or_default().to_owned();
        state.version += 1;
    }
    reply(
        "inbox_discussion",
        json!({
            "channel": "tour", "revision": "r1", "turns": state.turns, "waiting": false,
            "can_ask": true,
            "task": (command["operation"] == "create_task").then_some(99),
            "notice": null,
            "note": {"reply": state.reply, "version": state.version},
        }),
    )
}

impl Tour {
    /// The requests of one kind about a letter.
    fn told(&self, operation: &str) -> Vec<String> {
        let asked = self.host.asked("inbox").into_iter();
        let name = format!("\"operation\":\"{operation}\"");
        asked.filter(|row| row.contains(&name)).collect()
    }

    /// Waits until the host has heard this.
    #[track_caller]
    fn hears(&mut self, operation: &str) -> String {
        for _ in 0..80 {
            if let Some(row) = self.told(operation).pop() {
                return row;
            }
            self.rest(0.1);
        }
        panic!("the host did not hear “{operation}”");
    }
}

fn open() -> Option<Tour> {
    let mut tour = Tour::begin()?;
    tour.open(Page::Inbox);
    tour.see("Can we ship on Friday?");
    Some(tour)
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_reads_snoozes_and_handles_messages() {
    let Some(mut tour) = open() else {
        return;
    };
    tour.see("Dinner on Friday?");
    tour.picture("inbox");
    tour.press("Snooze");
    tour.see("Snooze in Togle");
    tour.picture("inbox-snooze");
    tour.press("Tomorrow");
    assert!(tour.hears("snooze").contains("\"until\""));
    tour.press("Mark handled");
    assert!(!tour.host.asked("set_inbox_handled").is_empty());
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_makes_a_task_from_a_message() {
    let Some(mut tour) = open() else {
        return;
    };
    tour.press("Make task");
    tour.see("New task");
    tour.see("linked to this message");
    tour.picture("inbox-new-task");
    tour.press("Create task");
    assert!(tour.hears("create_task").contains("Can we ship on Friday?"));
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_writes_a_reply_and_reviews_it() {
    let Some(mut tour) = open() else {
        return;
    };
    tour.press("Reply");
    tour.frame(vec![eframe::egui::Event::Text("We ship on Friday.".into())]);
    assert!(tour.hears("write").contains("We ship on Friday."));
    tour.press("Review reply");
    tour.picture("inbox-review");
    tour.see("Copy");
    tour.key(Key::Escape, Modifiers::NONE);
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_checks_the_sources_of_the_inbox() {
    let Some(mut tour) = open() else {
        return;
    };
    tour.press("Check status");
    tour.see("Checks only read.");
    tour.picture("inbox-status");
    tour.press("Work · Studio PC Email");
    tour.see("Pause checks");
    tour.picture("inbox-status-source");
    tour.press("Check once");
    let asked = tour.host.asked("service_agent");
    assert!(
        asked.iter().any(|row| row.contains("check_once")),
        "{asked:?}"
    );
    tour.press("All Inbox sources");
    tour.see("Checks only read.");
}

/// INB-03. A letter keeps the conversation about it, and a press takes the
/// reply that Geni wrote there into the letter's box.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_takes_a_reply_from_the_conversation_about_a_message() {
    let Some(mut tour) = open() else {
        return;
    };
    tour.press("Ask Geni here");
    tour.press("Draft a reply");
    tour.see("Use draft");
    tour.picture("inbox-use-draft");
    tour.press("Pin conversation");
    let threads = tour.host.asked("geni_threads");
    assert!(threads.iter().any(|row| row.contains("\"pin\"")));
    tour.press("Back to Inbox");
    tour.see("What needs attention?");
    tour.press("Open Geni conversation");
    tour.press("Use draft");
    // The notice with the way back stays only for a few seconds.
    tour.press("Undo");
    tour.see("Use draft");
    tour.press("Use draft");
    tour.see("Replace my draft");
    tour.see("Review reply");
    let kept = |tour: &Tour| tour.host.work.lock().unwrap().inbox.reply.clone();
    for _ in 0..80 {
        if !kept(&tour).is_empty() {
            break;
        }
        tour.rest(0.1);
    }
    // Only the reply itself went into the box.
    assert!(kept(&tour).starts_with("Hi Maya, the release checks"));
    tour.picture("inbox-draft-used");
}

/// SRC-06. Checks of a device that lost its right stay paused until someone
/// verifies the connection again, and the last report stays.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_verifies_paused_checks_again() {
    let Some(mut tour) = open() else {
        return;
    };
    {
        let mut work = tour.host.work.lock().unwrap();
        let mut jobs = work.jobs();
        jobs["jobs"][0]["enabled"] = json!(false);
        jobs["jobs"][0]["next_at"] = Value::Null;
        work.changes.jobs = Some(jobs);
        work.inbox.withdrawn = true;
    }
    tour.rest(1.5);
    tour.press("Check status");
    tour.press("Work · Studio PC Email");
    tour.see("Checks stay paused until the original connection is verified again.");
    tour.see("Paused");
    tour.see("2 items");
    tour.picture("inbox-status-verify");
    let there = |tour: &Tour, name: &str| tour.texts().iter().any(|text| text == name);
    assert!(!there(&tour, "Resume checks") && !there(&tour, "Pause checks"));
    tour.press("Verify again and schedule");
    let asked = tour.host.asked("service_agent");
    let told = asked.iter().filter(|row| row.contains("\"confirm\""));
    let told: Vec<_> = told.collect();
    assert_eq!(told.len(), 1, "{asked:?}");
    assert!(told[0].contains("\"change\":\"schedule\""), "{told:?}");
    tour.see("Pause checks");
    assert!(!there(&tour, "Verify again and schedule"));
    tour.press("Close dialog");
    tour.see("Can we ship on Friday?");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_starts_an_email_and_opens_the_coordinator() {
    let Some(mut tour) = open() else {
        return;
    };
    tour.press("Compose");
    tour.see("Review email");
    tour.picture("inbox-compose");
    tour.press("Cancel");
    tour.press("Ask Geni here");
    tour.picture("inbox-thread");
    tour.press("Manage Inbox");
    tour.picture("inbox-manage");
}

/// RTE-04. A reply written by hand starts no agent. Asking Geni starts one
/// conversation about that thread and keeps the words.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_writes_a_reply_by_hand_and_then_asks_geni_once() {
    let Some(mut tour) = open() else {
        return;
    };
    tour.press("Reply");
    tour.frame(vec![eframe::egui::Event::Text("We ship on Friday.".into())]);
    assert!(tour.hears("write").contains("We ship on Friday."));
    tour.window.geni.open = true;
    tour.rest(1.);
    tour.press("Geni sessions");
    tour.press_only("Inbox");
    tour.picture("inbox-no-conversations");
    tour.see("No conversations yet");
    assert!(tour.told("ask").is_empty());
    tour.window.geni.open = false;
    tour.rest(0.8);
    tour.press("Improve draft");
    tour.see("Geni suggests: “We can ship on Friday after the checks pass.”");
    tour.picture("inbox-improve");
    let kept = |tour: &Tour| tour.host.work.lock().unwrap().inbox.reply.clone();
    assert_eq!(kept(&tour), "We ship on Friday.");
    tour.press("Replace my draft");
    tour.rest(1.5);
    assert_eq!(kept(&tour), "We can ship on Friday after the checks pass.");
    tour.press("Open Geni conversation");
    tour.rest(1.);
    tour.press("Geni sessions");
    tour.press_only("Inbox");
    tour.rest(0.8);
    tour.picture("inbox-one-conversation");
    assert_eq!(tour.count("No conversations yet"), 0, "{:#?}", tour.texts());
    let topics = tour.host.asked("geni_threads");
    let topics = topics.iter().filter(|row| row.contains("\"note\""));
    assert!(topics.count() > 0);
}

/// SRC-12. A named computer without such checks is said so, and no other
/// computer is asked in its place.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_names_a_computer_that_has_no_such_checks() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    tour.window
        .geni
        .ask("Review Work email checks on Attic PC".into());
    tour.see("Attic PC has no Email checks for Work.");
    tour.picture("inbox-no-checks-there");
    assert!(tour.host.asked("service_agent").is_empty());
}

impl super::Tour {
    /// Presses the button with exactly this name.
    pub(super) fn press_only(&mut self, name: &str) {
        self.rest(0.4);
        let mut nodes = self.nodes.iter();
        let found = nodes
            .find(|(_, node)| node.supports_action(Action::Click) && node.label() == Some(name));
        let target = found.map(|(id, _)| *id).expect(name);
        self.frame(vec![Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target,
            data: None,
        })]);
        self.rest(0.6);
    }
}
