//! A host that opens the data of an earlier version for the first time.
use super::{Running, endpoint, fixture_host, until};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
};
use togle_native_host::Client;
use togle_session::{Action, Reply};

const MARK: &str = "data-version.json";

/// Starts a host on this data, asks for the copy and saves a task.
fn run(dir: &Path, data: &Path, title: &str) -> Option<PathBuf> {
    run_and_read(dir, data, title).0
}

/// Returns what the host wrote into its log as well.
fn run_and_read(dir: &Path, data: &Path, title: &str) -> (Option<PathBuf>, String) {
    let endpoint = endpoint(dir);
    let mut serve = fixture_host();
    serve
        .arg(&endpoint)
        .arg("serve")
        .env("TOGLE_NATIVE_DEV_DATA", data)
        .env_remove("TOGLE_NATIVE_UPDATE_GATE")
        .stderr(Stdio::piped());
    let mut host = Running(serve.spawn().unwrap());
    let mut client = until(|| Client::connect(&endpoint).ok());
    let Reply::HostInfo { earlier_data, .. } = client.call(Action::HostInfo).unwrap() else {
        panic!("Expected the host")
    };
    let task = Action::SaveTask {
        id: None,
        version: None,
        title: title.into(),
        notes: String::new(),
        done: false,
        account: None,
    };
    assert!(matches!(client.call(task).unwrap(), Reply::Task(_)));
    client.call(Action::Shutdown).unwrap();
    drop(client);
    assert!(until(|| host.0.try_wait().unwrap()).success());
    let mut log = String::new();
    let mut said = host.0.stderr.take().unwrap();
    said.read_to_string(&mut log).unwrap();
    (earlier_data, log)
}

fn copies(data: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(data).unwrap().map(|entry| entry.unwrap());
    let copy = |name: &str| name.starts_with("data-before-update");
    let copies = all.filter(|entry| copy(&entry.file_name().to_string_lossy()));
    copies.map(|entry| entry.path()).collect()
}

#[test]
fn the_first_start_keeps_one_copy_of_earlier_data() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    assert_eq!(run(dir.path(), &data, "Call the printer"), None);
    assert!(copies(&data).is_empty());
    // An earlier version leaves the same files without the mark.
    fs::remove_file(data.join(MARK)).unwrap();
    let earlier = fs::read(data.join("workspace.json")).unwrap();

    let (copy, log) = run_and_read(dir.path(), &data, "Book the train");
    let copy = copy.unwrap();
    let place = copy.display().to_string();
    let lines = log.lines().filter(|line| line.contains(&place));
    assert_eq!(lines.count(), 1, "{log}");
    assert_eq!(copy.parent(), Some(data.as_path()));
    assert_eq!(fs::read(copy.join("workspace.json")).unwrap(), earlier);
    assert_ne!(fs::read(data.join("workspace.json")).unwrap(), earlier);

    let again = run(dir.path(), &data, "Water the plants");
    assert_eq!(again.as_ref(), Some(&copy));
    assert_eq!(copies(&data), std::slice::from_ref(&copy));

    // The copy opens like any other data, with the one task in it.
    let restored = dir.path().join("restored");
    fs::rename(copy, &restored).unwrap();
    run(dir.path(), &restored, "After the restore");
    let tasks = fs::read_to_string(restored.join("workspace.json")).unwrap();
    assert!(tasks.contains("Call the printer") && !tasks.contains("Book the train"));
}

#[test]
fn a_host_with_a_broken_mark_copies_the_data_before_it_starts() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    run(dir.path(), &data, "Call the printer");
    fs::remove_file(data.join(MARK)).unwrap();
    let earlier = fs::read(data.join("workspace.json")).unwrap();
    let copy = run(dir.path(), &data, "Book the train").unwrap();

    fs::write(data.join(MARK), "{").unwrap();
    let before = fs::read(data.join("workspace.json")).unwrap();
    let (named, log) = run_and_read(dir.path(), &data, "Water the plants");
    assert_eq!(named, None);
    let lines = log.lines().filter(|line| line.contains(MARK));
    assert_eq!(lines.count(), 1, "{log}");
    assert_eq!(copies(&data), std::slice::from_ref(&copy));
    assert_eq!(fs::read(copy.join("workspace.json")).unwrap(), earlier);
    let kept = |name: &str| fs::read(data.join(name)).unwrap();
    assert_eq!(kept("data-version.json.damaged"), b"{");
    let mark: serde_json::Value = serde_json::from_slice(&kept(MARK)).unwrap();
    let unsure = data.join(mark["unread"]["copy"].as_str().unwrap());
    assert_eq!(fs::read(unsure.join("workspace.json")).unwrap(), before);

    // The next start has a mark again and copies nothing.
    let (_, log) = run_and_read(dir.path(), &data, "Call Ada");
    assert!(!log.contains(MARK), "{log}");
}

#[test]
fn a_host_that_cannot_copy_earlier_data_does_not_start() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    run(dir.path(), &data, "Call the printer");
    fs::remove_file(data.join(MARK)).unwrap();
    let earlier = fs::read(data.join("workspace.json")).unwrap();
    // A file is in the way of the copy.
    fs::write(data.join("data-before-update.partial"), "").unwrap();
    let refused = fixture_host()
        .arg(endpoint(dir.path()))
        .arg("serve")
        .env("TOGLE_NATIVE_DEV_DATA", &data)
        .env_remove("TOGLE_NATIVE_UPDATE_GATE")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("Togle could not copy your data before this update. Your data in "));
    assert_eq!(fs::read(data.join("workspace.json")).unwrap(), earlier);
    assert!(!data.join(MARK).exists());
}
