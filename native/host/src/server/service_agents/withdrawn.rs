//! SRC-06. The checks that a phone set up stay paused when its right to set
//! them up was taken back, also after it has the right again. The profile is
//! made up and no agent starts.
use super::*;
use crate::{
    local,
    services::{Check, Checked},
    workspace::Workspace,
};
use std::{env, fs, process::Command};
use togle_session::{InboxItem, JobState, ServiceRows, WorkspaceView};

const CHILD: &str = "TOGLE_TEST_WITHDRAWN_CHILD";

/// Profiles belong to the data folder of the process, so the test runs in one
/// of its own.
#[test]
fn checks_stay_paused_until_someone_verifies_them_again() -> Result<()> {
    if let Some(root) = env::var_os(CHILD) {
        let root = PathBuf::from(root);
        ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
        ensure!(root.join("isolated-test").is_file());
        return exercise(&root);
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("data");
    fs::create_dir(&root)?;
    fs::write(root.join("isolated-test"), b"")?;
    let program = dir.path().join("codex.exe");
    fs::write(&program, b"not a program")?;
    let child = Command::new(env::current_exe()?)
        .args([
            "--exact",
            "server::service_agents::withdrawn::checks_stay_paused_until_someone_verifies_them_again",
            "--nocapture",
        ])
        .env(CHILD, &root)
        .env("TOGLE_NATIVE_DEV_DATA", &root)
        .env("TOGLE_NATIVE_CODEX", &program)
        .env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env("TOGLE_NATIVE_SHARE_ALL", "0")
        .env_remove("TOGLE_NATIVE_SHARED_FOLDER")
        .status()?;
    ensure!(child.success() && root.join("completed").exists());
    Ok(())
}

fn exercise(root: &Path) -> Result<()> {
    let now = workspace::now();
    let mut host = Host::new(Workspace::open(root)?, root.to_owned())?;
    let profile = local::save(Provider::Codex, None, "Work")?;
    let home = local::home(Provider::Codex, &profile.id)?;
    fs::write(home.join("auth.json"), b"{}")?;
    let folder = root.join("Project");
    fs::create_dir(&folder)?;
    let folder = folder.canonicalize()?;
    let phone = |epoch| Grant {
        device: "phone",
        epoch,
    };
    let (first, second) = (phone("first"), phone("second"));
    let review = |host: &mut Host, grant: Option<&Grant<'_>>| -> Result<Candidate> {
        let mut options = host.service_options(&folder, Service::Email, grant, Some(now))?;
        assert_eq!(options.report.choices.len(), 1);
        Ok(options.report.choices.remove(0))
    };
    let worker = review(&mut host, Some(&first))?;
    let key = profile.schedule_key();
    let owner = first.owner(Service::Email, &worker.key, key.clone())?;
    let agent = host.workspace.connect_for(
        profile,
        Service::Email,
        folder.clone(),
        true,
        now,
        Some(owner),
        None,
    )?;
    let id = agent.id;
    let current = |host: &Host| {
        let jobs = host.workspace.scheduled_jobs(now).jobs;
        jobs.into_iter().find(|job| job.id == id).unwrap()
    };
    // One check, read by the same account every time.
    let read = |host: &mut Host, count: usize, at: i64| -> Result<()> {
        let version = current(host).version;
        let (_, mut run) = host.workspace.claim(id, version, at, false, None)?;
        run.state = JobState::Finished;
        let item = |title: String| InboxItem {
            title,
            next: "Send it on Friday.".into(),
            ..InboxItem::default()
        };
        let found = Checked {
            rows: ServiceRows::Inbox {
                items: (0..count).map(|at| item(format!("Status {at}"))).collect(),
            },
            binding: Some("tenant".into()),
        };
        let check = Check::new(Service::Email, id, at)?;
        host.workspace
            .publish_service_check(id, run, &check, found, at)
    };
    read(&mut host, 2, now)?;
    assert_eq!(review(&mut host, Some(&first))?.state, State::Scheduled);
    let items = |host: &Host| match &host.workspace.service_report(id)[0].rows {
        ServiceRows::Inbox { items } => items.len(),
        ServiceRows::Calendar { .. } => 0,
    };

    // The computer takes the right back. The checks pause at once and the
    // last report stays.
    host.workspace
        .pause_from_device("phone", WorkspaceView::InboxAgents)?;
    assert!(!current(&host).enabled);
    assert_eq!(items(&host), 2);
    // With a new right they still wait for a check of the connection. This
    // computer sees the same, and neither can simply resume them.
    for grant in [Some(&second), None] {
        let row = review(&mut host, grant)?;
        assert_eq!(row.state, State::Reauthorize);
        let ready = Candidate { ready: true, ..row };
        assert!(!ready.allows(Change::Resume));
        assert_eq!(ready.primary(), Some(Change::Schedule));
    }
    assert!(!current(&host).enabled);

    // A failed check keeps the report and starts no schedule.
    let renew = |host: &mut Host, by| {
        let version = current(host).version;
        host.workspace
            .review_service_retry(id, version, true, Some(by))
    };
    let owner = second.owner(Service::Email, &worker.key, key.clone())?;
    let version = renew(&mut host, Renewal::Device(owner))?;
    let (_, mut run) = host.workspace.claim(id, version, now + 1, false, None)?;
    run.state = JobState::Failed;
    host.workspace.fail_service_check(id, run, false)?;
    assert!(!current(&host).enabled && items(&host) == 2);

    // The phone verifies the connection again, and its schedule runs.
    let owner = second.owner(Service::Email, &worker.key, key.clone())?;
    renew(&mut host, Renewal::Device(owner))?;
    assert!(!current(&host).enabled);
    read(&mut host, 1, now + 2)?;
    assert!(current(&host).enabled && items(&host) == 1);
    assert_eq!(review(&mut host, Some(&second))?.state, State::Scheduled);

    // The computer can also take the checks over itself. Then the phone no
    // longer has them.
    host.workspace
        .pause_from_device("phone", WorkspaceView::InboxAgents)?;
    let options = host.service_options(&folder, Service::Email, None, Some(now))?;
    assert!(options.offers.values().all(|one| one.takes));
    renew(&mut host, Renewal::Computer)?;
    read(&mut host, 3, now + 3)?;
    let job = current(&host);
    assert!(job.enabled && job.schedule.profile == key);
    assert!(host.workspace.phone_job(id, job.version)?.is_none());
    assert_eq!(review(&mut host, None)?.state, State::Scheduled);
    let theirs = review(&mut host, Some(&second))?;
    assert_eq!(theirs.state, State::ManagedElsewhere);
    fs::write(root.join("completed"), b"")?;
    Ok(())
}
