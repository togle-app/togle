use super::*;

const DAY: &str = "2026-12-25";
const PLENTY: u64 = 1 << 40;
const EARLIER: &str = r#"{"tasks":["Call the printer"]}"#;

fn write(root: &Path, name: &str, body: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

/// A folder as an earlier version leaves it.
fn earlier() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    for (name, body) in [
        ("workspace.json", EARLIER),
        ("workspace.changes", "one change\n"),
        ("history.db", "older runs"),
        ("terminal-sessions/7.json", r#"{"title":"Release"}"#),
        ("calls/index.sealed", "sealed"),
        ("claude/work/togle-profile.json", r#"{"name":"Work"}"#),
        ("claude/work/.credentials.json", "sign-in"),
        ("claude/work/projects/one.jsonl", "a long conversation"),
        ("agent-programs/codex/codex.exe", "a program"),
        ("meeting-audio/3/1.tma", "a recording"),
        ("pasted/paste-20260915-120000.png", "a picture"),
        ("host.lock", ""),
        ("host.log", "words"),
        (".tmpA1b2", "half a file"),
    ] {
        write(root.path(), name, body);
    }
    root
}

/// Every file below a folder with what it says.
fn all(root: &Path) -> Vec<(PathBuf, String)> {
    let mut known = Vec::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(root).unwrap().to_owned();
                known.push((name, fs::read_to_string(&path).unwrap()));
            }
        }
    }
    known.sort();
    known
}

/// The complete copies, the staged ones last.
fn names(root: &Path) -> Vec<PathBuf> {
    let Copies { finished, staged } = copies(root).unwrap();
    finished.into_iter().chain(staged).collect()
}

fn tasks(root: &Path) -> String {
    fs::read_to_string(root.join("workspace.json")).unwrap()
}

fn start(root: &Path) -> Result<Option<PathBuf>> {
    keep_with(root, false, DAY, |_| Ok(PLENTY))
}

#[test]
fn earlier_data_gets_one_copy_with_every_record() {
    let root = earlier();
    let before = all(root.path());
    let copy = start(root.path()).unwrap().unwrap();
    assert_eq!(copy, root.path().join("data-before-update-2026-12-25"));
    let names: Vec<_> = all(&copy).into_iter().map(|(name, _)| name).collect();
    let expected = [
        "calls/index.sealed",
        "claude/work/togle-profile.json",
        "history.db",
        "pasted/paste-20260915-120000.png",
        "terminal-sessions/7.json",
        "workspace.changes",
        "workspace.json",
    ];
    assert_eq!(names, expected.map(PathBuf::from));
    for (name, body) in all(&copy) {
        assert!(before.contains(&(name, body)));
    }
    // The data itself is as it was, and only the mark is new.
    let after = all(root.path());
    let added =
        |name: &Path| name == Path::new(MARK) || name.starts_with(copy.file_name().unwrap());
    let after: Vec<_> = after.into_iter().filter(|(name, _)| !added(name)).collect();
    assert_eq!(after, before);
    assert_eq!(copy_of(root.path()), Some(copy));
    assert!(!root.path().join(PARTIAL).exists());
}

#[test]
fn the_second_start_makes_no_second_copy() {
    let root = earlier();
    let copy = start(root.path()).unwrap().unwrap();
    // The new version works with the data between the two starts.
    write(root.path(), "workspace.json", "new");
    write(root.path(), "plans.json", "new");
    let again = keep_with(root.path(), false, "2026-12-26", |_| {
        panic!("a second start needs no room")
    });
    assert_eq!(again.unwrap(), None);
    assert_eq!(names(root.path()), std::slice::from_ref(&copy));
    assert_eq!(tasks(&copy), EARLIER);
}

#[test]
fn without_room_nothing_changes() {
    let root = earlier();
    let before = all(root.path());
    let error = keep_with(root.path(), false, DAY, |_| Ok(SPARE)).unwrap_err();
    let said = error.to_string();
    assert!(said.starts_with("Free 1 MB on the disk with "), "{said}");
    assert!(said.ends_with("Your data is unchanged."), "{said}");
    assert_eq!(all(root.path()), before);
    assert_eq!(copy_of(root.path()), None);
    // With room again, the next start makes the copy.
    assert!(start(root.path()).unwrap().is_some());
}

