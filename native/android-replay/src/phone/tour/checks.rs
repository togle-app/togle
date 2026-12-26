//! The checks of the work email on the first made-up computer, and steps
//! through their page on Scheduled. The phone set them up. The other sources
//! belong to someone else.
use super::{Tour, sample::Work};
use crate::phone::{Operation, Update, checks::READ};
use anyhow::Result;
use serde_json::{Value, json};
use togle_session::{
    Service,
    github::Trouble,
    service_agents::{Candidate, Change, Report, Response, State},
};

const JOB: u64 = 21;
/// The schedule that someone else set up for Jira.
pub const OTHER: u64 = 23;

/// How that computer keeps the schedule.
#[derive(Clone, Copy)]
pub struct Kept {
    state: State,
    /// It rises with every change.
    version: u64,
    /// What the schedule is after the check that runs now, and how often
    /// someone still sees it running.
    after: Option<(State, u8)>,
    /// When the last check ended, in seconds before now.
    ago: i64,
    /// The phone may set up checks.
    allowed: bool,
    /// The phone may talk to the agent that reads the source.
    talks: bool,
    /// The computer slept through the last check.
    late: bool,
    /// A check of GitHub that found nothing out.
    trouble: Option<Trouble>,
    /// Nobody reaches the computer.
    gone: bool,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            state: State::Scheduled,
            version: 1,
            after: None,
            ago: 900,
            allowed: true,
            talks: false,
            late: false,
            trouble: None,
            gone: false,
        }
    }
}

impl Kept {
    fn becomes(&mut self, state: State) {
        self.state = state;
        self.version += 1;
    }

    fn checks(&mut self, after: State) {
        self.becomes(State::Checking);
        self.after = Some((after, 1));
    }

    /// Someone asks how it stands. A check ends soon after it started.
    fn goes_on(&mut self) {
        match &mut self.after {
            Some((_, more @ 1..)) => *more -= 1,
            Some((state, _)) => {
                let state = *state;
                (self.after, self.ago) = (None, 0);
                self.becomes(state);
            }
            None => {}
        }
    }

    fn change(&mut self, change: Change) {
        let stands = match self.state {
            State::Scheduled => State::Scheduled,
            _ => State::Paused,
        };
        match change {
            Change::Pause => self.becomes(State::Paused),
            Change::Resume => self.becomes(State::Scheduled),
            Change::Remove => self.becomes(State::Available),
            Change::CheckOnce => self.checks(stands),
            Change::Schedule => self.checks(State::Scheduled),
        }
    }

    pub fn agents(&self, grant: &str) -> Value {
        let target = json!({"job": JOB, "version": 1, "update": null});
        let agent = json!({
            "source": "Email · Work", "access": {"grant": grant, "target": target},
        });
        if self.talks {
            json!([agent])
        } else {
            json!([])
        }
    }

    /// How the Inbox reports the source.
    pub fn row(&self, now: i64) -> Value {
        let runs = self.state == State::Scheduled;
        let state = match self.state {
            State::Checking => "working",
            _ => "finished",
        };
        let (last, next) = match self.late {
            true => (now - 9000, now - 7200),
            false => (now - self.ago, now + 900),
        };
        json!({
            "source": "Email · Work", "service": "email", "state": state,
            "checked_at": last, "enabled": runs, "partial": false, "job": JOB,
            "next_at": runs.then_some(next), "paused": self.state == State::Paused,
            "held": true,
        })
    }

    /// The source that the computer reads through GitHub CLI.
    pub fn github(&self, now: i64) -> Option<Value> {
        let trouble = self.trouble?;
        Some(json!({
            "source": "GitHub · Work", "service": "github", "state": "failed",
            "checked_at": now - 9000, "enabled": true, "partial": false, "job": 28,
            "next_at": now + 900, "held": true,
            "github": {"repository": "northstar/storefront", "trouble": trouble},
        }))
    }

    fn offer(&self) -> String {
        format!("{:064x}", self.version)
    }

    fn report(&self, service: Service) -> Report {
        let mine = service == Service::Email;
        let state = if mine {
            self.state
        } else {
            State::ManagedElsewhere
        };
        Report {
            service,
            issued: 1,
            folder: "storefront".into(),
            timezone: "Europe/Berlin".into(),
            reading: false,
            choices: vec![Candidate {
                key: "a".repeat(64),
                offer: self.offer(),
                name: "work-codex · Codex".into(),
                remaining: Some(62),
                ready: true,
                state,
                checks: (mine && !matches!(state, State::Available | State::Reauthorize))
                    .then_some(JOB),
                job: Some(match service {
                    Service::Email => JOB,
                    _ => OTHER,
                }),
                github: None,
            }],
            reserve: 20,
            tools: Some(vec!["search_threads".into()]),
            cli: None,
        }
    }
}

