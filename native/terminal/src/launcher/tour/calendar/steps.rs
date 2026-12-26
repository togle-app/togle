//! Steps through the calendar in the whole window: the week and the agenda, a
//! free time and its invitation, a brief with its sources, and a live meeting
//! with its recap.
use super::super::{FRAME, Page, Tour};
use super::State;
use chrono::{Datelike, Days, Local, NaiveDate, Weekday};
use eframe::egui::{
    Event,
    accesskit::{Action, ActionRequest, Node},
};
use std::time::{Duration, Instant};
use togle_native_terminal::pages::accounts::Area;

fn tomorrow() -> NaiveDate {
    let today = Local::now().date_naive();
    today.checked_add_days(Days::new(1)).unwrap_or(today)
}

/// The window on the calendar of a host that has two meetings tomorrow. It
/// shows the week of tomorrow.
pub fn begin() -> Option<Tour> {
    let mut tour = Tour::begin()?;
    tour.host.work.lock().unwrap().calendar = State::full();
    tour.rest(1.5);
    tour.open(Page::Meetings);
    tour.see("Find a time");
    if Local::now().weekday() == Weekday::Sun {
        tour.press("Next week");
    }
    tour.see("Release review");
    Some(tour)
}

/// Presses the control with this name on the same line as another one, as
/// the buttons at the foot of a dialog stand.
#[track_caller]
pub(super) fn press_beside(tour: &mut Tour, name: &str, beside: &str) {
    let end = Instant::now() + Duration::from_secs(8);
    let middle = |node: &Node| node.bounds().map(|at| (at.y0 + at.y1) / 2.);
    let target = loop {
        let line = tour.nodes.iter();
        let line = line.filter(|(_, node)| node.label() == Some(beside));
        let lines: Vec<_> = line.filter_map(|(_, node)| middle(node)).collect();
        let near = |node: &Node| {
            let Some(at) = middle(node) else { return false };
            lines.iter().any(|line| (line - at).abs() < 8.)
        };
        let mut nodes = tour.nodes.iter();
        let found = nodes.find(|(_, node)| {
            node.supports_action(Action::Click)
                && !node.is_disabled()
                && node.label() == Some(name)
                && near(node)
        });
        if let Some((id, _)) = found {
            break *id;
        }
        let texts = tour.texts();
        assert!(
            Instant::now() < end,
            "“{name}” can’t be pressed beside “{beside}”: {texts:#?}"
        );
        tour.rest(FRAME.as_secs_f32() * 4.);
    };
    tour.frame(vec![Event::AccessKitActionRequest(ActionRequest {
        action: Action::Click,
        target,
        data: None,
    })]);
    tour.rest(0.4);
}

#[track_caller]
pub(super) fn asked(tour: &Tour, action: &str, words: &str) {
    let asked = tour.host.asked(action);
    assert!(
        asked.iter().any(|one| one.contains(words)),
        "“{words}” is not in “{action}”: {asked:#?}"
    );
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_calendar_week_and_agenda() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.see("Manage Calendar");
    tour.picture("cal-week");
    tour.press("Calendar account: All accounts");
    tour.press("Personal");
    tour.see("Calendar account: Personal");
    tour.press("Calendar account: Personal");
    tour.press("All accounts");
    tour.see("Calendar account: All accounts");
    tour.press("Manage Calendar");
    assert!(tour.window.manages(Area::Calendar));
    tour.picture("cal-manage");
    tour.press("Manage Calendar");
    assert!(!tour.window.manages(Area::Calendar));
    // SRC-02: "Check status" lists the sources of the chosen account.
    tour.press("Calendar account: All accounts");
    tour.press("Personal");
    tour.press("Check status");
    tour.see("Checks only read.");
    tour.see("Personal · Studio PC");
    let texts = tour.texts();
    assert!(
        !texts.iter().any(|text| text.starts_with("Work ·")),
        "{texts:#?}"
    );
    tour.picture("cal-status");
    tour.press("Close dialog");
    tour.press("Calendar account: Personal");
    tour.press("All accounts");
    tour.press("Agenda");
    let day = tomorrow();
    let short: String = day.format("%a").to_string().chars().take(2).collect();
    tour.press(&format!("{short} {}", day.day()));
    tour.see("Release review");
    tour.see("Roadmap planning");
    tour.press("Release review");
    tour.see("Prepare brief");
    tour.picture("cal-agenda");
}