#[test]
fn a_copy_that_fails_leaves_nothing_behind() {
    let root = earlier();
    let before = all(root.path());
    let records = records(root.path()).unwrap();
    let partial = root.path().join(PARTIAL);
    // The copy can't take the place of something that is already there.
    write(&partial, "workspace.json", "in the way");
    let error = copy_all(root.path(), &partial, &records).unwrap_err();
    assert!(format!("{error:#}").contains("workspace.json"));
    // A start clears what an earlier one left before it was done.
    let copy = start(root.path()).unwrap().unwrap();
    assert!(!partial.exists());
    assert_eq!(
        fs::read_to_string(copy.join("workspace.json")).unwrap(),
        before
            .iter()
            .find(|(name, _)| name == Path::new("workspace.json"))
            .unwrap()
            .1
    );
}

#[test]
fn a_new_folder_gets_no_copy() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "host.lock", "");
    assert_eq!(start(root.path()).unwrap(), None);
    write(root.path(), "workspace.json", "first");
    assert_eq!(start(root.path()).unwrap(), None);
    assert!(names(root.path()).is_empty());
    assert_eq!(copy_of(root.path()), None);
}

#[test]
fn a_checked_start_copies_but_does_not_take_the_data() {
    let root = earlier();
    let staged = |day| keep_with(root.path(), true, day, |_| Ok(PLENTY)).unwrap();
    let first = staged(DAY).unwrap();
    assert!(!root.path().join(MARK).exists());
    // The same data needs no other copy.
    assert_eq!(staged("2026-12-26"), None);
    assert_eq!(names(root.path()), [first]);
    // The earlier version went on with the data, so that copy is too old.
    write(root.path(), "workspace.json", "a later change");
    let second = staged("2026-12-27").unwrap();
    assert_eq!(names(root.path()), std::slice::from_ref(&second));
    assert_eq!(tasks(&second), "a later change");
    // The update is through, and this version may write from now on.
    settle(root.path()).unwrap();
    let second = root.path().join("data-before-update-2026-12-27");
    assert_eq!(copy_of(root.path()), Some(second.clone()));
    write(root.path(), "workspace.json", "new");
    assert_eq!(start(root.path()).unwrap(), None);
    assert_eq!(names(root.path()), [second]);
}

#[test]
fn a_start_without_a_check_goes_on_from_a_staged_copy() {
    let root = earlier();
    let staged = |root: &Path| keep_with(root, true, DAY, |_| Ok(PLENTY)).unwrap();
    staged(root.path()).unwrap();
    let copy = start(root.path()).unwrap().unwrap();
    assert_eq!(copy, root.path().join("data-before-update-2026-12-25"));
    assert_eq!(names(root.path()), std::slice::from_ref(&copy));
    assert_eq!(copy_of(root.path()), Some(copy));

    let root = earlier();
    let old = staged(root.path()).unwrap();
    write(root.path(), "workspace.json", "a later change");
    let copy = start(root.path()).unwrap().unwrap();
    assert_eq!(tasks(&copy), "a later change");
    assert!(!old.exists());
    assert_eq!(names(root.path()), [copy]);
}

/// A copy of the earlier data, after which this version changed the data.
fn changed() -> (tempfile::TempDir, PathBuf) {
    let root = earlier();
    let copy = start(root.path()).unwrap().unwrap();
    write(root.path(), "workspace.json", "new");
    (root, copy)
}

#[test]
fn a_lost_mark_leaves_the_copy_and_puts_a_new_one_beside_it() {
    for staged in [false, true] {
        let (root, copy) = changed();
        fs::remove_file(root.path().join(MARK)).unwrap();
        let next = keep_with(root.path(), staged, DAY, |_| Ok(PLENTY));
        let next = next.unwrap().unwrap();
        assert_eq!((tasks(&copy), tasks(&next)), (EARLIER.into(), "new".into()));
        // An update that is through deletes neither of them.
        settle(root.path()).unwrap();
        let next = root.path().join("data-before-update-2026-12-25-2");
        assert_eq!(names(root.path()), [copy.clone(), next.clone()]);
        assert_eq!((tasks(&copy), tasks(&next)), (EARLIER.into(), "new".into()));
        assert_eq!(copy_of(root.path()), Some(next));
    }
}

/// Every start leaves the folder as it is.
#[track_caller]
fn stays(root: &Path) {
    let before = all(root);
    for staged in [true, false] {
        keep(root, staged).unwrap();
        settle(root).unwrap();
    }
    assert_eq!(all(root), before);
}

/// The copies from starts that could not read the mark.
fn unsure(root: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(root).unwrap().map(|entry| entry.unwrap());
    let known = |name: &OsStr| name.to_string_lossy().starts_with(UNSURE);
    let all = all.filter(|entry| known(&entry.file_name()));
    all.map(|entry| entry.path()).collect()
}

