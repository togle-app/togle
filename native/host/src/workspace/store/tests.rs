use super::super::{Workspace, large, now};
use super::*;

fn text(records: &Records) -> String {
    serde_json::to_string(records).unwrap()
}

/// A workspace that is too large to write with every change.
fn many(root: &Path) -> Result<Workspace> {
    let mut workspace = Workspace::open(root)?;
    let records = large::records(&workspace, root, 2_000, 60, 90);
    workspace.replace(records)?;
    Ok(workspace)
}

#[test]
fn a_small_workspace_is_one_file_as_before() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut workspace = Workspace::open(root.path())?;
    workspace.save_task(None, None, "One".into(), String::new(), false)?;
    assert!(!root.path().join(CHANGES).exists());
    let file = std::fs::read_to_string(root.path().join(FILE))?;
    assert_eq!(file, text(&workspace.records));
    assert!(!file.contains("\"changes\""));
    Ok(())
}

#[test]
fn a_large_workspace_only_writes_what_changed() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut workspace = many(root.path())?;
    let whole = std::fs::read(root.path().join(FILE))?;
    assert!(whole.len() > SMALL);
    let saved = workspace.save_task(None, None, "New".into(), String::new(), false)?;
    workspace.save_task(Some(5), Some(2), "Changed".into(), "Notes".into(), true)?;
    workspace.remove_task(saved.id, saved.version, None)?;
    workspace.remove_task(9, 2, None)?;
    workspace.save_meeting(None, None, "Planning".into(), None, None)?;
    let (_, mut run) = workspace.claim(3, 1, now(), false, None)?;
    run.state = togle_session::JobState::Finished;
    workspace.update_run(run)?;
    workspace.enable_job(4, 1, false, now())?;
    assert_eq!(std::fs::read(root.path().join(FILE))?, whole);
    let changes = std::fs::metadata(root.path().join(CHANGES))?.len();
    assert!(changes < 8 * 1024, "{changes}");
    // Another start finds the same, also when the host just ended.
    let again = Workspace::load(root.path())?;
    assert_eq!(text(&again.records), text(&workspace.records));
    // A start makes one file of both, which every version reads.
    let again = Workspace::open(root.path())?;
    assert!(!root.path().join(CHANGES).exists());
    let file: Records = serde_json::from_slice(&std::fs::read(root.path().join(FILE))?)?;
    assert!(file.changes.is_some());
    assert_eq!(
        text(&Records {
            changes: None,
            ..file
        }),
        text(&again.records)
    );
    Ok(())
}

#[test]
fn a_stop_in_the_middle_loses_nothing_that_was_saved() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut workspace = many(root.path())?;
    workspace.save_task(None, None, "First".into(), String::new(), false)?;
    let first = text(&workspace.records);
    workspace.save_task(None, None, "Second".into(), String::new(), false)?;
    let second = text(&workspace.records);
    drop(workspace);
    let path = root.path().join(CHANGES);
    let lines = std::fs::read(&path)?;
    let last = lines[..lines.len() - 1]
        .iter()
        .rposition(|byte| *byte == b'\n')
        .unwrap();
    let kept = |bytes: &[u8]| -> Result<String> {
        std::fs::write(&path, bytes)?;
        Ok(text(&Workspace::load(root.path())?.records))
    };
    // The last line is there in part, or as empty space after a power cut.
    for end in [last + 1, last + 2, lines.len() - 1] {
        assert_eq!(kept(&lines[..end])?, first);
    }
    let mut empty = lines[..=last].to_vec();
    empty.extend([0; 300]);
    assert_eq!(kept(&empty)?, first);
    empty.push(b'\n');
    assert_eq!(kept(&empty)?, first);
    assert_eq!(kept(&lines)?, second);
    // Damage in the middle is no reason to go on with half of it.
    let mut broken = lines.clone();
    broken[last - 5] = 0;
    std::fs::write(&path, &broken)?;
    assert!(Workspace::load(root.path()).is_err());
    std::fs::write(&path, &lines[..last + 4])?;
    // Nothing ever follows half a line.
    let mut workspace = Workspace::open(root.path())?;
    assert_eq!(text(&workspace.records), first);
    workspace.save_task(None, None, "Third".into(), String::new(), false)?;
    let third = text(&workspace.records);
    assert_eq!(text(&Workspace::load(root.path())?.records), third);
    Ok(())
}

