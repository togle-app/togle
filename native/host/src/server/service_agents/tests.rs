//! Who may end the checks of a background agent, and which review still
//! counts. The profile is made up and no agent starts.
use super::*;
use crate::{
    local,
    services::{Check, Checked},
    workspace::Workspace,
};
use std::{env, fs, process::Command};
use togle_session::{InboxItem, JobState, ServiceRows};

const CHILD: &str = "TOGLE_TEST_SERVICE_CHILD";

/// Profile discovery requires an executable, even when no agent starts.
/// Give each test its own so discovery never falls back to an installed CLI.
pub(super) fn pretend_codex(folder: &Path) -> Result<PathBuf> {
    let program = folder.join("codex.exe");
    fs::write(&program, b"#!/bin/sh\nexit 1\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700))?;
    }
    Ok(program)
}

/// Profiles belong to the data folder of the process, so the test runs in one
/// of its own.
#[test]
fn only_the_device_that_set_checks_up_ends_them() -> Result<()> {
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
    let program = pretend_codex(dir.path())?;
    let child = Command::new(env::current_exe()?)
        .args([
            "--exact",
            "server::service_agents::tests::only_the_device_that_set_checks_up_ends_them",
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

    let phone = Grant {
        device: "phone",
        epoch: "first",
    };
    // A review of this moment. It starts no reading of an allowance.
    let review = |host: &mut Host, grant: &Grant<'_>| -> Result<Report> {
        let options = host.service_options(&folder, Service::Email, Some(grant), Some(now))?;
        assert_eq!(options.report.choices.len(), 1);
        Ok(options.report)
    };
    let confirm = |report: &Report| {
        let row = &report.choices[0];
        report.confirm(&row.offer, Change::Remove)
    };
    let before = review(&mut host, &phone)?.choices.remove(0);
    assert_eq!((before.state, before.checks), (State::Available, None));
    assert_eq!(before.job, None);

    let key = profile.schedule_key();
    let owner = phone.owner(Service::Email, &before.key, key)?;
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
    let begin = |host: &mut Host| -> Result<_> {
        let version = current(host).version;
        Ok(host.workspace.claim(id, version, now, false, None)?.1)
    };
    let mut run = begin(&mut host)?;
    // Before the first report there is nothing to show on another device.
    let first = review(&mut host, &phone)?.choices.remove(0);
    assert_eq!((first.checks, first.job), (None, Some(id)));
    run.state = JobState::Finished;
    let item = InboxItem {
        title: "Status".into(),
        next: "Send it on Friday.".into(),
        ..InboxItem::default()
    };
    let found = Checked {
        rows: ServiceRows::Inbox { items: vec![item] },
        binding: Some("tenant".into()),
    };
    let check = Check::new(Service::Email, id, now)?;
    host.workspace
        .publish_service_check(id, run, &check, found, now)?;

    let mine = review(&mut host, &phone)?;
    let row = &mine.choices[0];
    assert_eq!((row.state, row.checks), (State::Scheduled, Some(id)));
    // Another device, or the same one after its right was taken back and
    // given again, sees that someone else has the checks.
    let others = [("tablet", "first"), ("phone", "second")];
    for (device, epoch) in others {
        let other = Grant { device, epoch };
        let report = review(&mut host, &other)?;
        let row = &report.choices[0];
        assert_eq!((row.state, row.checks), (State::ManagedElsewhere, None));
        // It can tell which schedule that is, and change nothing about it.
        assert!(row.is_for(id));
        for change in [
            Change::CheckOnce,
            Change::Pause,
            Change::Resume,
            Change::Schedule,
        ] {
            assert!(report.confirm(&row.offer, change).is_none());
        }
        assert!(confirm(&report).is_none());
        // Neither its own offer nor the one of the phone counts for it.
        for offer in [&row.offer, &mine.choices[0].offer] {
            let mut request = confirm(&mine).unwrap();
            request.confirm.as_mut().unwrap().offer.clone_from(offer);
            let answer = host.review_agent(&folder, Some(&other), request)?;
            assert!(matches!(answer, Response::Changed));
        }
    }
    assert!(current(&host).enabled);

    // The computer pauses the schedule while the review is open. The review
    // stays stale after the schedule runs again.
    let old = confirm(&mine).unwrap();
    for enabled in [false, true] {
        let version = current(&host).version;
        host.workspace.enable_job(id, version, enabled, now)?;
        let answer = host.review_agent(&folder, Some(&phone), old.clone())?;
        assert!(matches!(answer, Response::Changed), "{enabled}");
        assert_eq!(current(&host).enabled, enabled);
        let state = review(&mut host, &phone)?.choices.remove(0);
        assert_eq!(state.checks, Some(id));
        assert!(state.allows(Change::Remove));
    }

    // A review counts for five minutes, and not while a check runs.
    let mut late = confirm(&review(&mut host, &phone)?).unwrap();
    late.confirm.as_mut().unwrap().issued -= REVIEW_SECONDS + 1;
    let answer = host.review_agent(&folder, Some(&phone), late)?;
    assert!(matches!(answer, Response::Changed));
    let mut run = begin(&mut host)?;
    let report = review(&mut host, &phone)?;
    let row = &report.choices[0];
    assert_eq!((row.state, row.checks), (State::Checking, Some(id)));
    assert!(confirm(&report).is_none());
    run.state = JobState::Finished;
    host.workspace.update_run(run)?;

    #[cfg(feature = "reach-setup")]
    without_the_right(&mut host, &folder, confirm(&mine).unwrap())?;

    let fresh = confirm(&review(&mut host, &phone)?).unwrap();
    let answer = host.review_agent(&folder, Some(&phone), fresh.clone())?;
    assert!(matches!(answer, Response::Accepted(Change::Remove)));
    let left = current(&host);
    assert!(!left.enabled && host.workspace.scheduled_jobs(now).has_ended(id));
    assert!(host.workspace.connected_service(id));
    assert_eq!(host.workspace.service_report(id).len(), 1);
    // It is not offered again, and the same request ends nothing twice.
    let row = review(&mut host, &phone)?.choices.remove(0);
    assert_eq!((row.state, row.checks), (State::Available, None));
    assert_eq!(row.job, Some(id));
    let answer = host.review_agent(&folder, Some(&phone), fresh)?;
    assert!(matches!(answer, Response::Changed));
    assert_eq!(current(&host).version, left.version);
    fs::write(root.join("completed"), b"")?;
    Ok(())
}

/// A phone that may not set up checks here gets no answer about them.
#[cfg(feature = "reach-setup")]
fn without_the_right(host: &mut Host, folder: &Path, request: Request) -> Result<()> {
    use serde_json::{Value, json};
    use togle_native_reach::{BookData, DeviceKind, Roster};
    let fixture = include_str!("../../../../reach/tests/legacy-phone-fixture.json");
    let fixture: Value = serde_json::from_str(fixture)?;
    let now = fixture["now"].as_u64().context("No time")?;
    let book: BookData = serde_json::from_value(fixture["membership"]["book"].clone())?;
    let owner = book.members.iter();
    let mut owner = owner.filter(|pass| Some(&pass.keys.device) == book.owner.as_ref());
    let keys = owner.next().context("No owner")?.keys.clone();
    let book = Roster::open(keys, book, now)?;
    let mut devices = book.devices(now);
    let pass = devices.find(|pass| pass.role == DeviceKind::Phone);
    let peer = crate::reach_setup::Peer {
        book: &book,
        pass: pass.context("No phone")?,
        now,
        connection: "test",
    };
    let version = |host: &Host| host.workspace.scheduled_jobs(0).jobs[0].version;
    let before = version(host);
    let note = json!({"n": "0".repeat(24), "at": now, "request": request});
    let answer = host.paired_service_agent(folder, &peer, &note)?;
    assert_eq!(answer["response"]["result"], "denied");
    assert_eq!(version(host), before);
    Ok(())
}
