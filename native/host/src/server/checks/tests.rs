//! A real PTY, writer lock, transcript, usage scan, saved queue and project.
//! Only the next due time is advanced by the test. No provider is contacted.
use super::*;
use crate::{
    local,
    workspace::{PhoneJob, Workspace},
};
use chrono::{DateTime, Utc};
use serde_json::json;
use std::{env, fs, io::Write, process::Command, thread};
use togle_session::{
    JobState, Provider, Repeat, Reply, Schedule,
    checks::Batch,
    schedules::{NEEDS_READING, below_reserve},
};

const FIRST: &str = "12345678-1234-4000-8000-000000000001";
const SECOND: &str = "12345678-1234-4000-8000-000000000002";

#[test]
fn one_confirmed_task_at_a_time() -> Result<()> {
    if let Some(directory) = env::var_os("TOGLE_TEST_CHECKS_CHILD") {
        let root = PathBuf::from(directory);
        ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
        ensure!(
            root.join("isolated-test").is_file() && !root.join("geni-connection.json").exists()
        );
        return exercise(&root);
    }
    if env::var_os("TOGLE_GHOSTTY_VT").is_none() {
        eprintln!("Set TOGLE_GHOSTTY_VT to run the terminal queue rehearsal");
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("data");
    fs::create_dir(&root)?;
    fs::write(root.join("isolated-test"), b"")?;
    let exe = crate::cli::scripted::terminal_agent(dir.path())?;
    let child = Command::new(env::current_exe()?)
        .args([
            "--exact",
            "server::checks::tests::one_confirmed_task_at_a_time",
            "--nocapture",
        ])
        .env("TOGLE_TEST_CHECKS_CHILD", &root)
        .env("TOGLE_NATIVE_DEV_DATA", &root)
        .env("TOGLE_NATIVE_CODEX", &exe)
        .env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env("TOGLE_NATIVE_SHARE_ALL", "0")
        .env_remove("TOGLE_NATIVE_UPDATE_GATE")
        .status()?;
    ensure!(
        child.success() && root.join("completed").exists(),
        "Queue rehearsal failed"
    );
    Ok(())
}

pub(super) fn wait(mut done: impl FnMut() -> bool, what: &str) -> Result<()> {
    let started = Instant::now();
    while !done() {
        ensure!(
            started.elapsed() < Duration::from_secs(18),
            "Timed out waiting for {what}"
        );
        thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

pub(super) fn rollout(home: &Path, id: &str, folder: &Path) -> Result<PathBuf> {
    let now = DateTime::<Utc>::from(std::time::SystemTime::now());
    let dir = home
        .join("sessions")
        .join(now.format("%Y/%m/%d").to_string());
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!(
        "rollout-{}-{id}.jsonl",
        now.format("%Y-%m-%dT%H-%M-%S")
    ));
    let time = now.to_rfc3339();
    let meta = json!({"type":"session_meta","timestamp":time,"payload":{
        "timestamp":time,"id":id,"source":"cli","cwd":folder
    }});
    let mut file = fs::File::create_new(&path)?;
    writeln!(file, "{meta}")?;
    Ok(path)
}

pub(super) fn event(path: &Path, payload: serde_json::Value) -> Result<()> {
    let mut file = fs::OpenOptions::new().append(true).open(path)?;
    let row = json!({"type":"event_msg","timestamp":DateTime::<Utc>::from(std::time::SystemTime::now()).to_rfc3339(),"payload":payload});
    writeln!(file, "{row}")?;
    Ok(())
}

pub(super) fn allowance(path: &Path, used: u8) -> Result<()> {
    event(
        path,
        json!({"type":"token_count","rate_limits":{
            "limit_id":"codex","plan_type":"plus","primary":{
                "used_percent":used,"window_minutes":300,"resets_at":workspace::now()+3600
            }
        }}),
    )
}

pub(super) fn due(host: &mut Host) -> Result<()> {
    let mut store = host.geni.check_store()?;
    store.plan.next = Some(workspace::now() - 1);
    store.save("Test check due", false)?;
    host.checks.wake = None;
    host.tick_checks();
    Ok(())
}

pub(super) fn finish_delivery(
    host: &mut Host,
    home: &Path,
    task: &Task,
) -> Result<togle_session::Session> {
    let linked = host
        .workspace
        .tasks()
        .into_iter()
        .find(|item| item.id == task.id)
        .unwrap();
    assert_eq!(linked.sessions.len(), 1);
    let session = host.cli[&linked.sessions[0]].session.clone();
    assert!(session.agent_item() && session.cli.is_some());
    let trace = home.join(format!("fixture-{}.txt", session.pid));
    wait(
        || {
            host.tick_checks();
            host.checks.pending.is_none()
                && fs::read_to_string(&trace).is_ok_and(|s| s.lines().count() > 3)
        },
        "one direct terminal submission",
    )
    .with_context(|| {
        format!(
            "Fixture state {:?}, trace {:?}, {} messages",
            host.geni.check_store().ok().map(|s| s.plan.note),
            fs::read_to_string(&trace),
            host.cli[&session.id].chat().messages.len()
        )
    })?;
    let text = fs::read_to_string(trace)?;
    assert_eq!(
        text.lines().skip(3).collect::<Vec<_>>(),
        ["Nora · on your behalf", task.title.as_str()]
    );
    Ok(session)
}

pub(super) fn rescan(host: &mut Host, folder: &Path) -> Result<()> {
    host.meter = Default::default();
    wait(
        || {
            host.check_workers(folder, None)
                .is_ok_and(|roster| !roster.reading)
        },
        "the local usage scan",
    )
}

// Use the same isolated host and synthetic subscription rollouts as the
// interactive queue. No foreground Codex session supplies the reading.
fn check_schedule(
    host: &mut Host,
    folder: &Path,
    profile: &str,
    home: &Path,
    budget: &Path,
) -> Result<()> {
    let at = workspace::now();
    let date = DateTime::<Utc>::from_timestamp(at, 0).unwrap();
    let schedule = Schedule {
        title: "Check the latest test".into(),
        instructions: "Review the saved output".into(),
        profile: profile.into(),
        folder: folder.to_owned(),
        first_day: date.format("%Y-%m-%d").to_string(),
        time: date.format("%H:%M").to_string(),
        timezone: "UTC".into(),
        repeat: Repeat::Once,
        service: None,
        meeting: None,
    };
    let add = |host: &mut Host| {
        host.workspace
            .save_job(None, None, schedule.clone(), at - 120)
    };
    let result = |host: &Host, id| {
        host.workspace
            .scheduled_jobs(at)
            .jobs
            .into_iter()
            .find(|job| job.id == id)
            .unwrap()
            .latest
    };
    let records = || -> Result<Vec<_>> {
        fs::read_dir(home)?
            .filter_map(|file| file.ok())
            .filter(|file| {
                file.file_name().to_string_lossy().starts_with("fixture-")
                    && file.path().extension().is_some_and(|e| e == "txt")
            })
            .map(|file| Ok(fs::read_to_string(file.path())?))
            .collect()
    };
    let unknown = add(host)?;
    host.tick_jobs();
    assert!(
        result(host, unknown.id).is_none(),
        "let an in-progress usage scan finish"
    );
    wait(
        || {
            host.tick_jobs();
            result(host, unknown.id).is_some()
        },
        "an unconfirmed subscription to skip the occurrence",
    )?;
    let skipped = |host: &Host, id| {
        let run = result(host, id).unwrap();
        assert_eq!(run.state, JobState::Skipped);
        run.notice.unwrap()
    };
    assert_eq!(skipped(host, unknown.id), NEEDS_READING);
    allowance(budget, 90)?;
    rescan(host, folder)?;
    let low = add(host)?;
    host.tick_jobs();
    let wait_for_more = below_reserve(host.control.reserve());
    assert_eq!(skipped(host, low.id), wait_for_more);
    let mut daily = schedule.clone();
    daily.repeat = Repeat::Daily;
    let daily = host.workspace.save_job(None, None, daily, at - 120)?;
    host.tick_jobs();
    assert_eq!(skipped(host, daily.id), wait_for_more);
    // The next date stays. Once paused, it goes on only with enough left.
    let version = host.workspace.job_version(daily.id).unwrap();
    let paused = host.enable_schedule(daily.id, version, false, at)?;
    assert!(paused.next_at.is_some_and(|next| next > at));
    let resume = |host: &mut Host| host.enable_schedule(daily.id, paused.version, true, at);
    assert_eq!(resume(host).unwrap_err().to_string(), wait_for_more);
    assert_eq!(host.workspace.job_version(daily.id), Some(paused.version));
    assert!(records()?.is_empty());
    skipped_runs(host, &schedule, profile, at)?;
    assert!(records()?.is_empty());
    allowance(budget, 44)?;
    rescan(host, folder)?;
    let resumed = resume(host)?;
    assert!(resumed.enabled && resumed.next_at == paused.next_at);
    host.workspace.remove_job(daily.id, resumed.version)?;
    // The next count starts after a minute, or earlier for a review. The last
    // one answers until then, so no tap can expire what it confirms.
    let ready = |roster: &Roster| {
        let found = roster.choices.iter().find(|c| c.worker.automatic);
        found
            .filter(|_| !roster.reading)
            .map(|c| c.worker.key.clone())
    };
    for calendar in [false, true] {
        host.meter.age_scan(std::time::Duration::from_secs(59));
        let reviewed = if calendar {
            host.service_workers(folder)?
        } else {
            host.schedule_workers(folder)?
        };
        let reviewed = ready(&reviewed).context("no reviewed profile")?;
        for age in [24, 61, 110] {
            host.meter.age_scan(std::time::Duration::from_secs(age));
            let current = host.check_workers(folder, None)?;
            assert_eq!(ready(&current).as_ref(), Some(&reviewed), "{age} s");
        }
    }
    // A job that is about to run waits for the newest count.
    rescan(host, folder)?;
    host.meter.age_scan(std::time::Duration::from_secs(61));
    assert!(host.assigned_workers(folder, profile)?.reading);
    rescan(host, folder)?;
    // Nothing relies on a count that is too old.
    host.meter.age_scan(std::time::Duration::from_secs(120));
    let stale = host.check_workers(folder, None)?;
    assert!(stale.reading && !stale.choices.iter().any(|c| c.worker.automatic));
    wait(
        || host.check_workers(folder, None).is_ok_and(|r| !r.reading),
        "a new count",
    )?;
    let confirmed = add(host)?;
    assert!(host.jobs.is_empty() && host.cli.is_empty());
    host.tick_jobs();
    let initial = result(host, confirmed.id).unwrap();
    assert_eq!(initial.state, JobState::Working, "{initial:?}");
    assert!(host.workspace.due(at, &Default::default()).is_none());
    wait(
        || {
            host.tick_jobs();
            !result(host, confirmed.id).unwrap().state.active()
        },
        "the single scheduled CLI",
    )?;
    let run = result(host, confirmed.id).unwrap();
    assert_eq!(run.state, JobState::Finished, "{run:?}");
    // Nobody signed in to Togle here. A schedule of this computer runs
    // without an account.
    let data = env::var_os("TOGLE_NATIVE_DEV_DATA").map(PathBuf::from);
    assert!(data.is_some_and(|data| !data.join("reach-account.sealed").exists()));
    assert_eq!(run.id, initial.id);
    assert_eq!(run.session, initial.session);
    for _ in 0..3 {
        host.tick_jobs();
    }
    assert!(host.jobs.is_empty() && host.cli.is_empty());
    let logs = records()?;
    assert_eq!(logs.len(), 1);
    assert_eq!(
        logs[0].lines().skip(1).collect::<Vec<_>>(),
        [
            "CODEX_HOME",
            "exec --sandbox read-only --ephemeral -",
            schedule.instructions.as_str()
        ]
    );
    let archived = host
        .saved
        .iter()
        .find(|s| Some(s.id) == run.session)
        .unwrap();
    assert!(archived.ended && !archived.agent_item() && !archived.opens_terminal());
    Ok(())
}

/// A time that passed while the computer was off is not caught up, and a phone
/// that lost its access has nothing run. Neither starts late or elsewhere.
fn skipped_runs(host: &mut Host, due_now: &Schedule, profile: &str, at: i64) -> Result<()> {
    let earlier = DateTime::<Utc>::from_timestamp(at - 1800, 0).context("No time")?;
    let mut schedule = due_now.clone();
    schedule.first_day = earlier.format("%Y-%m-%d").to_string();
    schedule.time = earlier.format("%H:%M").to_string();
    let once = host
        .workspace
        .save_job(None, None, schedule.clone(), at - 3600)?;
    schedule.repeat = Repeat::Daily;
    let daily = host.workspace.save_job(None, None, schedule, at - 3600)?;
    let mut schedule = due_now.clone();
    schedule.repeat = Repeat::Daily;
    let owner = PhoneJob {
        device: "phone".into(),
        binding: "a".repeat(64),
        profile: profile.into(),
    };
    let phone = host.workspace.save_phone_job(owner, schedule, at - 120)?;
    for _ in 0..4 {
        host.tick_jobs();
    }
    let jobs = host.workspace.scheduled_jobs(at).jobs;
    let job = |id| jobs.iter().find(|job| job.id == id).context("No schedule");
    let missed = "This computer missed the scheduled time.";
    let why = [
        (once.id, missed),
        (daily.id, missed),
        (phone.id, "Access changed."),
    ];
    for (id, why) in why {
        let row = job(id)?;
        let run = row.latest.as_ref().context("No run")?;
        assert_eq!(
            (run.state, run.notice.as_deref(), run.session),
            (JobState::Skipped, Some(why), None)
        );
        assert!(row.next_at.is_none_or(|next| next > at));
    }
    assert_eq!(job(once.id)?.next_at, None);
    assert!(
        job(daily.id)?.enabled,
        "A missed day does not stop the next"
    );
    assert!(!job(phone.id)?.enabled);
    Ok(())
}

fn review_during_refresh(host: &mut Host, folder: &Path, context: &str) -> Result<()> {
    use crate::geni::workspace::Plan;
    use std::time::{Duration, Instant};
    use togle_session::{geni_workspace::Control, schedules::chat::Request};

    rescan(host, folder)?;
    let mut plan = Plan {
        started: Instant::now(),
        folder: folder.into(),
        context: context.into(),
        control: Control::Schedule,
        schedule: Some(Request::Propose {
            text: "Move Review storefront changes to 10:30 AM".into(),
        }),
        #[cfg(feature = "reach-setup")]
        grant: None,
        #[cfg(feature = "reach-setup")]
        includes_jobs: false,
    };
    host.meter.age_scan(Duration::from_secs(120));
    let mut unrelated = plan.clone();
    unrelated.context.push_str("-other-account");
    assert!(!host.checking_schedule(Some(&unrelated)));
    unrelated.context = context.into();
    unrelated.schedule = Some(Request::Cancel {
        ticket: "old".into(),
    });
    assert!(!host.checking_schedule(Some(&unrelated)));
    assert!(host.checking_schedule(Some(&plan)));
    wait(
        || !host.checking_schedule(Some(&plan)),
        "Geni proposal usage refresh",
    )?;
    let result = host.schedule_workers(folder)?;
    assert!(!result.reading);
    assert!(result.choices.iter().any(|c| c.worker.automatic));
    host.meter.age_scan(Duration::from_secs(45));
    assert!(!host.checking_schedule(Some(&plan)));
    host.meter.age_scan(Duration::from_secs(120));
    plan.started = Instant::now() - Duration::from_secs(46);
    assert!(!host.checking_schedule(Some(&plan)));
    Ok(())
}

fn exercise(root: &Path) -> Result<()> {
    let mut host = Host::new(Workspace::open(root)?, root.to_owned())?;
    let profile = local::save(Provider::Codex, None, "Queue test")?;
    let home = local::home(Provider::Codex, &profile.id)?;
    let folder = root.join("Project");
    fs::create_dir(&folder)?;
    let folder = folder.canonicalize()?;
    fs::write(home.join("auth.json"), b"{}")?;
    let context = host
        .geni
        .use_profile(profile.id.clone())?
        .context
        .context("Missing test account")?;
    let budget = rollout(&home, "12345678-1234-4000-8000-000000000000", &folder)?;
    check_schedule(&mut host, &folder, &profile.id, &home, &budget)?;
    review_during_refresh(&mut host, &folder, &context)?;
    let [first, second] = ["Review the desktop", "Review the phone"].map(|title| {
        host.workspace
            .save_task(None, None, title.into(), String::new(), false)
            .unwrap()
    });
    rescan(&mut host, &folder)?;
    let view = host.task_checks(&context, Some(folder.clone()), None, CheckCommand::Open)?;
    let saved = host.geni.connection()?.assistant.unwrap();
    host.geni.rename_assistant(
        &context,
        togle_session::assistant::Rename {
            at: saved.at,
            name: "Nora".into(),
        },
        false,
    )?;
    let stale = CheckCommand::Save {
        at: view.at,
        frequency: Frequency::Off,
        batch: None,
    };
    assert!(
        host.task_checks(&context, Some(folder.clone()), None, stale)
            .is_err()
    );
    let view = host.task_checks(&context, Some(folder.clone()), None, CheckCommand::Open)?;
    assert_eq!(view.sender.as_deref(), Some("Nora · on your behalf"));
    let worker = view.workers.first().context("No test agent")?;
    assert!(
        worker.automatic && worker.remaining == Some(56),
        "{worker:?}"
    );
    let command = CheckCommand::Save {
        at: view.at,
        frequency: Frequency::Hourly,
        batch: Some(Batch {
            worker: worker.key.clone(),
            items: vec![checks::reference(&first)?, checks::reference(&second)?],
        }),
    };
    fs::write(home.join("fixture-writer"), FIRST)?;
    let started = host.task_checks(&context, Some(folder.clone()), None, command)?;
    assert!(started.starting && host.geni.check_store()?.plan.queue.is_none());
    let log = rollout(&home, FIRST, &folder)?;
    let master = finish_delivery(&mut host, &home, &first)?;
    let Reply::Started(shell) = host.open_shell(master.id)? else {
        unreachable!()
    };
    assert_eq!(shell.parent, Some(master.id));

    // An idle screen alone, or a user acknowledgement without an answer,
    // must never advance the queue.
    due(&mut host)?;
    assert_eq!(host.cli.len(), 1);
    assert!(host.geni.check_store()?.plan.queue.is_some());
    event(
        &log,
        json!({"type":"user_message","message":format!("Nora · on your behalf\n{}",first.title)}),
    )?;
    wait(
        || {
            host.cli[&master.id].chat().messages[0].meta.delivery
                == Some(togle_session::ChatDelivery::Delivered)
        },
        "the matching transcript receipt",
    )?;
    due(&mut host)?;
    assert!(host.checks.pending.is_none());
    assert_eq!(host.cli.len(), 1);
    event(
        &log,
        json!({"type":"agent_message","message":"Review complete"}),
    )?;
    wait(
        || {
            let chat = host.cli[&master.id].chat();
            chat.ready && chat.messages.len() == 2
        },
        "the original assistant reply",
    )?;
    // A visible answer can precede an abort. Without the CLI completion
    // record there is still no authority to start the next task.
    due(&mut host)?;
    assert_eq!(host.cli.len(), 1);
    assert!(host.geni.check_store()?.plan.queue.is_some());
    event(&log, json!({"type":"task_complete"}))?;
    allowance(&log, 90)?;
    rescan(&mut host, &folder)?;
    // Leave Chat closed past the idle scan interval. One due pass should
    // finish its asynchronous read without waiting another full hour.
    thread::sleep(Duration::from_millis(3100));
    due(&mut host)?;
    assert!(host.checks.rescan.is_some());
    wait(
        || {
            host.tick_checks();
            host.checks.rescan.is_none()
        },
        "the previous completion read",
    )?;
    let paused = host.geni.check_store()?;
    assert!(
        paused.plan.note.contains("reserve") && paused.plan.queue.is_some(),
        "{}",
        paused.plan.note
    );
    assert_eq!(host.cli.len(), 1);

    // A fresh allowance may release exactly one previously approved item.
    allowance(&log, 25)?;
    rescan(&mut host, &folder)?;
    fs::write(home.join("fixture-writer"), SECOND)?;
    due(&mut host)?;
    wait(
        || {
            host.tick_checks();
            host.checks.rescan.is_none()
        },
        "the next grant check",
    )?;
    assert!(host.checks.pending.is_some() && host.geni.check_store()?.plan.queue.is_none());
    rollout(&home, SECOND, &folder)?;
    let another = finish_delivery(&mut host, &home, &second)?;
    assert_ne!(master.id, another.id);
    assert_ne!(master.pid, another.pid);
    for _ in 0..3 {
        due(&mut host)?;
        assert!(host.checks.pending.is_none() && host.geni.check_store()?.plan.queue.is_none());
    }
    assert_eq!(host.cli.len(), 2);
    for row in [&shell, &master, &another] {
        let live = &host.sessions[&row.id].process;
        assert!(!live.ended() && live.session.pid == row.pid && live.session.parent == row.parent);
        if row.agent_item() {
            let trace = fs::read_to_string(home.join(format!("fixture-{}.txt", row.pid)))?;
            assert_eq!(trace.lines().count(), 5);
        }
    }
    assert_eq!(host.workspace.tasks().len(), 2);
    for row in [&shell, &master, &another] {
        host.stop_terminal(row.id)?;
    }
    fs::write(root.join("completed"), b"")?;
    Ok(())
}
