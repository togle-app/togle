use super::{ListedCalendar, Source, names};
use crate::services::{
    CalendarVisibility, ServicePanel, SharedStep,
    group::Group,
    tests::{known, source},
};
use std::time::{Duration, Instant};
use togle_session::{
    JobRun, JobState, ScheduledJob, Service,
    group_reports::{Page, Report},
    planner::{
        Keeper,
        direct::{DirectCalendar, DirectState, DirectView},
    },
};

const NOW: i64 = 1_797_872_400;

fn agent(id: u64, title: &str) -> ScheduledJob {
    let mut job = source(id, Service::Calendar);
    job.schedule.title = title.into();
    job.schedule.profile = "codex:work".into();
    job
}

fn run(state: JobState) -> JobRun {
    serde_json::from_value(serde_json::json!({
        "id": 9, "at": NOW, "state": state, "session": null, "notice": null
    }))
    .unwrap()
}

/// What another computer shares: a meeting that it could prepare, and how its
/// last check went.
fn shared(at: Instant) -> Group {
    let list = serde_json::json!({
        "items": [{
            "key": "standup", "title": "Team standup", "source": "Calendar · Work",
            "when": "Today", "calendar": 3, "start": NOW, "minutes": 15,
            "prepare": {
                "meeting": 4, "version": 2, "grant": "a".repeat(32), "working": false
            },
        }],
        "checks": [{
            "source": "Calendar · Work", "service": "calendar", "state": "finished",
            "checked_at": NOW, "enabled": true, "next_at": null, "partial": false,
        }],
        "today": "2026-12-21", "timezone": "UTC",
    });
    let report = Report::Meetings(serde_json::from_value(list).unwrap());
    Group::sample(Page::Meetings, "vega", "VEGA", report, at)
}

fn panel(jobs: Vec<ScheduledJob>) -> ServicePanel {
    let mut panel = ServicePanel {
        jobs: Some(known(jobs)),
        ..Default::default()
    };
    // Nothing comes from the file of this computer.
    panel.calendar.visibility = Some(CalendarVisibility::default());
    panel
}

fn find<'a>(rows: &'a [ListedCalendar], account: &str) -> &'a ListedCalendar {
    let mut rows = rows.iter();
    rows.find(|row| row.account == account)
        .unwrap_or_else(|| panic!("{account} is not listed"))
}

#[test]
fn an_agent_is_known_by_its_account_and_two_of_one_account_by_their_whole_titles() {
    let jobs = [
        agent(3, "Calendar · Work"),
        agent(4, "Calendar · Personal"),
        agent(5, "Calendar · Home · Codex"),
        agent(6, "Calendar · Home · Claude Code"),
        agent(7, "Calendar · Home · Codex"),
    ];
    let names: Vec<_> = names(jobs.iter()).into_values().collect();
    assert_eq!(names[..2], ["Work", "Personal"]);
    // Every one of them has a name of its own.
    let mut rest = names[2..].to_vec();
    rest.sort();
    rest.dedup();
    assert_eq!(rest.len(), 3, "{names:?}");
    assert!(rest.iter().any(|name| name.contains("Claude Code")));
}

#[test]
fn the_list_has_every_calendar_with_what_is_in_its_way() {
    let mut late = agent(3, "Calendar · Work");
    late.latest = Some(run(JobState::Failed));
    let mut busy = agent(4, "Calendar · Personal");
    busy.latest = Some(run(JobState::Working));
    let mut panel = panel(vec![late, busy, source(8, Service::Email)]);
    panel.calendar.direct = DirectView {
        calendars: vec![
            DirectCalendar {
                keeper: Keeper::Google,
                state: DirectState::Connected,
                configured: true,
                account: Some("alex@northstar.example".into()),
                synced_at: Some(NOW),
                problem: Some("Sign in again".into()),
            },
            DirectCalendar {
                keeper: Keeper::Outlook,
                state: DirectState::Off,
                configured: false,
                account: None,
                synced_at: None,
                problem: None,
            },
        ],
        ..Default::default()
    };
    panel.group = shared(Instant::now());
    if let Some(hides) = &mut panel.calendar.visibility {
        hides.hide_agent(4, true);
    }

    let rows = panel.listed_calendars(&[]);
    let accounts: Vec<_> = rows.iter().map(|row| row.account.as_str()).collect();
    assert_eq!(
        accounts,
        ["Work", "Personal", "Google", "Work · VEGA", "Togle"]
    );
    let work = find(&rows, "Work");
    assert_eq!(work.source, Source::Agent(3));
    assert_eq!(work.trouble.as_deref(), Some("Work · Last check failed"));
    let route = work.route.as_ref().unwrap();
    assert!(!route.ready() && route.access == "Read only");
    let personal = find(&rows, "Personal");
    assert!(personal.hidden && personal.checking && personal.trouble.is_none());
    let google = find(&rows, "Google");
    assert_eq!(google.place, "alex@northstar.example");
    assert_eq!(google.trouble.as_deref(), Some("Google · Sign in again"));
    let vega = find(&rows, "Work · VEGA");
    assert_eq!(vega.host.as_deref(), Some("VEGA"));
    assert!(vega.trouble.is_none() && !vega.hidden);

    // The computer goes offline. Its calendar stays in the list and says so.
    for known in panel.group.known.values_mut() {
        known.away = true;
    }
    let rows = panel.listed_calendars(&[]);
    assert_eq!(
        find(&rows, "Work · VEGA").trouble.as_deref(),
        Some("Work · VEGA is offline")
    );
}

#[test]
fn what_a_computer_said_last_stays_until_it_says_something_else() {
    let mut panel = panel(Vec::new());
    assert!(!panel.has_calendars());
    let old = Instant::now().checked_sub(Duration::from_secs(60 * 60));
    let Some(old) = old else {
        // This computer started less than an hour ago.
        return;
    };
    panel.group = shared(old);
    assert!(panel.has_calendars());
    // Nobody is told that something is wrong while the next answer comes.
    assert!(panel.calendar_notes().is_empty());
    let event = {
        let calendars = panel.calendars();
        assert_eq!(calendars.shared.len(), 1);
        assert_eq!(calendars.shared[0].title, "Team standup");
        calendars.shared[0].event.clone()
    };
    assert!(panel.current_shared(&event));
    let meeting = panel.shared_meeting(&event).unwrap();
    assert_eq!((meeting.host.as_str(), meeting.minutes), ("VEGA", Some(15)));
    assert_eq!(meeting.step, SharedStep::Able);

    // Someone hides that calendar here.
    if let Some(hides) = &mut panel.calendar.visibility {
        hides.hide_shared("scope-vega", 3, true);
    }
    assert!(!panel.current_shared(&event));
    assert!(panel.listed_calendars(&[])[0].hidden);
}

#[test]
fn the_clock_has_a_zone_before_the_host_said_one() {
    let mut fresh = ServicePanel::default();
    fresh.calendar.visibility = Some(CalendarVisibility::default());
    let here = togle_native_host::time_zone();
    assert_eq!(fresh.calendars().clock.zone, here);
    let mut jobs = known(Vec::new());
    jobs.timezone = "Europe/Berlin".into();
    fresh.jobs = Some(jobs);
    let zone = fresh.calendars().clock.zone;
    assert_eq!(zone, chrono_tz::Europe::Berlin);
}
