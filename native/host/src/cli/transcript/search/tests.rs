use super::*;

const IDLE: Turn = (7, (None, false));

/// The seconds until each of the next looks, when each one takes `took`.
fn pauses(search: &mut Search, turn: Turn, at: &mut Instant, took: Duration) -> Vec<f32> {
    let step = Duration::from_millis(100);
    let mut pauses = Vec::new();
    for _ in 0..8 {
        let ended = *at;
        // The host asks at every redraw.
        while !search.due(turn, *at) {
            *at += step;
        }
        pauses.push((*at - ended).as_secs_f32());
        *at += took;
        search.ended(*at, vec!["a lock".into()]);
    }
    pauses
}

#[test]
fn the_pause_grows_from_the_end_of_a_look_and_begins_anew_with_a_turn() {
    let mut search = Search::default();
    let mut at = Instant::now();
    let slow = Duration::from_secs(4);
    let pauses = |search: &mut Search, turn, at: &mut _| pauses(search, turn, at, slow);
    let grows = [0.4, 0.8, 1.6, 3.2, 6.4, 12.8, 15.0];
    let first = pauses(&mut search, IDLE, &mut at);
    assert_eq!((first[0], &first[1..]), (0.0, &grows[..]));
    assert_eq!(pauses(&mut search, IDLE, &mut at), [15.0; 8]);
    // A turn begins and ends. Then another program has the terminal.
    for turn in [
        (7, (Some(1), true)),
        (7, (Some(1), false)),
        (8, (None, false)),
    ] {
        let anew = pauses(&mut search, turn, &mut at);
        assert_eq!((anew[0], &anew[1..]), (0.4, &grows[..]), "{turn:?}");
        assert_eq!(pauses(&mut search, turn, &mut at), [15.0; 8]);
    }
}

#[test]
fn other_locks_shorten_the_pause() {
    let mut search = Search::default();
    let mut at = Instant::now();
    pauses(&mut search, IDLE, &mut at, FIRST);
    pauses(&mut search, IDLE, &mut at, FIRST);
    let due = |search: &mut Search, after| search.due(IDLE, at + after);
    assert!(!due(&mut search, LAST - FIRST) && due(&mut search, LAST));
    search.ended(at, vec!["a lock".into(), "a worker".into()]);
    assert!(due(&mut search, FIRST));
    search.ended(at, vec!["a lock".into(), "a worker".into()]);
    assert!(!due(&mut search, FIRST) && due(&mut search, FIRST * 2));
    search.ended(at, Vec::new());
    assert!(due(&mut search, FIRST));
}

/// Set for the test that runs with a data folder of its own.
const OWN_DATA: &str = "TOGLE_TEST_SEARCH_FOLDER";

#[test]
#[cfg(any(windows, target_os = "linux"))]
fn redraws_look_for_nothing_and_the_first_turn_finds_the_conversation() -> anyhow::Result<()> {
    if let Some(root) = std::env::var_os(OWN_DATA) {
        return one_session(std::path::Path::new(&root));
    }
    let root = tempfile::tempdir()?;
    let done = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "cli::transcript::search::tests::redraws_look_for_nothing_and_the_first_turn_finds_the_conversation",
        ])
        .env(OWN_DATA, root.path())
        .env("TOGLE_NATIVE_DEV_DATA", root.path().join("data"))
        .status()?;
    anyhow::ensure!(done.success() && root.path().join("completed").exists());
    Ok(())
}

#[cfg(any(windows, target_os = "linux"))]
fn one_session(root: &std::path::Path) -> anyhow::Result<()> {
    use crate::{
        cli::{Launch, State, requests::Requests, resume, scripted},
        local::{self, Account},
        process::Stage,
    };
    use std::{fs, sync::Arc};
    use togle_session::Provider::Codex;

    const ID: &str = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
    let (home, folder) = (root.join("codex"), root.join("project"));
    let locks = home.join("thread-writer-locks");
    fs::create_dir_all(&folder)?;
    fs::create_dir_all(&locks)?;
    Account::note_for_test(&root.join("data"), Codex, "test", &home);
    let mut launch = resume::Launch::record(&local::account(Codex, "test")?, &folder)?;
    let pid = std::process::id();
    launch.runs_as(pid);
    let lock = fs::File::create(locks.join(format!("{ID}.lock")))?;
    lock.try_lock()?;
    let archive = serde_json::from_value(serde_json::json!({
        "session": {"id": 18, "pid": pid, "folder": folder,
            "cli": {"provider": "codex", "name": "Test", "id": "test"}},
        "draft": {"text": "", "version": 0},
        "messages": [], "queue": [], "next": 0
    }))?;
    let requests = Arc::new(Requests::new(0, true));
    let mut state = State::new(root.join("18.json"), archive, requests);
    state.launch = Some(Launch::Codex(launch));
    let frame = |line: &str| {
        let mut frame = scripted::screen(&format!("{line}\n\n› \n\n  gpt · 80% left"));
        frame.cursor = Some((2, 2));
        frame
    };
    let (stage, port, _typed) = Stage::new(frame(""));
    let mut looks = std::collections::BTreeSet::new();
    let mut play = |state: &mut State, line: &str, time: Duration| {
        looks.clear();
        let start = Instant::now();
        for turn in 0.. {
            if start.elapsed() >= time || state.archive.resume.is_some() {
                break;
            }
            stage.show(frame(&format!("{line}{}", ["", " "][turn % 2])));
            state.status(&port);
            looks.extend(state.follow.last.map(|(at, _)| at));
            std::thread::sleep(Duration::from_millis(20));
        }
        looks.len()
    };
    // Nobody has asked anything, so Codex has no record yet.
    let looks = play(&mut state, "• Welcome.", Duration::from_secs(4));
    assert!((2..=4).contains(&looks), "{looks} looks in four seconds");
    assert!(state.archive.resume.is_none());
    let now = chrono::DateTime::from_timestamp_millis(super::super::now() as i64).unwrap();
    let day = home.join(now.format("sessions/%Y/%m/%d").to_string());
    fs::create_dir_all(&day)?;
    let meta = serde_json::json!({"type": "session_meta", "payload": {"id": ID,
        "source": "cli", "cwd": folder, "timestamp": now.to_rfc3339()}});
    fs::write(
        day.join(format!("rollout-test-{ID}.jsonl")),
        format!("{meta}\n"),
    )?;
    let working = "• Working (2s • esc to interrupt)";
    let start = Instant::now();
    play(&mut state, working, Duration::from_secs(10));
    let found = state
        .archive
        .resume
        .as_ref()
        .map(|record| record.thread.as_str());
    assert_eq!(found, Some(ID));
    assert!(start.elapsed() < Duration::from_secs(2), "it took too long");
    // Once for the search and once for the proof, which isn't made again.
    for _ in 0..50 {
        state.status(&port);
        std::thread::sleep(Duration::from_millis(20));
    }
    #[cfg(windows)]
    assert_eq!(super::super::questions(&locks), 2);
    fs::write(root.join("completed"), b"")?;
    Ok(())
}
