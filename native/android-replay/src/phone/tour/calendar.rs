//! What the made-up computers say about the calendar, and steps through it.
use super::sample::{HERE, Work, read};
use crate::phone::{Operation, Update};
use anyhow::Result;
use serde_json::{Value, json};
use togle_session::{
    DeviceMeetingResult,
    group_reports::Page,
    planner::{
        Keeper,
        phone::{DeviceMeetingChange, DeviceMeetingChanged, calendar_number},
    },
};

/// Comes before the answers that all areas share. It hands back what it does
/// not answer. The computer with the meetings lets this phone ask for briefs,
/// and one of its calendar checks failed.
pub fn answer(work: &mut Work, operation: Operation) -> Result<Result<Update>, Box<Operation>> {
    match operation {
        Operation::Project(host, Page::Meetings) if host == HERE => Ok(report(work, host)),
        Operation::PrepareMeeting(host, _) => Ok(Ok(Update::MeetingPreparation(
            host,
            DeviceMeetingResult::Preparing,
        ))),
        // A calendar service takes a moment, as a real one does.
        Operation::ChangeMeeting(host, change) => {
            let result = match change {
                DeviceMeetingChange::Make { draft, .. } => {
                    work.invited = serde_json::to_value(draft).ok();
                    DeviceMeetingChanged::Working(1)
                }
                DeviceMeetingChange::Outcome { .. } => {
                    DeviceMeetingChanged::Saved("saved-9".into())
                }
            };
            Ok(Ok(Update::MeetingChange(host, result)))
        }
        other => Err(Box::new(other)),
    }
}

fn report(work: &Work, host: String) -> Result<Update> {
    let sessions = work.sessions(&host)?;
    let mut data = work.calendar(&host);
    let prepare = json!({
        "meeting": 7, "version": 2, "grant": "c".repeat(32), "working": false,
    });
    data["items"][1]["prepare"] = prepare;
    data["checks"] = json!([{
        "source": "Work", "service": "calendar", "state": "failed", "enabled": true,
        "checked_at": work.now - 3_600, "next_at": work.now + 1_800, "partial": false,
    }]);
    if work.invites {
        invitations(work, &mut data);
    }
    let report = read(json!({"page": "meetings", "data": data}))?;
    Ok(Update::Project(
        host,
        Page::Meetings,
        sessions,
        Some(report),
    ))
}

/// The connected calendar of a computer that lets this phone send
/// invitations, with the meeting that the phone made there.
fn invitations(work: &Work, data: &mut Value) {
    data["planner"] = json!({
        "grant": "a".repeat(32),
        "calendars": [
            {"keeper": "google", "account": "alex@northstar.example"},
            {"keeper": "togle", "account": "Togle"},
        ],
    });
    let Some(draft) = &work.invited else { return };
    let meeting = json!({
        "key": "saved-9", "title": draft["title"], "when": "",
        "source": "Calendar · alex@northstar.example",
        "calendar": calendar_number(Keeper::Google),
        "start": draft["start"], "minutes": draft["minutes"],
        "change": {
            "target": {"kind": "saved", "id": 9, "version": 1},
            "keeper": "google", "guests": draft["guests"], "request": draft["request"],
        },
    });
    if let Some(items) = data["items"].as_array_mut() {
        items.push(meeting);
    }
}

/// CAL-03 and CAL-04: a letter asks for a meeting, and the phone sends the
/// invitation only from its review.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_the_calendar_invites_from_a_letter() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().invites = true;
    tour.rest(2.);
    tour.press("Inbox");
    tour.press("MC Maya Chen");
    tour.see("Available");
    tour.picture("cal-letter");
    // The conversation about the letter leads to the same form as its card.
    tour.press("Ask Geni here");
    tour.see("Find a meeting time");
    tour.picture("cal-letter-thread");
    tour.press("Find a meeting time");
    tour.see("Review recipients");
    tour.press("Cancel");
    tour.press("Back to Inbox");
    tour.see("Available");
    tour.press("Review invite");
    tour.see("Review recipients");
    tour.picture("cal-letter-edit");
    tour.press("Review recipients");
    tour.see("Confirm calendar change");
    tour.see("maya.chen@northstar.example · Invitation");
    let sent = tour.asked("change meeting");
    assert!(sent.is_empty(), "{sent:?}");
    tour.picture("cal-letter-review");
    tour.press("Send invite");
    // The calendar service confirms it, and the meeting shows.
    tour.see("Invite sent");
    tour.see("Source email");
    let sent = tour.asked("change meeting studio-pc {\"operation\":\"make\"");
    assert_eq!(sent.len(), 1, "{sent:?}");
    let asked = tour.asked("change meeting studio-pc {\"operation\":\"outcome\"");
    assert_eq!(asked.len(), 1, "{asked:?}");
    tour.picture("cal-letter-sent");
    tour.press("Edit");
    tour.see("Edit meeting");
    tour.picture("cal-letter-change");
    tour.press("Cancel");
    tour.press("Source email");
    tour.see("Invite sent");
    tour.press("Open meeting");
    tour.see("Source email");
}

/// BRF-04 and BRF-05: the phone reads the calendar that a computer shares,
/// and asks that computer for a brief.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_the_calendar_asks_for_a_brief() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.rest(2.);
    tour.press("Calendar");
    tour.see("Storefront design review");
    tour.see("Find a time");
    tour.see("Last check failed");
    tour.picture("cal-agenda");
    tour.press("Week");
    tour.see("Storefront design review");
    tour.picture("cal-week");
    tour.press("Agenda");
    tour.press("Storefront design review");
    tour.see("Meeting prep");
    tour.picture("cal-event");
    tour.press("Request brief");
    tour.rest(1.);
    let asked = tour.asked("prepare studio-pc 7");
    assert_eq!(asked.len(), 1, "{asked:?}");
    tour.press("Back");
    tour.press("Plan my day");
    // The Calendar coordinator takes the question, from what is shared.
    tour.see("What’s on my calendar today?");
    tour.rest(1.);
    tour.picture("cal-plan");
}