/// CAL-08 and CAL-02: a search has no guests until someone chooses them, and
/// the invitation goes out only after its review.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_calendar_finds_a_time_and_invites() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.press("Find a time");
    tour.see("No guests");
    tour.see("Review event");
    tour.picture("cal-find");
    tour.press("Meeting length: 30 min");
    tour.press("60 min");
    tour.see("Meeting length: 60 min");
    tour.press("Meet with: No guests");
    tour.press("Leo and Maya");
    tour.see("Togle can’t see the calendar of Leo and Maya.");
    tour.press("Review invite");
    tour.see("Meeting with Leo and Maya");
    tour.picture("cal-invite");
    tour.press("Review recipients");
    tour.see("leo.santos@northstar.example");
    assert!(
        tour.host
            .asked("planner")
            .iter()
            .all(|one| !one.contains("\"change\"")),
        "nothing goes out before the review is approved"
    );
    tour.picture("cal-invite-review");
    tour.press("Send invite");
    tour.rest(1.5);
    asked(&tour, "planner", "Meeting with Leo and Maya");
    asked(&tour, "planner", "\"notify\":true");
}

/// CAL-03: a letter asks for a meeting. Its invitation goes out after the
/// review, and the letter and the meeting lead to each other.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_calendar_invites_from_a_letter() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    {
        let mut work = tour.host.work.lock().unwrap();
        work.calendar = State::full();
        work.calendar.asks = true;
    }
    tour.rest(1.5);
    tour.open(Page::Inbox);
    tour.see("Available");
    tour.see("30 min");
    tour.picture("cal-letter");
    tour.press("Review invite");
    tour.see("Can we ship on Friday?");
    tour.see("Agree on the release date.");
    tour.picture("cal-letter-invite");
    tour.press("Review recipients");
    tour.see("Confirm calendar change");
    tour.see("maya.chen@northstar.example");
    assert!(
        tour.host
            .asked("planner")
            .iter()
            .all(|one| !one.contains("\"change\"")),
        "nothing goes out before the review is approved"
    );
    tour.picture("cal-letter-review");
    tour.press("Send invite");
    tour.rest(2.);
    asked(&tour, "planner", "\"request\":\"ship-friday\"");
    asked(
        &tour,
        "planner",
        "\"agenda\":\"Agree on the release date.\"",
    );
    // The window goes to the new meeting, which leads back to the letter.
    assert_eq!(tour.window.page, Page::Meetings);
    tour.see("Source email");
    tour.see("Agree on the release date.");
    tour.picture("cal-letter-meeting");
    tour.press("Source email");
    assert_eq!(tour.window.page, Page::Inbox);
    tour.see("Invite sent");
    tour.picture("cal-letter-sent");
    tour.press("Open meeting");
    assert_eq!(tour.window.page, Page::Meetings);
    tour.see("Source email");
}

/// BRF-01 and BRF-02: someone picks the sources, and the brief comes back.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_calendar_prepares_a_brief() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.press("Release review");
    tour.see("Geni will use this invitation");
    tour.press("Sources");
    tour.see("Sources for this meeting");
    tour.press("Can we ship on Friday?");
    tour.picture("cal-sources");
    tour.press("Update brief");
    tour.see("Agree on the release date");
    asked(&tour, "planner", "\"select\"");
    asked(&tour, "planner", "\"brief\"");
    tour.picture("cal-brief");
    // BRF-01: the meeting has a Geni conversation of its own beside it.
    tour.press("Ask Geni here");
    tour.see("Ask about this meeting…");
    tour.picture("cal-talk");
}

