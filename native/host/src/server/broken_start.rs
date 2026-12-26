//! A host starts with damaged files and says which ones they are.
use super::{Host, groups, plans, turns};
use crate::workspace::Workspace;
use anyhow::Result;
use std::fs;
use togle_session::{Action, DamagedFile, Reply};

const SESSION: u64 = (1 << 50) + 9;

fn damaged(host: &mut Host) -> Result<Vec<DamagedFile>> {
    match host.request(1, Action::HostInfo)? {
        Reply::HostInfo { damaged, .. } => Ok(damaged),
        other => anyhow::bail!("{other:?}"),
    }
}

#[test]
fn a_host_starts_without_the_files_that_a_power_loss_broke() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = |name: &str| root.path().join(name);
    let mut workspace = Workspace::open(root.path())?;
    workspace.save_task(None, None, "Water the beds".into(), String::new(), false)?;
    drop(workspace);
    let session = format!("terminal-sessions/{SESSION}.json");
    fs::create_dir_all(path("terminal-sessions"))?;
    let files: [(&str, &[u8]); 5] = [
        (session.as_str(), &[0; 64]),
        (groups::FILE, b""),
        (turns::FILE, br#"{"version":3,"by_"#),
        (plans::FILE, b"{"),
        ("workspace.json", &[0; 512]),
    ];
    for (name, text) in files {
        fs::write(path(name), text)?;
    }

    fs::write(path("data-version.json"), "{")?;
    crate::earlier_data::keep(root.path(), false)?;
    let unread = crate::earlier_data::unread(root.path());
    assert_eq!(unread.len(), 2, "the mark and the copy of all data");

    let mut host = Host::new(Workspace::start(root.path())?, root.path().to_owned())?;
    let mut told = damaged(&mut host)?;
    assert!(unread.iter().all(|file| told.contains(file)), "{told:?}");
    told.retain(|file| !unread.contains(file));
    for (name, text) in files {
        let kept = path(&format!("{name}.damaged"));
        assert_eq!(fs::read(&kept)?, text, "{name}");
        assert!(
            told.iter().any(|file| file.kept == kept),
            "{name}: {told:?}"
        );
    }
    assert_eq!(told.len(), files.len());
    assert!(host.saved.iter().all(|saved| saved.id != SESSION));
    // Everything works again, from an empty start.
    assert!(host.groups.read()?.made.is_empty());
    assert!(host.workspace.tasks().is_empty());
    let task =
        host.workspace
            .save_task(None, None, "Call the printer".into(), String::new(), false)?;
    assert!(task.id > 1);

    // It says so at every start until someone has read it.
    drop(host);
    let mut host = Host::new(Workspace::start(root.path())?, root.path().to_owned())?;
    assert_eq!(damaged(&mut host)?.len(), told.len() + unread.len());
    assert_eq!(host.workspace.tasks().len(), 1);
    assert!(matches!(host.request(1, Action::SeenDamage)?, Reply::Ok));
    assert!(damaged(&mut host)?.is_empty());
    drop(host);
    let mut host = Host::new(Workspace::start(root.path())?, root.path().to_owned())?;
    assert!(damaged(&mut host)?.is_empty());
    Ok(())
}