#[test]
fn a_damaged_mark_gets_a_copy_that_nobody_takes_for_the_earlier_data() {
    for words in ["", "{", "{}", r#"{"version":"three"}"#, "\0\0\0\0"] {
        for staged in [true, false] {
            let (root, copy) = changed();
            write(root.path(), MARK, words);
            if staged {
                // It can go back to the earlier version from here.
                keep(root.path(), true).unwrap();
                keep(root.path(), true).unwrap();
                assert_eq!(tasks(root.path()), "new");
                let mark = fs::read_to_string(root.path().join(MARK));
                assert_eq!(mark.unwrap(), words);
                assert!(unread(root.path()).is_empty());
                settle(root.path()).unwrap();
            } else {
                keep(root.path(), false).unwrap();
            }
            let made = unsure(root.path());
            assert_eq!((made.len(), tasks(&made[0])), (1, "new".into()), "{words}");
            // The copy of the earlier data stays the only one.
            assert_eq!(names(root.path()), std::slice::from_ref(&copy));
            assert_eq!(tasks(&copy), EARLIER);
            assert_eq!(copy_of(root.path()), None);
            let kept: Vec<_> = unread(root.path())
                .into_iter()
                .map(|one| one.kept)
                .collect();
            assert_eq!(
                kept,
                [
                    root.path().join("data-version.json.damaged"),
                    made[0].clone()
                ]
            );
            assert_eq!(fs::read_to_string(&kept[0]).unwrap(), words);
            write(root.path(), "workspace.json", "newer");
            stays(root.path());
        }
    }
}

#[test]
fn updates_that_only_check_a_damaged_mark_leave_one_copy() {
    let (root, _) = changed();
    write(root.path(), MARK, "{");
    for words in ["newer", "newest"] {
        write(root.path(), "workspace.json", words);
        keep(root.path(), true).unwrap();
        let made = unsure(root.path());
        assert_eq!((made.len(), tasks(&made[0])), (1, words.into()));
        assert!(made[0].to_string_lossy().ends_with(STAGED));
    }
    keep(root.path(), false).unwrap();
    let made = unsure(root.path());
    assert_eq!((made.len(), tasks(&made[0])), (1, "newest".into()));
    assert!(!made[0].to_string_lossy().ends_with(STAGED));
}

#[cfg(windows)]
fn link(from: &Path, to: &Path) {
    let made = std::process::Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        // It takes a forward slash for an option.
        .args([from, to].map(|path| path.components().collect::<PathBuf>()))
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
}

#[cfg(unix)]
fn link(from: &Path, to: &Path) {
    std::os::unix::fs::symlink(to, from).unwrap();
}

