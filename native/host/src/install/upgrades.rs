use super::*;
use std::io::Read;

fn releases(provider: Provider, version: &str, history: &[&'static str]) -> Catalog {
    let name = format!("{}{}", provider.key(), std::env::consts::EXE_SUFFIX);
    let binary = match provider {
        Provider::Codex => PathBuf::from("vendor/test/bin").join(name),
        _ => PathBuf::from(name),
    };
    let package = Package {
        version: version.into(),
        url: String::new(),
        digest: String::new(),
        binary,
    };
    Catalog::new(provider, package, history.iter().copied()).unwrap()
}

fn extract(releases: &Catalog, stage: &Path) -> Result<()> {
    let binary = stage.join("package").join(&releases.target.binary);
    fs::create_dir_all(binary.parent().unwrap())?;
    fs::write(binary, &releases.target.version)?;
    Ok(())
}

#[test]
fn the_old_program_stays_open_and_selected_until_the_new_directory_is_published() {
    for provider in [Provider::Codex, Provider::Claude] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("agent-programs");
        let first = releases(provider, "1.0.9", &[]);
        let next = releases(provider, "1.0.10", &["1.0.9", "1.0.10"]);
        assert!(next.active(&root).is_none());
        assert!(needs_install(None, None));
        let old = publish(&first, &root, |stage| extract(&first, stage)).unwrap();
        let mut running = fs::File::open(&old).unwrap();
        let (program, version) = next.active(&root).unwrap();
        assert_eq!(program, old);
        assert_eq!(version.installed, "1.0.9");
        assert_eq!(version.available.as_deref(), Some("1.0.10"));
        assert!(needs_install(Some(&old), Some(version)));
        // An explicit override to the very same file has no managed source.
        assert!(!needs_install(Some(&old), None));

        let new = publish(&next, &root, |stage| {
            extract(&next, stage)?;
            assert_eq!(next.active(&root).unwrap().0, old);
            Ok(())
        })
        .unwrap();
        let (program, version) = next.active(&root).unwrap();
        assert_eq!(program, new);
        assert_ne!(program, old);
        assert_eq!(version.installed, "1.0.10");
        assert!(version.available.is_none());
        assert!(!needs_install(Some(&new), Some(version)));
        assert_eq!(fs::read_to_string(&program).unwrap(), "1.0.10");
        let mut contents = String::new();
        running.read_to_string(&mut contents).unwrap();
        assert_eq!(contents, "1.0.9");
        assert_eq!(fs::read_to_string(&old).unwrap(), contents);
        let already = publish(&next, &root, |_| panic!("unexpected download")).unwrap();
        assert_eq!(already, new);
    }
}

#[test]
fn a_failed_update_keeps_the_previous_launch_and_can_be_retried() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let first = releases(Provider::Claude, "2.1.9", &[]);
    let next = releases(Provider::Claude, "2.1.10", &["2.1.9"]);
    let old = publish(&first, root, |stage| extract(&first, stage)).unwrap();
    let failed = publish(&next, root, |stage| {
        extract(&next, stage)?;
        Err(anyhow!("verification failed"))
    });
    assert!(failed.is_err());
    assert!(publish(&next, root, |_| Ok(())).is_err());
    assert!(!root.join(&next.destination).exists());
    let (program, version) = next.active(root).unwrap();
    assert_eq!(program, old);
    assert!(needs_install(Some(&program), Some(version)));
    publish(&next, root, |stage| extract(&next, stage)).unwrap();
    assert_ne!(next.active(root).unwrap().0, old);
}

#[test]
fn a_worker_failure_keeps_the_active_version_and_only_reports_on_that_install() {
    let provider = Provider::Codex;
    let Some(releases) = catalog(provider) else {
        return;
    };
    let program = PathBuf::from("previous-codex");
    let mut agent = InstalledAgent {
        provider,
        executable: Some(program.clone()),
        managed: Some(ManagedAgentVersion {
            installed: "0.0.1".into(),
            available: Some(releases.target.version.clone()),
        }),
        can_install: false,
        installing: false,
        install_progress: None,
        install_error: None,
    };
    let mut installer = Installer::default();
    let (sender, result) = std::sync::mpsc::sync_channel(1);
    installer.pending.insert(
        provider,
        Pending {
            result,
            progress: Arc::new(Progress::default()),
        },
    );
    installer.status(&mut agent);
    assert!(agent.installing && agent.install_progress.is_some());
    sender.send(Err(anyhow!("verification failed"))).unwrap();
    installer.status(&mut agent);
    assert!(!agent.installing && agent.install_progress.is_none());
    assert!(agent.can_install);
    assert_eq!(agent.install_error.as_deref(), Some("verification failed"));
    assert_eq!(agent.executable.as_ref(), Some(&program));
    assert_eq!(agent.managed.as_ref().unwrap().installed, "0.0.1");

    agent.managed = None;
    installer.status(&mut agent);
    assert!(!agent.can_install && agent.install_error.is_none());
}

#[test]
fn unknown_directories_are_ignored_and_a_newer_approved_install_never_downgrades() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let unknown = releases(Provider::Codex, "99.0.0", &[]);
    let newer = releases(Provider::Codex, "1.10.0", &[]);
    let rollback = releases(Provider::Codex, "1.9.0", &["1.10.0"]);
    publish(&unknown, root, |stage| extract(&unknown, stage)).unwrap();
    assert!(rollback.active(root).is_none());
    publish(&rollback, root, |stage| extract(&rollback, stage)).unwrap();
    let selected = publish(&newer, root, |stage| extract(&newer, stage)).unwrap();
    let (path, version) = rollback.active(root).unwrap();
    assert_eq!(path, selected);
    assert!(version.available.is_none());
    let kept = publish(&rollback, root, |_| panic!("downgrade")).unwrap();
    assert_eq!(kept, selected);
}

#[test]
fn a_destination_created_during_download_is_never_replaced() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let next = releases(Provider::Claude, "2.1.10", &[]);
    let occupied = root.join(&next.destination);
    let sentinel = occupied.join("keep");
    let result = publish(&next, root, |stage| {
        extract(&next, stage)?;
        fs::create_dir(&occupied)?;
        fs::write(&sentinel, "untouched")?;
        Ok(())
    });
    assert!(result.is_err());
    assert!(publish(&next, root, |_| panic!("unexpected download")).is_err());
    assert_eq!(fs::read_to_string(sentinel).unwrap(), "untouched");
    assert!(next.active(root).is_none());
}

#[cfg(unix)]
#[test]
fn a_link_to_an_older_version_cannot_impersonate_the_new_release() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let first = releases(Provider::Codex, "1.1.0", &[]);
    let next = releases(Provider::Codex, "1.2.0", &["1.1.0"]);
    let old = publish(&first, root, |stage| extract(&first, stage)).unwrap();
    std::os::unix::fs::symlink(root.join(&first.destination), root.join(&next.destination))
        .unwrap();
    assert_eq!(next.active(root).unwrap().0, old);
    assert!(publish(&next, root, |_| panic!("unexpected download")).is_err());
    assert_eq!(fs::read_to_string(old).unwrap(), "1.1.0");
}
