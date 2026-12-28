use super::*;
use crate::{
    made_up_host::Held,
    services::{found::tests::panel, tests::known},
};
use std::sync::Mutex;
use togle_native_terminal::pages::recover as words;
use togle_session::JobRun;

const TERMINAL: &str = "terminal of fixture in fixture";

/// The Email check of Work, which the panel knows as schedule 3.
const EMAIL: u64 = 3;
const NOTICE: &str = "Check the MCP sign-in for this profile.";

fn run(id: u64, state: JobState, notice: &str) -> JobRun {
    JobRun {
        id,
        at: 0,
        state,
        session: None,
        notice: Some(notice.to_owned()),
    }
}

fn schedule(panel: &mut ServicePanel) -> &mut ScheduledJob {
    let jobs = &mut panel.jobs.as_mut().unwrap().jobs;
    jobs.iter_mut().find(|job| job.id == EMAIL).unwrap()
}

/// A panel whose Email check failed, and the failure that someone sees.
fn failed() -> (ServicePanel, Failure) {
    let mut panel = panel();
    schedule(&mut panel).latest = Some(run(9, JobState::Failed, NOTICE));
    let failure = panel.recovery_of(EMAIL).unwrap().failure;
    (panel, failure)
}

/// The words of a refusal, or the profile and folder of the terminal.
fn goes(verdict: Result<ServiceDestination, &'static str>) -> String {
    match verdict {
        Ok(ServiceDestination::Setup { profile, folder }) => {
            format!("terminal of {profile} in {}", folder.display())
        }
        Ok(_) => "somewhere else".to_owned(),
        Err(words) => words.to_owned(),
    }
}

#[test]
fn a_failed_check_opens_its_own_profile_and_folder() {
    let (panel, failure) = failed();
    let one = panel.recovery_of(EMAIL).unwrap();
    assert_eq!(one.name(), "Work · Email");
    assert_eq!((one.open, one.retry), (true, Retry::Ready));
    assert_eq!(panel.recoveries(), [one]);
    assert_eq!(goes(panel.verdict(failure)), TERMINAL);
}

/// The account keeps one agent, so a later check changes nothing about it.
#[test]
fn a_newer_check_of_the_same_account_still_opens_its_terminal() {
    let (mut panel, failure) = failed();
    for state in [JobState::Failed, JobState::Working, JobState::Finished] {
        schedule(&mut panel).latest = Some(run(10, state, NOTICE));
        assert_eq!(goes(panel.verdict(failure)), TERMINAL, "{state:?}");
    }
    schedule(&mut panel).latest = None;
    assert_eq!(goes(panel.verdict(failure)), TERMINAL);
}

#[test]
fn a_replaced_profile_or_folder_opens_nothing() {
    let (mut panel, failure) = failed();
    schedule(&mut panel).schedule.profile = "claude:other".into();
    assert_eq!(goes(panel.verdict(failure)), REPLACED);
    let (mut panel, failure) = failed();
    schedule(&mut panel).schedule.folder = "elsewhere".into();
    assert_eq!(goes(panel.verdict(failure)), REPLACED);
}

#[test]
fn another_account_or_kind_of_job_opens_nothing() {
    let other = |change: &dyn Fn(&mut ScheduledJob)| {
        let (mut panel, failure) = failed();
        change(schedule(&mut panel));
        goes(panel.verdict(failure))
    };
    let another = other(&|job| job.schedule.title = "Email · Home · Codex".into());
    assert_eq!(another, OTHER, "another account");
    let slack = other(&|job| job.schedule.service = Some(Service::Slack));
    assert_eq!(slack, OTHER, "another service");
    let task = other(&|job| job.schedule.service = None);
    assert_eq!(task, OTHER, "a task");
    let meeting = other(&|job| job.schedule.meeting = Some(1));
    assert_eq!(meeting, OTHER, "the preparation of a meeting");
    let gone = other(&|job| job.id = 99);
    assert_eq!(gone, OTHER, "a removed schedule");
}

#[test]
fn an_account_that_changed_behind_its_profile_opens_nothing() {
    let (mut panel, failure) = failed();
    let changed = "The connected account changed. Review the CLI profile.";
    schedule(&mut panel).latest = Some(run(9, JobState::Failed, changed));
    assert_eq!(goes(panel.verdict(failure)), ACCOUNT);
    let one = panel.recovery_of(EMAIL).unwrap();
    assert_eq!((one.open, one.retry), (false, Retry::Never));
}

fn listed(panel: &ServicePanel, latest: JobRun) -> Reply {
    let mut jobs = panel.jobs.as_ref().unwrap().jobs.clone();
    jobs.iter_mut().find(|job| job.id == EMAIL).unwrap().latest = Some(latest);
    Reply::ScheduledJobs(known(jobs))
}