/// LIV-01 and LIV-05: the microphone starts after someone agrees, and only
/// the recap and its follow-ups stay.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_calendar_follows_a_live_meeting() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.account_says(Some(true));
    tour.press("Release review");
    tour.press("Start live support");
    tour.see("Cancel");
    tour.see("Input · Default microphone of this computer");
    assert!(tour.host.asked("start_meeting_capture").is_empty());
    tour.picture("cal-consent");
    press_beside(&mut tour, "Start live support", "Cancel");
    tour.see("Live support in progress");
    asked(&tour, "start_meeting_capture", "\"live\":true");
    tour.press("Open live meeting");
    tour.see("Let’s keep the release on Friday.");
    tour.press("Catch me up");
    tour.see("Leo fixes the export today.");
    tour.picture("cal-live");
    tour.press("Finish");
    tour.see("The release stays on Friday.");
    asked(&tour, "stop_meeting_capture", "");
    // Others read the recap, so the private question stays out of it.
    asked(&tour, "ask_meeting_geni", "\"apart\":true");
    tour.press("Save recap");
    tour.press("Transcript on this computer");
    tour.see("The export fix is ready for review.");
    tour.picture("cal-recap");
}

pub(super) fn change(tour: &Tour, change: fn(&mut State)) {
    change(&mut tour.host.work.lock().unwrap().calendar);
}

/// No text on the window asks for a plan or an account of Togle.
#[track_caller]
pub(super) fn asks_for_nothing(tour: &Tour) {
    let texts = tour.texts();
    let asks = [
        "Togle Pro",
        "waitlist",
        "sign in",
        "can’t check your account",
    ];
    let found = texts
        .iter()
        .find(|text| asks.iter().any(|words| text.contains(words)));
    assert_eq!(found, None, "{texts:#?}");
}

/// PLN notes: a meeting with a recording, private notes, a transcript and a
/// recap, before there is any AI account.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_calendar_takes_notes_without_live_ai() {
    let Some(mut tour) = begin() else {
        return;
    };
    change(&tour, |calendar| calendar.alone = true);
    tour.account_says(None);
    tour.press("Release review");
    tour.see("Start notes");
    tour.picture("notes-page");
    tour.press("Start notes");
    tour.see("Start meeting notes?");
    tour.see("Live AI stays off.");
    asks_for_nothing(&tour);
    tour.picture("notes-consent");
    assert!(tour.host.asked("start_meeting_capture").is_empty());
    press_beside(&mut tour, "Start notes", "Cancel");
    tour.see("Meeting notes in progress");
    asked(&tour, "start_meeting_capture", "\"live\":false");
    tour.press("Open live meeting");
    tour.see("Local notes · Default microphone");
    tour.see("Private notes on this device");
    asks_for_nothing(&tour);
    tour.picture("notes-running");
    tour.press("Transcript");
    tour.see("No live transcript");
    tour.press("Finish");
    tour.see("Write down what you agreed on.");
    tour.see("Write recap");
    // Nobody has to press anything: there is only this computer.
    tour.see("Writing the transcript");
    tour.see("The recording stays on this computer.");
    asks_for_nothing(&tour);
    tour.picture("notes-finished");
    tour.press("Transcript on this computer");
    tour.see("I’ll write the release notes.");
    assert!(tour.host.asked("transcribe_meeting_clip").is_empty());
    asks_for_nothing(&tour);
    tour.picture("notes-transcript");

    // Geni drafts the recap from it when an account comes later.
    change(&tour, |calendar| calendar.alone = false);
    tour.press("Draft with Geni");
    tour.see("The release stays on Friday.");
    asked(&tour, "ask_meeting_geni", "\"said_after\":0");
    tour.press("Save recap");
    tour.see("I’ll write the release notes.");
    tour.picture("notes-recap");
}

