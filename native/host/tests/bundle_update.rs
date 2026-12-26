#![cfg(unix)]

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use togle_native_host::{
    Client,
    bundle_update::{BundleUpdate, HostBundle, launch_bundle_host},
};
use togle_session::{Action, Reply};

struct Fixture {
    root: tempfile::TempDir,
    endpoint: PathBuf,
    data: PathBuf,
    ghostty: PathBuf,
}

impl Fixture {
    fn new() -> Result<Self> {
        let root = tempfile::tempdir()?;
        let endpoint = root.path().join("ipc/host.sock");
        let data = root.path().join("data");
        let ghostty = std::env::var_os("TOGLE_GHOSTTY_VT")
            .map(PathBuf::from)
            .context("Set TOGLE_GHOSTTY_VT to a verified Ghostty library")?;
        Ok(Self {
            root,
            endpoint,
            data,
            ghostty,
        })
    }

    fn bundle(&self, revision: &str, ghostty: &Path) -> Result<HostBundle> {
        let contents = self
            .root
            .path()
            .join(revision)
            .join("Togle Native Dev.app/Contents");
        for directory in ["Helpers", "Frameworks", "Resources"] {
            fs::create_dir_all(contents.join(directory))?;
        }
        symlink(
            env!("CARGO_BIN_EXE_togle-native-host"),
            contents.join("Helpers/togle-native-host"),
        )?;
        symlink(ghostty, contents.join("Frameworks/libghostty-vt.dylib"))?;
        fs::write(contents.join("Resources/native-revision"), revision)?;
        HostBundle::open(&contents, Some(self.data.clone()))
    }

    fn launch(&self, bundle: HostBundle) -> Result<BundleUpdate> {
        launch_bundle_host(
            bundle,
            &self.endpoint,
            self.root.path().join("host.log"),
            self.root.path().into(),
        )
    }

    fn call(&self, action: Action) -> Result<Reply> {
        Ok(Client::connect(&self.endpoint)?.call(action)?)
    }

    fn revision(&self) -> Result<String> {
        let Reply::HostInfo {
            revision,
            staged: false,
            ..
        } = self.call(Action::HostInfo)?
        else {
            anyhow::bail!("Expected an active host");
        };
        Ok(revision)
    }

    fn task(&self) -> Result<u64> {
        let Reply::Task(task) = self.call(Action::SaveTask {
            id: None,
            version: None,
            title: "Keep this workspace".into(),
            notes: "Saved before the bundle switch".into(),
            done: false,
            account: None,
        })?
        else {
            anyhow::bail!("Could not save the fixture task");
        };
        Ok(task.id)
    }

    fn shell(&self) -> Result<u64> {
        let Reply::Started(shell) = self.call(Action::Start {
            program: "/bin/sh".into(),
            folder: self.root.path().into(),
            args: vec![],
        })?
        else {
            anyhow::bail!("Could not start the fixture shell");
        };
        Ok(shell.id)
    }

    fn close(&self, shell: u64) -> Result<()> {
        let mut client = Client::connect(&self.endpoint)?;
        ensure!(
            matches!(
                client.call(Action::Acquire { session: shell })?,
                Reply::Acquired { .. }
            ),
            "Could not acquire the fixture shell"
        );
        ensure!(
            matches!(client.call(Action::Stop { session: shell })?, Reply::Ok),
            "Could not close the fixture shell"
        );
        Ok(())
    }

