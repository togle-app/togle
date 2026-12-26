use super::*;
use crate::services::{
    found::tests::{found_by, item, panel},
    group::Known,
};
use togle_native_terminal::pages::jobs::check_times;
use togle_session::group_reports::CheckStatus;

fn worker() -> AgentProfile {
    AgentProfile {
        provider: Provider::Codex,
        id: "fixture".into(),
        name: "Work".into(),
    }
}

/// A paired computer that reads Jira for another account.
fn paired(panel: &mut ServicePanel, away: bool) {
    let check = CheckStatus {
        source: "Jira · Home".into(),
        service: Service::Jira,
        state: Some(JobState::Failed),
        checked_at: Some(100),
        enabled: true,
        next_at: None,
        partial: false,
        assignment: 0,
        job: Some(7),
        paused: false,
        github: None,
        held: true,
    };
    let known = Known {
        name: "VEGA".into(),
        checks: vec![check],
        away,
        scope: "scope".into(),
    };
    panel.group.known.insert("vps".into(), known);
}

#[test]
fn scheduled_lists_the_checks_of_paired_computers_and_cannot_end_them() {
    let mut inbox = panel();
    paired(&mut inbox, true);
    // Nothing is scheduled without a next check.
    assert!(inbox.away_checks(false).is_empty());
    let known = inbox.group.known.get_mut("vps").unwrap();
    known.checks[0].next_at = Some(1_790_000_000);
    let listed = inbox.away_checks(false);
    let [plan] = listed.as_slice() else {
        panic!("one source is scheduled");
    };
    assert_eq!(plan.title, "Home Jira checks");
    assert!(plan.active && !plan.runnable && !plan.editable && plan.access.is_some());
    assert!(plan.checks.as_ref().unwrap().fixed.is_some());
    assert!(inbox.away_checks(true).is_empty());
    let known = inbox.group.known.get_mut("vps").unwrap();
    (known.checks[0].enabled, known.checks[0].next_at) = (false, None);
    assert!(inbox.away_checks(false).is_empty());
    // Paused checks stay on the list until someone ends them.
    inbox.group.known.get_mut("vps").unwrap().checks[0].paused = true;
    assert!(!inbox.away_checks(false)[0].active);
}

fn open(panel: &mut ServicePanel, calendar: bool, account: Option<&str>) -> Shown {
    panel.open_status(calendar, account.map(str::to_owned));
    panel.status.take().unwrap()
}

fn page_of(panel: &ServicePanel, shown: &Shown, workers: &[&AgentProfile]) -> Status {
    let rows = panel.source_rows(shown.calendar);
    panel.status_page(shown, &rows, workers)
}

/// The dialog on the source at this place in the list.
fn source_of(panel: &ServicePanel, mut shown: Shown, at: usize) -> Details {
    let rows = panel.source_rows(shown.calendar);
    shown.selected = Some(ServicePanel::listed(&shown, &rows)[at].key.clone());
    let worker = worker();
    let Body::Source(details) = page_of(panel, &shown, &[&worker]).body else {
        panic!("no source");
    };
    *details
}

fn places(status: &Status) -> Vec<(&str, &str)> {
    let Body::List(rows) = &status.body else {
        panic!("no list");
    };
    rows.iter()
        .map(|row| (row.name.as_str(), row.place.as_str()))
        .collect()
}

#[test]
fn the_sources_of_one_account_show_until_someone_asks_for_all() {
    let mut inbox = panel();
    paired(&mut inbox, false);
    let shown = open(&mut inbox, false, Some("Work"));
    let status = page_of(&inbox, &shown, &[]);
    assert_eq!(status.area, "Inbox");
    assert!(!status.back);
    assert_eq!(
        places(&status),
        [
            ("Email", "Work · This computer"),
            ("Slack", "Work · This computer")
        ]
    );
    let shown = open(&mut inbox, false, None);
    let all = page_of(&inbox, &shown, &[]);
    assert_eq!(places(&all).len(), 3);
    assert_eq!(places(&all)[2], ("Jira", "Home · VEGA"));
    // The calendar has its own sources.
    let shown = open(&mut inbox, true, None);
    let calendar = page_of(&inbox, &shown, &[]);
    assert_eq!(
        places(&calendar),
        [("Calendar", "Calendar · This computer")]
    );
    let shown = open(&mut inbox, false, Some("Nobody"));
    assert!(matches!(
        page_of(&inbox, &shown, &[]).body,
        Body::Nothing(_)
    ));
}