/// PLN live: one checked result goes along with private answers only, and the
/// meeting goes on with notes when the account stops working.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_calendar_shares_a_result_and_goes_on_with_notes() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.account_says(Some(true));
    tour.press("Release review");
    tour.press("Sources");
    // The list on the left has a longer name for this session.
    press_beside(&mut tour, "Storefront", "Storefront");
    tour.press("Update brief");
    tour.see("Agree on the release date");
    let session = "\"id\":11,\"kind\":\"agent\"";
    asked(&tour, "planner", session);
    tour.press("Start live support");
    tour.see("It stays out of the shared recap.");
    tour.press("Use “Storefront”");
    tour.see("The export fix is ready for review.");
    tour.picture("live-choice");
    press_beside(&mut tour, "Start live support", "Cancel");
    tour.press("Open live meeting");
    tour.see("Let’s keep the release on Friday.");
    tour.press("Latest result");
    asked(&tour, "ask_meeting_geni", session);
    tour.see("Leo fixes the export today.");
    tour.picture("live-result");

    // The plan ends during the call. The answers go on until it finishes.
    tour.account_says(Some(false));
    let before = tour.host.asked("ask_meeting_geni").len();
    tour.press("Catch me up");
    tour.rest(1.);
    assert_eq!(tour.host.asked("ask_meeting_geni").len(), before + 1);
    asks_for_nothing(&tour);
    tour.account_says(None);
    tour.press("Next steps");
    tour.rest(1.);
    assert_eq!(tour.host.asked("ask_meeting_geni").len(), before + 2);
    asks_for_nothing(&tour);

    change(&tour, |calendar| calendar.refused = true);
    tour.see("Live answers are unavailable. Your notes are safe.");
    tour.picture("live-stuck");
    tour.press("Continue with notes");
    tour.see("Local notes · Default microphone");
    asked(&tour, "start_meeting_capture", "\"live\":false");
    // What was said before is still there.
    tour.see("Let’s keep the release on Friday.");
    tour.picture("live-to-notes");
    tour.press("Finish");
    tour.see("Transcript on this computer");
}

/// PLN live: private answers belong to an account that includes them. An
/// account that doesn't gets the offer, and one that nobody can check now gets
/// another try. Both can go on with notes.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_calendar_checks_the_account_for_private_answers() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.press("Release review");
    tour.see("Start notes");
    asks_for_nothing(&tour);
    tour.press("Ask privately");
    tour.see("Join Pro waitlist");
    tour.see("You can keep taking notes for free.");
    tour.picture("answers-no");
    tour.press("Back to meeting");

    // Nobody can check it any more. That is no answer about a plan.
    tour.account_says(None);
    tour.press("Ask privately");
    tour.see("Togle can’t check your account right now.");
    tour.picture("answers-unknown");
    // The next try gets an answer. The meeting then offers live support.
    let work = tour.host.work.clone();
    work.lock().unwrap().plan.answers(Some(true));
    tour.press("Try again");
    tour.see("Your account includes live answers.");
    asked(&tour, "account_plan", "read");
    tour.picture("answers-yes");
    tour.press("Back to meeting");
    tour.press("Start live support");
    tour.see("Start live support?");

    // Without an answer the consent for live support starts nothing.
    tour.account_says(None);
    press_beside(&mut tour, "Start live support", "Cancel");
    tour.see("Togle can’t check your account right now.");
    assert!(tour.host.asked("start_meeting_capture").is_empty());
    tour.press("Back to meeting");

    // Notes start without one, and they go on whatever the account says.
    tour.press("Start notes");
    press_beside(&mut tour, "Start notes", "Cancel");
    tour.see("Meeting notes in progress");
    for answer in [Some(false), Some(true), None] {
        tour.account_says(answer);
        tour.see("Meeting notes in progress");
        asks_for_nothing(&tour);
    }
    assert!(tour.host.asked("ask_meeting_geni").is_empty());
}