    fn wait_for_revision(&self, revision: &str) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.revision().ok().as_deref() != Some(revision) {
            ensure!(
                Instant::now() < deadline,
                "The selected bundle did not activate"
            );
            thread::sleep(Duration::from_millis(80));
        }
        Ok(())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let Ok(mut client) = Client::connect(&self.endpoint) else {
            return;
        };
        if let Ok(Reply::Sessions(sessions)) = client.call(Action::List) {
            for session in sessions.into_iter().filter(|session| !session.ended) {
                if matches!(
                    client.call(Action::Acquire {
                        session: session.id
                    }),
                    Ok(Reply::Acquired { .. })
                ) {
                    let _ = client.call(Action::Stop {
                        session: session.id,
                    });
                }
            }
        }
        for _ in 0..30 {
            if !matches!(client.call(Action::Shutdown), Ok(Reply::Error(_))) {
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
    }
}

fn record(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

#[test]
#[ignore = "requires a verified Ghostty library to start the bundled hosts"]
fn mac_bundle_waits_for_idle_and_ignores_a_superseded_window() -> Result<()> {
    let fixture = Fixture::new()?;
    let old = "1".repeat(64);
    let first = "2".repeat(64);
    let latest = "3".repeat(64);
    let previous = fixture.bundle(&old, &fixture.ghostty)?;
    let _old = fixture.launch(previous.clone())?;
    let task = fixture.task()?;
    let foreign = HostBundle::open(
        &fixture
            .root
            .path()
            .join(&old)
            .join("Togle Native Dev.app/Contents"),
        Some(fixture.root.path().join("another-workspace")),
    )?;
    assert!(
        matches!(fixture.launch(foreign.clone()), Err(error) if error.to_string().contains("different Native Dev workspace"))
    );
    assert_eq!(fixture.revision()?, old);
    let shell = fixture.shell()?;
    let superseded = fixture.launch(fixture.bundle(&first, &fixture.ghostty)?)?;
    assert_eq!(record(&superseded.record)?["pending"], first);
    assert_eq!(
        record(&superseded.record)?["reason"],
        "Host has active sessions"
    );
    assert_eq!(fixture.revision()?, old);

    let latest_bundle = fixture.bundle(&latest, &fixture.ghostty)?;
    let closed_window = fixture.launch(latest_bundle.clone())?;
    assert_eq!(record(&closed_window.record)?["pending"], latest);
    drop(closed_window);
    fixture.close(shell)?;
    thread::sleep(Duration::from_millis(1_250));
    assert_eq!(fixture.revision()?, old);
    assert_eq!(record(&superseded.record)?["pending"], latest);

    let _reopened = fixture.launch(latest_bundle)?;
    fixture.wait_for_revision(&latest)?;
    assert!(matches!(fixture.call(Action::Tasks)?, Reply::Tasks(tasks) if tasks[0].id == task));

    let shell = fixture.shell()?;
    let rollback = fixture.launch(previous)?;
    assert_eq!(record(&rollback.record)?["pending"], old);
    assert_eq!(fixture.revision()?, latest);
    fixture.close(shell)?;
    fixture.wait_for_revision(&old)?;
    let completed = rollback.record.clone();
    drop(rollback);
    assert_eq!(record(&completed)?["pending"], "");
    assert!(matches!(fixture.call(Action::Tasks)?, Reply::Tasks(tasks) if tasks[0].id == task));
    assert!(matches!(fixture.call(Action::Shutdown)?, Reply::Ok));
    let deadline = Instant::now() + Duration::from_secs(10);
    while fixture.endpoint.exists() {
        ensure!(
            Instant::now() < deadline,
            "The original workspace host did not close"
        );
        thread::sleep(Duration::from_millis(80));
    }
    let _foreign = fixture.launch(foreign)?;
    assert!(matches!(fixture.call(Action::Tasks)?, Reply::Tasks(tasks) if tasks.is_empty()));
    assert!(fixture.data.join("workspace.json").is_file());
    Ok(())
}

#[test]
#[ignore = "requires a verified Ghostty library to start the bundled hosts"]
fn mac_bundle_restores_the_previous_bundle_after_a_failed_validation() -> Result<()> {
    let fixture = Fixture::new()?;
    let old = "4".repeat(64);
    let rejected = "5".repeat(64);
    // Earlier bundles ran this helper directly and did not record their path.
    fixture.bundle(&old, &fixture.ghostty)?;
    let mut original = Command::new(env!("CARGO_BIN_EXE_togle-native-host"))
        .args([fixture.endpoint.as_os_str(), "serve".as_ref()])
        .env("TOGLE_NATIVE_DEV_DATA", &fixture.data)
        .env("TOGLE_GHOSTTY_VT", &fixture.ghostty)
        .env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env("TOGLE_NATIVE_SHARE_ALL", "0")
        .env("TOGLE_NATIVE_HOST_REVISION", &old)
        .env_remove("TOGLE_NATIVE_UPDATE_GATE")
        .stdout(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while fixture.revision().ok().as_deref() != Some(&old) {
        assert!(original.try_wait()?.is_none() && Instant::now() < deadline);
        thread::sleep(Duration::from_millis(80));
    }
    let task = fixture.task()?;
    let bad_library = fixture.root.path().join("bad-ghostty.dylib");
    fs::write(&bad_library, "Not a library")?;
    let restored = fixture.launch(fixture.bundle(&rejected, &bad_library)?)?;
    assert!(original.wait()?.success());
    assert_eq!(fixture.revision()?, old);
    assert_eq!(
        fs::canonicalize(&restored.library)?,
        fs::canonicalize(&fixture.ghostty)?
    );
    let result = record(&restored.record)?;
    assert_eq!(result["pending"], "");
    assert!(
        result["reason"]
            .as_str()
            .unwrap()
            .contains("The previous host is running")
    );
    assert!(matches!(fixture.call(Action::Tasks)?, Reply::Tasks(tasks) if tasks[0].id == task));
    assert!(
        !fixture
            .endpoint
            .with_file_name("host.sock.validating")
            .exists()
    );
    Ok(())
}

#[test]
#[ignore = "requires a verified Ghostty library to start the bundled hosts"]
fn mac_bundle_recovers_an_interrupted_validation_without_replaying_work() -> Result<()> {
    let fixture = Fixture::new()?;
    let old = "6".repeat(64);
    let next = "7".repeat(64);
    let _active = fixture.launch(fixture.bundle(&old, &fixture.ghostty)?)?;
    let task = fixture.task()?;
    assert!(matches!(fixture.call(Action::Shutdown)?, Reply::Ok));
    let deadline = Instant::now() + Duration::from_secs(10);
    while fixture.endpoint.exists() {
        ensure!(Instant::now() < deadline, "The first host did not close");
        thread::sleep(Duration::from_millis(80));
    }
    let gate = fixture.endpoint.with_file_name("host.sock.validating");
    fs::write(&gate, "")?;
    let candidate = fixture.bundle(&next, &fixture.ghostty)?;
    let mut starting = Command::new(env!("CARGO_BIN_EXE_togle-native-host"))
        .args([fixture.endpoint.as_os_str(), "serve".as_ref()])
        .env("TOGLE_NATIVE_DEV_DATA", &fixture.data)
        .env("TOGLE_GHOSTTY_VT", &fixture.ghostty)
        .env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env("TOGLE_NATIVE_SHARE_ALL", "0")
        .env("TOGLE_NATIVE_HOST_REVISION", &next)
        .env("TOGLE_NATIVE_UPDATE_GATE", &gate)
        .stdout(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !matches!(fixture.call(Action::HostInfo), Ok(Reply::HostInfo { staged: true, revision, .. }) if revision == next)
    {
        ensure!(
            starting.try_wait()?.is_none() && Instant::now() < deadline,
            "The candidate did not become staged"
        );
        thread::sleep(Duration::from_millis(80));
    }
    assert!(matches!(
        fixture.call(Action::SaveTask {
            id: None, version: None, title: "Do not save".into(), notes: String::new(), done: false, account: None,
        })?,
        Reply::Error(reason) if reason == "Togle is checking an update. Try again in a moment."
    ));

    let resumed = fixture.launch(candidate)?;
    assert!(starting.try_wait()?.is_none());
    assert_eq!(fixture.revision()?, next);
    assert!(!gate.exists());
    assert_eq!(record(&resumed.record)?["pending"], "");
    assert!(
        matches!(fixture.call(Action::Tasks)?, Reply::Tasks(tasks) if tasks.len() == 1 && tasks[0].id == task)
    );
    assert!(matches!(fixture.call(Action::Shutdown)?, Reply::Ok));
    assert!(starting.wait()?.success());
    Ok(())
}

#[test]
#[ignore = "requires an app staged by the signed macOS release fixture"]
fn signed_mac_bundle_waits_for_idle_and_keeps_the_workspace_after_rollback() -> Result<()> {
    let fixture = Fixture::new()?;
    let app = std::env::var_os("TOGLE_NATIVE_MAC_SIGNED_FIXTURE")
        .map(PathBuf::from)
        .context("Set TOGLE_NATIVE_MAC_SIGNED_FIXTURE to the verified fixture app")?;
    let contents = app.join("Contents");
    let revision = fs::read_to_string(contents.join("Resources/native-revision"))?
        .trim()
        .to_owned();
    let previous_revision = "b".repeat(64);
    let previous = fixture.bundle(&previous_revision, &fixture.ghostty)?;
    let _original = fixture.launch(previous.clone())?;
    let task = fixture.task()?;
    let running = fixture.shell()?;

    let candidate = HostBundle::open(&contents, Some(fixture.data.clone()))?;
    let pending = fixture.launch(candidate)?;
    assert_eq!(record(&pending.record)?["pending"], revision);
    assert_eq!(
        record(&pending.record)?["reason"],
        "Host has active sessions"
    );
    assert_eq!(fixture.revision()?, previous_revision);
    fixture.close(running)?;
    fixture.wait_for_revision(&revision)?;
    let updated = "Edited by the verified candidate";
    assert!(matches!(fixture.call(Action::SaveTask {
        id: Some(task), version: Some(1), title: updated.into(), notes: String::new(), done: false, account: None,
    })?, Reply::Task(task) if task.title == updated));

    let _rollback = fixture.launch(previous)?;
    fixture.wait_for_revision(&previous_revision)?;
    assert!(matches!(
        fixture.call(Action::Tasks)?,
        Reply::Tasks(tasks) if tasks.len() == 1 && tasks[0].id == task && tasks[0].title == updated
    ));
    Ok(())
}