/// Comes before the answers that all areas share. It hands back what it does
/// not answer.
pub fn answer(work: &mut Work, operation: Operation) -> Result<Result<Update>, Box<Operation>> {
    if let Operation::Project(host, _) = &operation
        && work.checks.gone
        && host == "studio-pc"
    {
        return Ok(Err(anyhow::anyhow!("The computer does not answer.")));
    }
    let Operation::ServiceSetup(query) = operation else {
        return Err(Box::new(operation));
    };
    let kept = &mut work.checks;
    let response = match &query.request.confirm {
        _ if !kept.allowed => Response::Denied,
        None => {
            if query.request.service == Service::Email {
                kept.goes_on();
            }
            Response::Options(kept.report(query.request.service))
        }
        Some(confirm) if confirm.offer != kept.offer() => Response::Changed,
        Some(confirm) => {
            kept.change(confirm.change);
            Response::Accepted(confirm.change)
        }
    };
    Ok(Ok(Update::ServiceSetup(query, response)))
}

/// SRC-02. A computer slept through a check, GitHub told another one nothing,
/// and then nobody reaches the computer. Nothing of it looks fine.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_checks_that_nobody_verified() {
    const REST: &str = "The latest status isn’t verified. The report from";
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let there = |tour: &Tour, words: &str| tour.texts().iter().any(|text| text.contains(words));
    // Today has the button that leads to Activity.
    let activity = |tour: &mut Tour, words: &str, name: &str| {
        tour.press("Close dialog");
        tour.rest(0.5);
        tour.press("Today");
        tour.rest(1.);
        tour.press("Ask Geni");
        tour.see("Temporary chat");
        tour.rest(1.);
        tour.press("Decisions");
        tour.see("Geni overview");
        tour.press("Activity");
        tour.see(words);
        tour.rest(1.);
        tour.picture(name);
        tour.press("Close dialog");
        tour.rest(0.5);
        tour.press("Close Ask Geni");
        tour.rest(0.5);
    };
    {
        let mut work = tour.work.lock().unwrap();
        work.checks.late = true;
        work.checks.trouble = Some(Trouble::NoAccess);
    }
    tour.rest(2.);
    tour.press("Inbox");
    tour.see("Can we ship on Friday?");
    tour.press("Check status");
    // The open Inbox asks its computers every five seconds.
    tour.rest(6.);
    tour.see("Overdue");
    tour.see("Last check failed");
    tour.see("Checks only read.");
    tour.rest(0.5);
    tour.picture("checks-late-list");
    tour.press("Work · Studio PC Email check status");
    tour.see(&format!("The check is overdue. {REST}"));
    tour.rest(0.5);
    tour.picture("checks-late");
    tour.press("All Inbox sources");
    tour.press("Work · Studio PC GitHub check status");
    tour.see("GitHub CLI · northstar/storefront");
    tour.see("GitHub CLI can’t open northstar/storefront.");
    tour.see(REST);
    tour.rest(0.5);
    tour.picture("checks-github");
    let late = "Studio PC · Check overdue";
    activity(&mut tour, late, "checks-late-activity");

    // Geni knows that an agent reads GitHub, and leads to its checks.
    tour.press("Ask Geni");
    tour.see("Temporary chat");
    tour.rest(1.);
    tour.tell("/github-agent");
    tour.rest(1.);
    assert!(!there(&tour, "No agent reads GitHub"));
    tour.see("Work GitHub checks");
    tour.picture("checks-from-geni");

    tour.press("Inbox");
    tour.see("Can we ship on Friday?");
    tour.press("Check status");
    tour.work.lock().unwrap().checks.gone = true;
    tour.rest(6.);
    tour.see("Offline");
    tour.picture("checks-offline-list");
    tour.press("Work · Studio PC Email check status");
    tour.see(&format!("Studio PC is offline. {REST}"));
    tour.see("Reconnect the original computer to check this source.");
    assert!(!there(&tour, "Manage this check on"));
    tour.rest(0.5);
    tour.picture("checks-offline");
    activity(&mut tour, "Studio PC · Offline", "checks-offline-activity");
}