#[test]
fn a_source_says_what_the_last_check_brought() {
    let mut inbox = panel();
    found_by(&mut inbox.inbox, 3, 100, vec![item("One")]);
    inbox.jobs.as_mut().unwrap().jobs[0].latest = Some(togle_session::JobRun {
        id: 1,
        at: 100,
        state: JobState::Failed,
        session: None,
        notice: None,
    });
    let shown = open(&mut inbox, false, None);
    let details = source_of(&inbox, shown, 0);
    assert!(details.source.found.starts_with("1 item · "));
    assert_eq!(details.source.next, "Last check failed");
    let warning = details.warning.unwrap();
    let old = "The check failed. The latest status isn’t verified. The report from ";
    assert!(warning.starts_with(old), "{warning}");
    let facts: Vec<_> = details.facts.iter().map(|fact| fact.0).collect();
    assert_eq!(facts, ["Last update", "Last check", "Next check"]);
    assert_eq!(details.agent.as_deref(), Some("Open Work Inbox agent"));
    let shown = open(&mut inbox, false, None);
    let slack = source_of(&inbox, shown, 1);
    assert_eq!(slack.source.found, "No report yet");
}

/// The computer slept through the check of one source.
#[test]
fn a_check_that_never_ran_is_overdue_everywhere() {
    let mut inbox = panel();
    found_by(&mut inbox.inbox, 3, 100, vec![item("One")]);
    let job = &mut inbox.jobs.as_mut().unwrap().jobs[0];
    (job.enabled, job.next_at) = (true, Some(100));
    let run = |id, state| togle_session::JobRun {
        id,
        at: 100,
        state,
        session: None,
        notice: None,
    };
    job.latest = Some(run(1, JobState::Finished));
    let shown = open(&mut inbox, false, None);
    let details = source_of(&inbox, shown, 0);
    assert!(details.source.next.starts_with("Overdue · "));
    assert!(
        details
            .warning
            .unwrap()
            .starts_with("The check is overdue.")
    );
    let card = &inbox.checks(false)[0];
    assert_eq!((card.state.as_str(), card.next.as_ref()), ("Overdue", None));
    assert_eq!(
        inbox.own_readers().unwrap()[0].standing,
        crate::services::Standing::Late
    );
    // The host runs it once and moves on to the next time.
    let job = &mut inbox.jobs.as_mut().unwrap().jobs[0];
    job.next_at = Some(Utc::now().timestamp() + 3600);
    job.latest = Some(run(2, JobState::Finished));
    let shown = open(&mut inbox, false, None);
    assert_eq!(source_of(&inbox, shown, 0).warning, None);
    assert_eq!(
        inbox.own_readers().unwrap()[0].standing,
        crate::services::Standing::Ready
    );
}

#[test]
fn a_paired_source_is_managed_on_its_own_computer() {
    let mut inbox = panel();
    paired(&mut inbox, false);
    let shown = open(&mut inbox, false, Some("Home"));
    let details = source_of(&inbox, shown, 0);
    let Control::Reason(words) = &details.control else {
        panic!("someone can change it here");
    };
    assert_eq!(words, "Manage this check on the device that set it up.");
    // It names the time of its report. When the check failed isn't known here.
    let warning = details.warning.unwrap();
    let old = "The check failed. The latest status isn’t verified. The report from ";
    assert!(warning.starts_with(old), "{warning}");
    let last = details.facts.iter().find(|fact| fact.0 == "Last check");
    assert_eq!(last.map(|fact| fact.1.as_str()), Some("Failed"));
    paired(&mut inbox, true);
    let shown = open(&mut inbox, false, Some("Home"));
    let Control::Reason(words) = source_of(&inbox, shown, 0).control else {
        panic!("someone can change it here");
    };
    assert_eq!(
        words,
        "Reconnect the original computer to check this source."
    );
}

