use super::*;
use crate::made_up_host::Held;
use serde_json::json;
use togle_native_terminal::pages::jobs::PlanState;

/// 2026-09-11 14:30 UTC, a Friday.
const RUN: i64 = 1_789_137_000;

fn job(id: u64, title: &str, enabled: bool, next: Option<i64>) -> serde_json::Value {
    json!({
        "id": id, "version": 2, "enabled": enabled, "next_at": next,
        "latest": null,
        "schedule": {
            "title": title, "instructions": title, "profile": "work",
            "folder": "shop", "first_day": "2026-09-18", "time": "16:30",
            "timezone": "Europe/Berlin", "repeat": "once", "weekly": true,
        },
    })
}

fn panel() -> JobPanel {
    let run = |id: u64, state: &str, notice: Option<&str>| json!({"id": id, "at": RUN, "state": state, "session": null, "notice": notice});
    let mut weekly = job(1, "Summarize builds", true, Some(RUN + 7 * 86_400));
    weekly["latest"] = run(8, "finished", None);
    let mut done = job(3, "Check the form", true, None);
    done["latest"] = run(6, "skipped", Some("A live meeting was in progress."));
    let report: ScheduledJobs = serde_json::from_value(json!({
        "jobs": [weekly, job(2, "Review the queue", false, Some(RUN + 86_400)), done],
        "today": "2026-09-15", "timezone": "Europe/Berlin",
        "schedule_removal": true, "follow_ups": true,
        "history": {"1": [run(2, "finished", None), run(5, "failed", None)]},
        "past_jobs": {"9": "Old report"},
        "manual_runs": [5],
        "run_tasks": {"2": 40},
    }))
    .unwrap();
    let mut report = report;
    report.history.insert(
        9,
        vec![serde_json::from_value(run(4, "finished", None)).unwrap()],
    );
    let mut panel = JobPanel::default();
    panel.take(report);
    panel
}

#[test]
fn the_report_of_this_computer_becomes_the_parts_of_scheduled() {
    let plans = panel().plans();
    let parts: Vec<_> = plans
        .iter()
        .map(|plan| (plan.title.as_str(), plan.state()))
        .collect();
    assert_eq!(
        parts,
        [
            ("Summarize builds", PlanState::Active),
            ("Review the queue", PlanState::Paused),
            ("Check the form", PlanState::Completed),
            ("Old report", PlanState::Completed),
        ]
    );
    let weekly = &plans[0];
    assert_eq!(weekly.cadence, Cadence::Weekly);
    assert_eq!(weekly.next.as_deref(), Some("2026-09-18"));
    assert_eq!(weekly.timing(true), "Every Friday · 16:30 Europe/Berlin");
    assert_eq!(weekly.computer, "This computer");
    assert!(weekly.editable && weekly.runnable);
    // The newest run comes first, and each says how it started.
    let runs: Vec<_> = weekly
        .runs
        .iter()
        .map(|run| (run.key.as_str(), run.state, run.scheduled, run.task))
        .collect();
    assert_eq!(
        runs,
        [
            ("8", RunState::Ready, Some(true), None),
            ("5", RunState::Failed, Some(false), None),
            ("2", RunState::Ready, Some(true), Some(40)),
        ]
    );
    assert_eq!(weekly.runs[0].when, "2026-09-11 16:30");
    assert!(weekly.runs[0].follow_up && !weekly.runs[1].follow_up);
    assert_eq!(weekly.runs[1].summary, "The run failed.");
    assert_eq!(plans[2].runs[0].summary, "A live meeting was in progress.");
    // What was removed can only be read.
    assert!(!plans[3].editable && !plans[3].runnable);
}

#[test]
fn a_paused_schedule_says_when_its_agent_can_not_start_by_itself() {
    let mut panel = panel();
    let blocked = |panel: &JobPanel| -> Vec<_> {
        let plans = panel.plans().into_iter();
        plans.map(|plan| plan.blocked).collect()
    };
    assert_eq!(blocked(&panel), [None, None, None, None]);
    // Togle can't read what a Claude account has left.
    let mut report = panel.report.take().unwrap();
    for job in &mut report.jobs {
        job.schedule.profile = "claude:work".into();
    }
    panel.take(report);
    let why = Some(NEEDS_READING.to_owned());
    assert_eq!(
        blocked(&panel),
        [None, why, None, None],
        "one runs, one is over"
    );
}

#[test]
fn a_long_report_shows_its_start() {
    let text = "word ".repeat(200);
    let short = shortened(&text);
    assert!(short.ends_with("word…"));
    assert!(short.chars().count() <= REPORT + 1);
    assert_eq!(shortened("  Done.  "), "Done.");
}

/// Runs frames until the host has said everything.
fn settled(panel: &mut JobPanel, client: &Client) {
    Held::until(|| {
        panel.answered(client);
        let reads = panel.plans().iter().any(|plan| plan.reading);
        (!panel.waiting() && !reads).then_some(())
    });
}