/// SRC-09 and SRC-10. A phone ends the checks that it set up. A review of
/// them ends when the computer changes the schedule.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_background_checks() {
    const WORK: &str = "Work Email checks";
    const CHANGED: &str = "The source, access or schedule changed. Review the latest details.";
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let turn = |tour: &Tour, state| tour.work.lock().unwrap().checks.becomes(state);
    let there = |tour: &Tour, words: &str| tour.texts().iter().any(|text| text.contains(words));
    let confirmed = |tour: &Tour| {
        let asked = tour.asked("service setup studio-pc").into_iter();
        asked.filter(|one| one.contains("confirm")).count()
    };
    tour.rest(1.);
    tour.press("Tasks");
    tour.press("Scheduled");
    tour.see(WORK);
    tour.see("Summarize release changes");
    tour.rest(0.5);
    tour.picture("checks-list");
    // The search and the choice of a device limit them too.
    tour.press("Search tasks");
    tour.write("slack");
    tour.rest(0.5);
    tour.see("Work Slack checks");
    assert!(!there(&tour, WORK) && !there(&tour, "Summarize release changes"));
    tour.press("Search tasks");
    tour.press("Filter by device");
    tour.see("Filter schedules");
    tour.rest(0.5);
    tour.picture("checks-filters");
    tour.press("Device: All devices");
    tour.see("Studio PC");
    tour.picture("checks-devices");
    tour.press("VEGA");
    tour.see("No matching schedules");
    tour.press("Clear filters");
    tour.see(WORK);

    tour.press(WORK);
    tour.see("Weekdays at 9:00 AM · Europe/Berlin");
    tour.see("Remove agent");
    tour.rest(0.5);
    tour.picture("checks-page");
    tour.press("Check status");
    tour.see("All Inbox sources");
    tour.see("Pause checks");
    tour.rest(0.5);
    tour.picture("checks-status");
    tour.press("Close dialog");
    tour.rest(0.5);
    assert!(there(&tour, "Remove agent"));

    // The computer pauses the schedule while the review is open.
    tour.press("Remove agent");
    tour.see("Remove this background agent?");
    tour.see("Studio PC · storefront · work-codex");
    tour.rest(0.5);
    tour.picture("checks-review");
    // The phone looks at an open review again after a while, and not at once.
    let asked = tour.asked("service setup studio-pc").len();
    turn(&tour, State::Paused);
    tour.asks("service setup studio-pc", asked, READ);
    tour.see(CHANGED);
    tour.rest(0.5);
    tour.picture("checks-review-changed");
    tour.press("Cancel");
    tour.see("Paused");
    tour.rest(0.5);
    tour.picture("checks-paused");

    // It runs again and is paused once more, which this phone can't see. Its
    // computer refuses the old review.
    tour.press("Remove agent");
    tour.see("Studio PC · storefront · work-codex");
    assert_eq!(confirmed(&tour), 0);
    turn(&tour, State::Scheduled);
    turn(&tour, State::Paused);
    tour.press("Confirm removal");
    tour.see(CHANGED);
    assert_eq!(confirmed(&tour), 1);
    assert_eq!(tour.work.lock().unwrap().checks.state, State::Paused);
    tour.press("Cancel");
    tour.rest(2.);
    tour.press("Remove agent");
    tour.see("This ends only these Email checks for Work.");
    tour.press("Confirm removal");
    tour.see("Summarize release changes");
    tour.rest(1.);
    assert!(!there(&tour, WORK));
    assert_eq!(confirmed(&tour), 2);
    tour.picture("checks-removed");

    // Nobody ends the checks of someone else here.
    tour.press("Work Slack checks");
    tour.see("To remove this check, use the owning computer");
    tour.rest(0.5);
    assert!(!there(&tour, "Remove agent"));
    tour.picture("checks-fixed");
    tour.press("Back");
    tour.press("Work Calendar checks");
    tour.see("To remove this check, use the owning computer");
    tour.press("Check status");
    tour.see("All Calendar sources");
    tour.see("The check failed. The latest status isn’t verified. The report from");
    tour.rest(0.5);
    tour.picture("checks-calendar-status");
    tour.press("Close dialog");

    // The source stays connected, with its last report.
    tour.press("Inbox");
    tour.see("Can we ship on Friday?");
    tour.press("Check status");
    tour.press("Work · Studio PC Email check status");
    tour.see("Not scheduled");
    tour.rest(0.5);
    tour.picture("checks-ended-status");
    tour.press("Close dialog");
    tour.press("Calendar");
    tour.press("Check status");
    tour.press("Work · Studio PC Calendar check status");
    tour.see("All Calendar sources");
}