#[test]
fn a_codex_agent_offers_what_its_review_allows() {
    let mut inbox = panel();
    let review = |state, ready, remaining| {
        let candidate = Candidate {
            key: "a".repeat(64),
            offer: "b".repeat(64),
            name: "Work · Codex".into(),
            remaining,
            ready,
            state,
            checks: None,
            job: None,
            github: None,
        };
        Review {
            report: Some(Report {
                service: Service::Email,
                issued: 1,
                folder: "fixture".into(),
                timezone: "Europe/Berlin".into(),
                reading: false,
                choices: vec![candidate],
                reserve: 20,
                tools: Some(vec!["search_threads".into()]),
                cli: None,
            }),
            ..Review::asked(3)
        }
    };
    let checks = |inbox: &mut ServicePanel, review| {
        let mut shown = open(inbox, false, None);
        shown.review = Some(review);
        let Control::Checks(checks) = source_of(inbox, shown, 0).control else {
            panic!("no controls");
        };
        *checks
    };
    let scheduled = checks(&mut inbox, review(State::Scheduled, true, Some(80)));
    assert_eq!(scheduled.tool, "Codex · Work");
    assert_eq!(scheduled.primary, Some(("Pause checks".into(), true)));
    assert!(scheduled.once);
    assert_eq!(
        scheduled.reading.as_deref(),
        Some("80% remaining · 20% reserve")
    );
    assert_eq!(
        scheduled.cadence,
        Some(("Weekdays at 9:00 AM".into(), "Europe/Berlin".into()))
    );
    let low = checks(&mut inbox, review(State::Paused, false, Some(5)));
    assert_eq!(low.primary, Some(("Resume checks".into(), false)));
    assert!(!low.once);
    assert_eq!(
        low.problem.as_deref(),
        Some("Wait for the Codex allowance to rise above the 20% reserve.")
    );
    let unread = checks(&mut inbox, review(State::Available, false, None));
    assert_eq!(
        unread.primary,
        Some(("Check now and schedule".into(), false))
    );
    assert_eq!(
        unread.problem.as_deref(),
        Some("A current Codex subscription reading is required.")
    );
}

#[test]
fn an_agent_without_a_verified_allowance_checks_once() {
    let mut inbox = panel();
    let claude = AgentProfile {
        provider: Provider::Claude,
        id: "work".into(),
        name: "Work".into(),
    };
    let mut shown = open(&mut inbox, false, None);
    let rows = inbox.source_rows(false);
    shown.selected = Some(rows[1].key.clone());
    let Body::Source(details) = page_of(&inbox, &shown, &[&claude]).body else {
        panic!("no source");
    };
    let Control::Checks(checks) = details.control else {
        panic!("no controls");
    };
    assert_eq!(checks.cadence, None);
    assert_eq!(checks.primary, None);
    assert!(checks.once);
    // Without the tool there is nothing to run.
    let Body::Source(details) = page_of(&inbox, &shown, &[]).body else {
        panic!("no source");
    };
    assert!(matches!(details.control, Control::Reason(_)));
}

#[test]
fn browsing_the_sources_shows_no_message() {
    let mut inbox = panel();
    let mut letter = item("Secret subject");
    letter.sender = Some("Maya".into());
    letter.draft = Some("Private draft".into());
    found_by(&mut inbox.inbox, 3, 100, vec![letter]);
    let shown = open(&mut inbox, false, None);
    let Body::List(rows) = page_of(&inbox, &shown, &[]).body else {
        panic!("no list");
    };
    for row in rows {
        for words in [row.name, row.place, row.found, row.next] {
            for private in ["Secret", "Maya", "Private"] {
                assert!(!words.contains(private), "{words}");
            }
        }
    }
    // Looking starts no review and no run.
    assert!(shown.review.is_none());
}