#[test]
fn an_earlier_version_reads_the_file_and_its_changes_win() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut workspace = many(root.path())?;
    workspace.save_task(None, None, "Before".into(), String::new(), false)?;
    workspace.settle()?;
    drop(workspace);
    // The earlier version does not know the name of the file and drops it.
    let path = root.path().join(FILE);
    let mut file: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    assert_eq!(file["tasks"].as_array().unwrap().len(), 2_001);
    file.as_object_mut().unwrap().remove("changes");
    file["tasks"][0]["title"] = "Changed earlier".into();
    std::fs::write(&path, serde_json::to_vec(&file)?)?;
    std::fs::write(root.path().join(CHANGES), "{\"base\":\"other\"}\n{}\n")?;
    let mut workspace = Workspace::open(root.path())?;
    assert_eq!(workspace.tasks()[0].title, "Changed earlier");
    workspace.save_task(None, None, "After".into(), String::new(), false)?;
    let again = Workspace::open(root.path())?;
    assert_eq!(again.tasks().len(), 2_002);
    Ok(())
}

#[test]
fn many_changes_become_part_of_the_whole_file() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut workspace = many(root.path())?;
    for version in 2..702 {
        let notes = "x".repeat(1_800);
        workspace.save_task(Some(3), Some(version), "Task".into(), notes, false)?;
    }
    let changes = std::fs::metadata(root.path().join(CHANGES))?.len();
    assert!(changes < MOST_CHANGES);
    let again = Workspace::load(root.path())?;
    assert_eq!(text(&again.records), text(&workspace.records));
    Ok(())
}

#[test]
fn another_order_and_nested_records_come_back() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut workspace = many(root.path())?;
    let mut next = workspace.records.clone();
    next.tasks.swap(3, 8);
    next.inbox.link("letter".into(), 4, 7);
    next.past_jobs.insert(9, "Old report".into());
    next.ended_checks.insert(2);
    workspace.replace(next)?;
    let mut next = workspace.records.clone();
    next.inbox.link("other".into(), 4, 8);
    next.inbox.unlink(7);
    next.past_jobs.clear();
    next.tasks.retain(|task| task.id % 2 == 0);
    workspace.replace(next)?;
    let again = Workspace::load(root.path())?;
    assert_eq!(text(&again.records), text(&workspace.records));
    Ok(())
}

#[test]
fn several_requests_go_on_before_the_disk_has_their_changes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut workspace = many(root.path())?;
    let whole = std::fs::read(root.path().join(FILE))?;
    let scopes = [(); 3].map(|()| crate::save::Scope::open());
    for number in 0..40 {
        workspace.save_task(None, None, format!("Task {number}"), String::new(), false)?;
    }
    assert_eq!(workspace.tasks().len(), 2_040);
    for scope in scopes.into_iter().rev() {
        scope.wait()?;
    }
    assert_eq!(std::fs::read(root.path().join(FILE))?, whole);
    let again = Workspace::load(root.path())?;
    assert_eq!(text(&again.records), text(&workspace.records));
    Ok(())
}

#[test]
fn a_change_that_the_disk_refuses_is_undone_or_saved_later() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut workspace = many(root.path())?;
    let before = text(&workspace.records);
    // Nothing can be written to a folder.
    let path = root.path().join(CHANGES);
    std::fs::create_dir(&path)?;
    let add = |workspace: &mut Workspace, title: &str| {
        workspace.save_task(None, None, title.into(), String::new(), false)
    };
    // Someone who waits for the disk keeps what was there.
    assert!(add(&mut workspace, "Refused").is_err());
    assert_eq!(text(&workspace.records), before);
    // A request learns that its change is not saved. The host goes on with
    // it, and the disk gets it as soon as it takes anything again.
    let scope = crate::save::Scope::open();
    add(&mut workspace, "Waits")?;
    assert!(scope.wait().is_err());
    assert_eq!(workspace.tasks().len(), 2_001);
    std::fs::remove_dir(&path)?;
    let scope = crate::save::Scope::open();
    add(&mut workspace, "Later")?;
    scope.wait()?;
    let again = Workspace::load(root.path())?;
    assert_eq!(text(&again.records), text(&workspace.records));
    assert_eq!(again.tasks().len(), 2_002);
    Ok(())
}