/// Presses "Open terminal" on the failure that the window shows, while the
/// computer answers with `reply`.
fn press(reply: impl Fn(&ServicePanel) -> Reply) -> (ServicePanel, Vec<String>, String) {
    let (mut panel, failure) = failed();
    let reply = reply(&panel);
    // One answer, for the one request.
    let reply = Mutex::new(Some(reply));
    let host = Held::start(move |_| reply.lock().unwrap().take());
    let (mut client, _window) = host.client();
    panel.recover(&mut client, Step::Terminal, failure);
    assert!(panel.take_terminal().is_none(), "nothing before the answer");
    host.hold(false);
    let (seen, end) = Held::until(|| {
        panel.applied(&client);
        panel.take_terminal()
    });
    assert_eq!(seen, failure);
    let end = goes(end);
    (panel, host.asked(), end)
}

#[test]
fn open_terminal_reads_the_schedules_again_and_sends_nothing() {
    let same = run(9, JobState::Failed, NOTICE);
    let (_, asked, end) = press(|panel| listed(panel, same.clone()));
    assert_eq!(end, TERMINAL);
    assert_eq!(asked, ["ScheduledJobs"]);

    // The check reads another account since the window last heard of it.
    let (panel, asked, end) = press(|panel| {
        let mut jobs = panel.jobs.as_ref().unwrap().jobs.clone();
        let job = jobs.iter_mut().find(|job| job.id == EMAIL).unwrap();
        job.schedule.title = "Email · Home · Codex".into();
        Reply::ScheduledJobs(known(jobs))
    });
    assert_eq!(end, OTHER);
    assert_eq!(asked, ["ScheduledJobs"]);
    let note = panel.recovery_of(EMAIL).unwrap().note;
    assert_eq!(note.as_deref(), Some(OTHER));

    let (_, _, end) = press(|_| Reply::Error("Busy.".into()));
    assert_eq!(end, SILENT);
}

fn working(id: u64) -> Reply {
    Reply::JobRun(run(id, JobState::Working, ""))
}

#[test]
fn retry_runs_the_check_once_and_shows_what_came_of_it() {
    let host = Held::start(|_| Some(working(10)));
    let (mut client, _window) = host.client();
    let (mut panel, failure) = failed();
    panel.recover(&mut client, Step::Retry, failure);
    panel.recover(&mut client, Step::Retry, failure);
    let one = panel.recovery_of(EMAIL).unwrap();
    assert_eq!(
        (one.retry, one.problem.as_str()),
        (Retry::Checking, CHECKING)
    );
    assert!(!one.open, "no terminal for a failure that is being checked");
    host.hold(false);
    Held::until(|| {
        panel.applied(&client);
        (!panel.changes.sends(None) && panel.changes.waits(EMAIL).is_none()).then_some(())
    });
    assert_eq!(host.asked(), ["RunScheduledJob"]);

    // The list still shows the old run, then the new one, then its failure.
    panel.settle_retries();
    assert_eq!(panel.recovery_of(EMAIL).unwrap().retry, Retry::Checking);
    schedule(&mut panel).latest = Some(run(10, JobState::Working, ""));
    panel.settle_retries();
    assert_eq!(panel.recovery_of(EMAIL).unwrap().retry, Retry::Checking);
    let offline = "The service was temporarily unavailable";
    schedule(&mut panel).latest = Some(run(10, JobState::Failed, offline));
    panel.settle_retries();
    let one = panel.recovery_of(EMAIL).unwrap();
    assert!(one.problem.starts_with(offline), "{}", one.problem);
    assert_eq!(one.retry, Retry::Ready);
    schedule(&mut panel).latest = Some(run(11, JobState::Finished, ""));
    assert_eq!(panel.recovery_of(EMAIL), None);
}

#[test]
fn retry_says_why_the_computer_refused() {
    let refusal = "Review this schedule on the computer.";
    let host = Held::start(move |_| Some(Reply::Error(refusal.into())));
    let (mut client, _window) = host.client();
    let (mut panel, failure) = failed();
    panel.recover(&mut client, Step::Retry, failure);
    host.hold(false);
    let one = Held::until(|| {
        panel.applied(&client);
        let one = panel.recovery_of(EMAIL).unwrap();
        (one.retry != Retry::Checking).then_some(one)
    });
    assert_eq!(one.problem, refusal);
    assert_eq!(one.retry, Retry::Ready);
}

#[test]
fn retry_waits_for_the_computer_and_ignores_an_old_failure() {
    let host = Held::start(|_| Some(working(11)));
    host.hold(false);
    let (mut client, _window) = host.client();
    let (mut panel, old) = failed();
    schedule(&mut panel).latest = Some(run(10, JobState::Failed, NOTICE));
    panel.recover(&mut client, Step::Retry, old);
    assert_eq!(panel.recovery_of(EMAIL).unwrap().retry, Retry::Ready);

    panel.offline = true;
    let one = panel.recovery_of(EMAIL).unwrap();
    assert_eq!((one.open, one.retry), (false, Retry::Blocked));
    panel.recover(&mut client, Step::Retry, one.failure);
    assert!(host.asked().is_empty());
}