#[test]
fn words_make_one_schedule_and_stay_known_until_the_host_has_it() {
    let host = Held::start(|action| {
        let Action::SaveScheduledJob { id, .. } = action else {
            return None;
        };
        let saved = job(id.unwrap_or(7), "Check the logs", true, Some(RUN));
        Some(Reply::ScheduledJob(serde_json::from_value(saved).unwrap()))
    });
    let (mut client, _window) = host.client();
    let mut panel = panel();
    panel.cache.starters = vec![("work".into(), "Codex".into())];
    panel.cache.folder = "shop".into();
    let wish = |asker| Wish {
        asker,
        words: "Check the logs every day at 9 AM".into(),
        details: String::new(),
        account: TaskAccount::Work,
        on: Some(TaskDevice::Local),
    };
    // The list is not there yet, so the words wait for it.
    let report = panel.report.take().unwrap();
    panel.schedule(&mut client, wish(Asker::NewTask));
    assert!(panel.waiting() && host.asked().is_empty());
    panel.take(report);
    panel.grant(&mut client);
    for _ in 0..20 {
        panel.answered(&client);
        assert_eq!(panel.take_made(Asker::NewTask), None);
    }
    // Another place hears at once that it has to wait.
    panel.schedule(&mut client, wish(Asker::Geni));
    let made = panel.take_made(Asker::Geni).unwrap();
    assert_eq!(made.result, Err(WAIT.into()));
    host.hold(false);
    settled(&mut panel, &client);
    let made = panel.take_made(Asker::NewTask).unwrap();
    assert_eq!(made.words, "Check the logs every day at 9 AM");
    assert_eq!(made.result, Ok(Some(PlanKey::Here(7))));
    assert!(
        panel
            .plans()
            .iter()
            .any(|plan| plan.key == PlanKey::Here(7))
    );
    assert_eq!(host.asked(), ["SaveScheduledJob"]);
}

#[test]
fn new_words_that_nobody_confirmed_come_back_with_the_reason() {
    let host = Held::start(|_| None);
    let (mut client, _window) = host.client();
    let mut panel = panel();
    panel.cache.starters = vec![("work".into(), "Codex".into())];
    let change = || Change::Edit("Summarize builds every day at 9 AM".into());
    let key = PlanKey::Here(1);
    assert_eq!(panel.change(&mut client, &key, change()), Ok(()));
    let again = panel.change(&mut client, &key, change());
    assert_eq!(again, Err(WAIT.into()));
    host.hold(false);
    settled(&mut panel, &client);
    let made = panel.take_made(Asker::Edit).unwrap();
    assert_eq!(made.words, "Summarize builds every day at 9 AM");
    assert!(made.result.unwrap_err().contains("did not confirm"));
    assert_eq!(panel.error, None);
    assert_eq!(host.asked(), ["SaveScheduledJob"]);
}

#[test]
fn a_removed_schedule_stays_until_the_host_let_it_go_with_its_history() {
    let host = Held::start(|_| Some(Reply::Ok));
    let (mut client, _window) = host.client();
    let mut panel = panel();
    let key = PlanKey::Here(1);
    let shows = |panel: &JobPanel| panel.plans().iter().any(|plan| plan.key == key);
    assert_eq!(panel.change(&mut client, &key, Change::Remove), Ok(()));
    assert!(panel.change(&mut client, &key, Change::Remove).is_err());
    // Another schedule goes on in the meantime.
    let other = PlanKey::Here(2);
    assert_eq!(panel.change(&mut client, &other, Change::Resume), Ok(()));
    panel.answered(&client);
    assert!(shows(&panel) && panel.take_removed().is_none());
    host.hold(false);
    settled(&mut panel, &client);
    assert!(!shows(&panel));
    assert_eq!(panel.take_removed(), Some(key.clone()));
    let mut asked = host.asked();
    asked.sort();
    let all = ["ForgetSchedule", "RemoveScheduledJob", "SetScheduleEnabled"];
    assert_eq!(asked, all);
}

#[test]
fn a_run_becomes_one_task_and_earlier_runs_come_once() {
    let host = Held::start(|action| match action {
        Action::AddRunTask { run: 5 } => Some(Reply::Error("This report changed.".into())),
        Action::AddRunTask { .. } => {
            let task =
                json!({"id": 41, "version": 1, "title": "Review", "notes": "", "done": false});
            Some(Reply::Task(serde_json::from_value(task).unwrap()))
        }
        Action::EarlierRuns { .. } => {
            let run =
                json!({"id": 1, "at": RUN, "state": "finished", "session": null, "notice": null});
            let page = json!({"runs": [run]});
            Some(Reply::EarlierRuns(serde_json::from_value(page).unwrap()))
        }
        _ => None,
    });
    let (mut client, _window) = host.client();
    let mut panel = panel();
    let report = panel.report.as_mut().unwrap();
    report.run_tasks.clear();
    report.earlier.insert(1, Default::default());
    let key = PlanKey::Here(1);
    for run in ["2", "2", "5"] {
        let change = Change::FollowUp(run.into());
        assert_eq!(panel.change(&mut client, &key, change), Ok(()));
    }
    assert!(panel.makes_task("2") && panel.makes_task("5"));
    let plan = |panel: &JobPanel| {
        let mut plans = panel.plans().into_iter();
        plans.find(|plan| plan.key == key).unwrap()
    };
    for _ in 0..2 {
        assert_eq!(panel.show_earlier(&mut client, &key), Ok(()));
        assert!(plan(&panel).reading);
    }
    assert_eq!(plan(&panel).runs.len(), 3);
    host.hold(false);
    settled(&mut panel, &client);
    let plan = plan(&panel);
    let runs: Vec<_> = plan
        .runs
        .iter()
        .map(|run| (run.key.as_str(), run.task))
        .collect();
    assert_eq!(
        runs,
        [("8", None), ("5", None), ("2", Some(41)), ("1", None)]
    );
    assert!(!plan.earlier && !plan.reading);
    assert_eq!(panel.error.as_deref(), Some("This report changed."));
    let mut asked = host.asked();
    asked.sort();
    assert_eq!(asked, ["AddRunTask", "AddRunTask", "EarlierRuns"]);
}