/// SRC-01, SRC-05 to SRC-07. "Check status" pauses and starts the checks that
/// this phone set up. Its computer refuses what no longer fits.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_check_status() {
    const EMAIL: &str = "Work · Studio PC Email check status";
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let there = |tour: &Tour, words: &str| tour.texts().iter().any(|text| text.contains(words));
    let sent = |tour: &Tour, change: &str| {
        let asked = tour.asked("service setup studio-pc").into_iter();
        let change = format!("\"change\":\"{change}\"");
        asked.filter(|one| one.contains(&change)).count()
    };
    tour.rest(1.);
    tour.press("Inbox");
    tour.see("Can we ship on Friday?");
    tour.press("Check status");
    tour.press(EMAIL);
    tour.see("Codex · work-codex");
    tour.see("Run on Studio PC · storefront");
    tour.see("62% remaining · 20% reserve");
    tour.rest(0.5);
    tour.picture("status-scheduled");
    tour.press("Pause checks");
    tour.see("Resume checks");
    tour.see("Paused");
    assert_eq!(sent(&tour, "pause"), 1);
    tour.rest(0.5);
    tour.picture("status-paused");
    tour.press("Check once");
    tour.see("This check runs now.");
    tour.picture("status-checking");
    tour.see("Resume checks");
    tour.rest(5.);
    assert!(!there(&tour, "This check runs now."));
    assert_eq!(sent(&tour, "check_once"), 1);
    assert_eq!(tour.work.lock().unwrap().checks.state, State::Paused);

    // The computer resumed and paused the schedule since. This phone can't see
    // that, and its press changes nothing.
    {
        let kept = &mut tour.work.lock().unwrap().checks;
        kept.becomes(State::Scheduled);
        kept.becomes(State::Paused);
    }
    tour.press("Resume checks");
    tour.see("The source, access or schedule changed. Review the latest details.");
    assert_eq!(tour.work.lock().unwrap().checks.state, State::Paused);
    tour.rest(0.5);
    tour.picture("status-changed");
    tour.press("Refresh review");
    tour.see("Resume checks");

    // The right ends. When it comes back, the original account is verified
    // before the schedule goes on.
    {
        let kept = &mut tour.work.lock().unwrap().checks;
        kept.allowed = false;
        kept.becomes(State::Reauthorize);
    }
    tour.press("Resume checks");
    tour.see("Allow background check setup on Studio PC to manage checks.");
    tour.rest(0.5);
    assert!(!there(&tour, "Check once") && !there(&tour, "Manage with Geni"));
    tour.picture("status-reports-only");
    tour.work.lock().unwrap().checks.allowed = true;
    tour.press("All Inbox sources");
    tour.press(EMAIL);
    tour.see("Verify again and schedule");
    tour.see("Setup access changed.");
    tour.rest(0.5);
    tour.picture("status-verify");
    tour.press("Verify again and schedule");
    tour.see("Pause checks");
    assert_eq!(sent(&tour, "schedule"), 1);

    // Someone else set these up, and an older host does not name a schedule.
    tour.press("All Inbox sources");
    tour.rest(0.5);
    tour.picture("status-list");
    tour.press("Work · Studio PC Jira check status");
    tour.see("Manage this check on the device that set it up.");
    tour.press("All Inbox sources");
    tour.press("Work · Studio PC Slack check status");
    tour.see("Manage this check on Studio PC.");
    assert!(!there(&tour, "Check once") && !there(&tour, "Inbox agent"));
    tour.press("Manage with Geni");
    tour.see("Manage my Slack checks on Studio PC");
}

/// The sheet leads to the agent of a source, where this phone may talk to it.
#[test]
#[ignore = "it draws pictures"]
fn tour_from_a_source_to_its_agent() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().checks.talks = true;
    tour.rest(1.);
    tour.press("Inbox");
    tour.see("Can we ship on Friday?");
    tour.press("Check status");
    tour.press("Work · Studio PC Email check status");
    tour.see("Open Work Inbox agent");
    tour.rest(0.5);
    tour.picture("status-agent");
    assert!(tour.asked("inbox studio-pc").is_empty());
    tour.press("Open Work Inbox agent");
    tour.see("Talk directly to the agent on Studio PC.");
    tour.rest(1.);
    tour.picture("status-agent-open");
    assert!(!tour.asked("inbox studio-pc").is_empty());
    // The same panel has the controls, and leads back to the whole Inbox.
    tour.press("Controls");
    tour.see("Review Email checks");
    tour.picture("status-agent-controls");
    tour.press("Chat");
    tour.see("Talk directly to the agent on Studio PC.");
    tour.press("Back to Inbox Geni");
    tour.see("What needs attention?");
}