#[test]
fn a_good_check_leads_to_its_agent_where_a_conversation_is_kept() {
    let mut panel = panel();
    schedule(&mut panel).latest = Some(run(9, JobState::Finished, ""));
    let none = Entry::Without(NO_CONVERSATION);
    assert_eq!(panel.account_entry(EMAIL), Some(none));
    let jobs = panel.jobs.as_mut().unwrap();
    jobs.account_terminals.insert(EMAIL);
    let Some(Entry::Open(failure)) = panel.account_entry(EMAIL) else {
        panic!("No way back");
    };
    assert_eq!(goes(panel.verdict(failure)), TERMINAL);
    // A failed check has its button beside what went wrong.
    schedule(&mut panel).latest = Some(run(10, JobState::Failed, NOTICE));
    assert_eq!(panel.account_entry(EMAIL), None);
}

#[test]
fn an_older_host_is_asked_for_no_terminal() {
    let (mut panel, failure) = failed();
    panel.older_host = true;
    let jobs = panel.jobs.as_mut().unwrap();
    jobs.account_terminals.insert(EMAIL);
    let one = panel.recovery_of(EMAIL).unwrap();
    assert_eq!((one.terminal, one.note.as_deref()), (false, Some(OLDER)));
    assert_eq!(goes(panel.verdict(failure)), OLDER);
    schedule(&mut panel).latest = Some(run(10, JobState::Finished, ""));
    assert_eq!(panel.account_entry(EMAIL), Some(Entry::Without(OLDER)));
}

/// Nothing is chosen for the person, also with a single mailbox. Their pick
/// goes to the host, and then the check runs.
#[test]
fn the_person_picks_the_mailbox_and_the_check_runs() {
    let (mut panel, _) = failed();
    let choice = LinkChoice {
        key: "first".into(),
        name: "ada@example.org".into(),
    };
    let link = SourceLink::Choose {
        offer: "shown".into(),
        choices: vec![choice],
    };
    let jobs = panel.jobs.as_mut().unwrap();
    jobs.source_links.insert(EMAIL, link);
    let one = panel.recovery_of(EMAIL).unwrap();
    assert_eq!(
        one.problem,
        "Choose the mailbox that Work · Email reads. Togle checks only that one."
    );
    let choose = one.choose.expect("A choice");
    assert!(choose.ready);
    let saved = "Codex saves check history in this profile. It can include email text.";
    assert_eq!(choose.keeps, Some(saved));
    let [(picked, name)] = &choose.choices[..] else {
        panic!("One mailbox: {:?}", choose.choices);
    };
    assert_eq!(name, "ada@example.org");

    let listed = panel.jobs.as_ref().unwrap().jobs.clone();
    let host = Held::start(move |action| {
        Some(match action {
            Action::ChooseSourceLink { offer, key, .. } => {
                assert_eq!((offer.as_str(), key.as_str()), ("shown", "first"));
                Reply::SourceLink(None)
            }
            Action::ScheduledJobs => Reply::ScheduledJobs(known(listed.clone())),
            Action::RunScheduledJob { id, .. } => {
                assert_eq!(id, EMAIL);
                working(10)
            }
            _ => Reply::Error("Not part of this test.".into()),
        })
    });
    let (mut client, _window) = host.client();
    panel.recover(&mut client, Step::Choose(*picked), one.failure);
    host.hold(false);
    let asked = ["ChooseSourceLink", "ScheduledJobs", "RunScheduledJob"];
    Held::until(|| {
        panel.applied(&client);
        (host.asked().len() == asked.len()).then_some(())
    });
    assert_eq!(host.asked(), asked);
}

#[test]
fn a_failed_check_offers_only_a_terminal_that_exists() {
    let (mut panel, _) = failed();
    let one = panel.recovery_of(EMAIL).unwrap();
    assert!(!one.terminal);
    let one = [one];
    assert_eq!(words::ways(&one), "Retry the check.");
    assert_eq!(words::behind(&one), "This check ran in the background.");
    assert_eq!(words::waiting(&one), None);
    let jobs = panel.jobs.as_mut().unwrap();
    jobs.account_terminals.insert(EMAIL);
    let one = [panel.recovery_of(EMAIL).unwrap()];
    assert!(one[0].terminal && one[0].open);
    assert_eq!(words::ways(&one), "Open a terminal or retry the check.");
    assert_eq!(words::behind(&one), words::BACKGROUND);
}