#[test]
fn a_folder_on_another_disk_is_in_the_copy() {
    let root = earlier();
    let other = tempfile::tempdir().unwrap();
    write(other.path(), "8.json", "moved");
    write(other.path(), "togle-profile.json", "Home");
    let sessions = root.path().join("terminal-sessions");
    link(&sessions.join("moved"), other.path());
    link(&root.path().join("notes"), other.path());
    link(&root.path().join("claude/home"), other.path());
    // These lead back to the data.
    link(&sessions.join("above"), root.path());
    link(&other.path().join("again"), other.path());
    let copy = start(root.path()).unwrap().unwrap();
    let read = |name: &str| fs::read_to_string(copy.join(name)).unwrap();
    assert_eq!(read("terminal-sessions/moved/8.json"), "moved");
    assert_eq!(read("notes/8.json"), "moved");
    assert_eq!(read("claude/home/togle-profile.json"), "Home");
    assert!(!copy.join("claude/home/8.json").exists());
    assert!(!copy.join("terminal-sessions/above").exists());
    assert!(!copy.join("notes/again").exists());
    assert_eq!(read("terminal-sessions/7.json"), r#"{"title":"Release"}"#);
}

#[test]
fn a_damaged_mark_changes_nothing_without_room_for_a_copy() {
    let (root, _) = changed();
    write(root.path(), MARK, "{");
    let before = all(root.path());
    let error = keep_unsure(root.path(), false, DAY, |_| Ok(SPARE)).unwrap_err();
    assert!(error.to_string().starts_with("Free 1 MB"), "{error}");
    assert_eq!(all(root.path()), before);
}

#[test]
fn a_mark_without_the_right_to_read_it_changes_nothing() {
    let (root, copy) = changed();
    let mark = root.path().join(MARK);
    let written = fs::read(&mark).unwrap();
    #[cfg(windows)]
    let allow = |read: bool| {
        // Everyone, and only the reading of what is in the file.
        let how: &[&str] = match read {
            true => &["/remove:d", "*S-1-1-0"],
            false => &["/deny", "*S-1-1-0:(RD)"],
        };
        let mut set = std::process::Command::new("icacls");
        assert!(set.arg(&mark).args(how).output().unwrap().status.success());
    };
    #[cfg(unix)]
    let allow = |read: bool| {
        use std::os::unix::fs::PermissionsExt;
        let mode = if read { 0o600 } else { 0 };
        fs::set_permissions(&mark, fs::Permissions::from_mode(mode)).unwrap();
    };
    allow(false);
    if fs::read(&mark).is_ok() {
        // The administrator of a Linux computer reads every file.
        return;
    }
    for staged in [true, false] {
        let error = keep(root.path(), staged).unwrap_err().to_string();
        assert!(error.starts_with("Togle could not open"), "{error}");
    }
    assert!(settle(root.path()).is_err() && unsure(root.path()).is_empty());
    assert_eq!(names(root.path()), std::slice::from_ref(&copy));
    allow(true);
    assert_eq!(fs::read(&mark).unwrap(), written);
    assert_eq!(tasks(&copy), EARLIER);
    assert_eq!(copy_of(root.path()), Some(copy));
}

#[test]
fn a_later_version_keeps_its_mark_and_its_copies() {
    let (root, copy) = changed();
    let later = root.path().join("data-before-update-2027-02-01");
    write(&later, "workspace.json", "of version 2");
    let mark = r#"{"version":3,"copy":"data-before-update-2027-02-01","more":{"one":1}}"#;
    write(root.path(), MARK, mark);
    stays(root.path());
    assert_eq!(names(root.path()), [copy, later.clone()]);
    assert_eq!(copy_of(root.path()), Some(later));
}

#[test]
fn the_newest_copy_of_a_day_is_the_last() {
    let root = tempfile::tempdir().unwrap();
    for name in ["2026-12-25-10", "2026-12-25-2", "2027-01-02", "2026-12-25"] {
        write(root.path(), &format!("{COPY}-{name}/workspace.json"), "");
    }
    let order = ["2026-12-25", "2026-12-25-2", "2026-12-25-10", "2027-01-02"];
    let order = order.map(|name| root.path().join(format!("{COPY}-{name}")));
    assert_eq!(copies(root.path()).unwrap().finished, order);
}

#[test]
fn an_earlier_mark_counts_as_earlier_data() {
    let root = earlier();
    let older = root.path().join("data-before-update-2026-01-01");
    write(&older, "workspace.json", "of an even earlier version");
    write(root.path(), MARK, r#"{"version":1}"#);
    let copy = start(root.path()).unwrap().unwrap();
    assert!(copy.join(MARK).is_file());
    assert_eq!(read_mark(root.path()).unwrap().unwrap().version, VERSION);
    assert_eq!(names(root.path()), [older, copy]);
}

/// How long a start waits for the copy of a large folder.
#[test]
#[ignore = "it writes 400 MB and prints the time"]
fn the_time_for_a_large_folder() {
    // On the disk that has the data, and not in the memory of the system.
    let place = std::env::var_os("TOGLE_NATIVE_DEV_DATA").map(PathBuf::from);
    let root = tempfile::tempdir_in(place.unwrap()).unwrap();
    let mut left: usize = 200 << 20;
    let mut file = |name: String, size: usize| {
        left -= size;
        let mut body = vec![0; size];
        getrandom::fill(&mut body).unwrap();
        let path = root.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
        left
    };
    file("history.db".into(), 40 << 20);
    file("workspace.json".into(), 2 << 20);
    let mut count = 2;
    // Notes, drafts and logs of sessions, most of them small.
    while file(
        format!("terminal-sessions/{count}.bin"),
        1_000 + count * 7919 % 60_000,
    ) > 61_000
    {
        count += 1;
    }
    let began = std::time::Instant::now();
    keep(root.path(), false).unwrap();
    println!("{count} files, 200 MB: {:?}", began.elapsed());
    let copy = copy_of(root.path()).unwrap();
    fs::remove_file(root.path().join(MARK)).unwrap();
    let began = std::time::Instant::now();
    keep(root.path(), false).unwrap();
    println!("the comparison with it: {:?}", began.elapsed());
    assert_eq!(copy_of(root.path()), Some(copy));
}

#[test]
fn the_disk_says_how_much_room_it_has() {
    let root = tempfile::tempdir().unwrap();
    assert!(free_space(root.path()).unwrap() > 0);
}