#[test]
fn an_old_review_offers_nothing_until_it_is_read_again() {
    let mut inbox = panel();
    let mut shown = open(&mut inbox, false, None);
    shown.review = Some(Review {
        at: Instant::now() - REVIEW,
        ..Review::asked(3)
    });
    let Control::Stale(words) = source_of(&inbox, shown, 0).control else {
        panic!("the old review still offers something");
    };
    assert_eq!(words, EXPIRED);
    assert_eq!(REVIEW, Duration::from_secs(300));
}

#[test]
fn calendar_checks_keep_their_own_cadence() {
    assert_eq!(check_times(Service::Calendar), "Every 30 minutes");
    assert_eq!(check_times(Service::Email), "Weekdays at 9:00 AM");
}

/// A profile can have two offers for GitHub. "Check once" and the other
/// buttons stay with the source that the check reads.
#[test]
fn a_change_never_moves_a_check_to_another_source() {
    let offer = |letter: &str, github: Option<&str>| Candidate {
        key: letter.repeat(64),
        offer: letter.repeat(64),
        name: match github {
            Some(repository) => Candidate::through_github("Work · Codex", repository),
            None => "Work · Codex".into(),
        },
        remaining: Some(80),
        ready: true,
        state: State::Available,
        checks: None,
        job: None,
        github: github.map(str::to_owned),
    };
    let through = |repository: &str| GithubSource {
        repository: repository.into(),
        trouble: None,
    };
    let mut report = Report {
        service: Service::Github,
        issued: 1,
        folder: "fixture".into(),
        timezone: "Europe/Berlin".into(),
        reading: false,
        choices: vec![
            offer("a", None),
            offer("b", Some("northstar/site")),
            offer("c", Some("northstar/storefront")),
        ],
        reserve: 20,
        tools: None,
        cli: None,
    };
    let worker = worker();
    for _ in 0..2 {
        let found = |source: Option<GithubSource>| {
            let one = candidate(&report, &worker, source.as_ref());
            one.map(|one| one.key.clone())
        };
        assert_eq!(found(None), Some("a".repeat(64)));
        assert_eq!(found(Some(through("northstar/site"))), Some("b".repeat(64)));
        assert_eq!(
            found(Some(through("northstar/storefront"))),
            Some("c".repeat(64))
        );
        // A repository that the host no longer offers has no buttons.
        assert_eq!(found(Some(through("northstar/old"))), None);
        // The order of the offers doesn’t matter.
        report.choices.reverse();
    }
}

/// Hermes keeps every tool of its connections, and an older host limits
/// nobody. The dialog says so before someone presses "Check once".
#[test]
fn a_check_that_can_do_more_than_read_says_so() {
    use togle_session::reading::{OLDER, promise};
    let words = |inbox: &mut ServicePanel, agent: &AgentProfile, at: usize| {
        let mut shown = open(inbox, false, None);
        let rows = inbox.source_rows(false);
        shown.selected = Some(rows[at].key.clone());
        let page = page_of(inbox, &shown, &[agent]);
        let only = page.foot.starts_with("Checks only read.");
        let Body::Source(details) = page.body else {
            panic!("no source");
        };
        let Control::Checks(checks) = details.control else {
            panic!("no controls");
        };
        (only, checks.warning)
    };
    let mut inbox = panel();
    let hermes = AgentProfile {
        provider: Provider::Hermes,
        id: "work".into(),
        name: "Work".into(),
    };
    let claude = AgentProfile {
        provider: Provider::Claude,
        ..hermes.clone()
    };
    assert_eq!(words(&mut inbox, &claude, 1), (true, None));
    inbox.jobs.as_mut().unwrap().limits = false;
    assert_eq!(
        words(&mut inbox, &claude, 1),
        (false, Some(OLDER.to_owned()))
    );
    let jobs = inbox.jobs.as_mut().unwrap();
    jobs.limits = true;
    jobs.jobs[1].schedule.profile = hermes.schedule_key();
    assert_eq!(
        words(&mut inbox, &hermes, 1),
        (false, Some(promise(Provider::Hermes).to_owned()))
    );
    // The list promises only what holds for all of its sources.
    let shown = open(&mut inbox, false, None);
    let page = page_of(&inbox, &shown, &[&hermes]);
    assert!(!page.foot.contains("only read"), "{}", page.foot);
}
