//! What agents get from Geni while a person lets them only read.
use super::{Running, endpoint, fixture_host, test_agent, until};
use std::process::Stdio;
use togle_native_host::Client;
use togle_session::{
    Action, Provider, Repeat, Reply, Schedule, ScheduledJob, Service,
    geni_manage::{Command, READ_ONLY, WorkerAccess},
    schedules::NEEDS_READING,
};

fn choose(client: &mut Client, access: WorkerAccess) {
    let command = Command::Workers { access };
    match client.call(Action::GeniManage { command }).unwrap() {
        Reply::GeniManage(view) => assert_eq!(view.control.workers, access),
        reply => panic!("Expected the choices, got {reply:?}"),
    }
    let command = togle_session::plans::Command::List;
    match client.call(Action::Plans { command }).unwrap() {
        Reply::Plans(view) => assert_eq!(view.read_only, access == WorkerAccess::ReadOnly),
        reply => panic!("Expected the plans, got {reply:?}"),
    }
}

/// Runs the job by hand and returns what the host says against it.
fn refusal(client: &mut Client, job: &ScheduledJob) -> Option<String> {
    let (id, version) = (job.id, job.version);
    match client
        .call(Action::RunScheduledJob { id, version })
        .unwrap()
    {
        Reply::Error(error) => Some(error),
        _ => None,
    }
}

#[test]
fn agents_get_no_work_while_they_only_read() {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = endpoint(dir.path());
    let host = fixture_host()
        // A read-only inbox check and a task after restoring access may start a CLI.
        .env("TOGLE_NATIVE_CODEX", test_agent(dir.path()))
        .arg(&endpoint)
        .arg("serve")
        .env("TOGLE_NATIVE_DEV_DATA", dir.path().join("native-data"))
        .env("TOGLE_NATIVE_TEST_FIXTURE", "1")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let _host = Running(host);
    let mut client = until(|| Client::connect(&endpoint).ok());
    client.call(Action::HostInfo).unwrap();
    assert!(client.supports_geni_control());
    assert!(client.supports_plans());
    assert_eq!(client.supports_geni_workspace(), cfg!(feature = "geni-api"));
    assert_eq!(client.supports_geni_sessions(), cfg!(feature = "geni-api"));
    assert_eq!(client.supports_session_tools(), cfg!(feature = "geni-api"));
    assert_eq!(
        client.supports_account_plan(),
        cfg!(feature = "reach-setup")
    );

    let mut add = |provider| {
        let profile = Action::SaveProfile {
            provider,
            id: None,
            name: "Work".into(),
        };
        match client.call(profile).unwrap() {
            Reply::Profile(profile) => profile.schedule_key(),
            reply => panic!("Expected a profile, got {reply:?}"),
        }
    };
    let (key, claude) = (add(Provider::Codex), add(Provider::Claude));
    let mut save = |title: &str, service, profile: String| {
        let schedule = Schedule {
            title: title.into(),
            instructions: "Look at the open changes.".into(),
            profile,
            folder: dir.path().into(),
            first_day: "2099-01-05".into(),
            time: "09:00".into(),
            timezone: "UTC".into(),
            repeat: Repeat::Weekdays,
            service,
            meeting: None,
        };
        let action = Action::SaveScheduledJob {
            id: None,
            version: None,
            schedule,
        };
        match client.call(action).unwrap() {
            Reply::ScheduledJob(job) => Ok(job),
            Reply::Error(error) => Err(error),
            reply => panic!("Expected a job, got {reply:?}"),
        }
    };
    let task = save("Review the open changes", None, key.clone()).unwrap();
    let mail = save("Email · Work", Some(Service::Email), key).unwrap();
    // Nobody knows what a Claude account has left. A task of it would skip
    // each of its times.
    let never = save("Review", None, claude).unwrap_err();
    assert_eq!(never, NEEDS_READING);

    choose(&mut client, WorkerAccess::ReadOnly);
    assert_eq!(refusal(&mut client, &task).as_deref(), Some(READ_ONLY));
    // A check only reads, so nothing changes for it.
    assert_ne!(refusal(&mut client, &mail).as_deref(), Some(READ_ONLY));
    // A schedule can pause then, and only goes on once agents may work.
    let mut turn = |version, enabled| {
        let id = task.id;
        let action = Action::SetScheduleEnabled {
            id,
            version,
            enabled,
        };
        client.call(action).unwrap()
    };
    let Reply::ScheduledJob(task) = turn(task.version, false) else {
        panic!("Expected a paused schedule");
    };
    let refused = turn(task.version, true);
    assert!(matches!(&refused, Reply::Error(error) if error == READ_ONLY));

    choose(&mut client, WorkerAccess::AskFirst);
    assert_ne!(refusal(&mut client, &task).as_deref(), Some(READ_ONLY));
}

#[cfg(feature = "geni-api")]
#[test]
fn an_instruction_for_an_agent_is_refused_before_anyone_gets_it() {
    use togle_session::goals::{GoalCommand, GoalTarget};
    let dir = tempfile::tempdir().unwrap();
    let endpoint = endpoint(dir.path());
    let host = fixture_host()
        .arg(&endpoint)
        .arg("serve")
        .env("TOGLE_NATIVE_DEV_DATA", dir.path().join("native-data"))
        .env("TOGLE_NATIVE_TEST_FIXTURE", "1")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let _host = Running(host);
    let mut client = until(|| Client::connect(&endpoint).ok());
    choose(&mut client, WorkerAccess::ReadOnly);
    let command = GoalCommand::Send {
        at: "1".into(),
        ticket: "1".into(),
        target: GoalTarget {
            host: None,
            session: 1,
            version: "1".into(),
        },
        text: "Go on with the plan.".into(),
    };
    let context = None;
    let reply = client.call(Action::GeniGoal { context, command }).unwrap();
    assert!(
        matches!(&reply, Reply::Error(error) if error == READ_ONLY),
        "{reply:?}"
    );
}
