use super::*;

const IDLE: Sign = Sign {
    pid: 7,
    entered: 0,
    turn: (None, false),
};

/// The seconds until each of the next looks, when each one takes `took`.
fn pauses(search: &mut Search, sign: Sign, at: &mut Instant, took: Duration) -> Vec<f32> {
    let step = Duration::from_millis(100);
    let mut pauses = Vec::new();
    for _ in 0..8 {
        let ended = *at;
        // The host asks at every redraw.
        while !search.due(sign, *at) {
            *at += step;
        }
        pauses.push((*at - ended).as_secs_f32());
        *at += took;
        search.ended(*at, vec!["a lock".into()]);
    }
    pauses
}

#[test]
fn the_pause_grows_from_the_end_of_a_look_and_begins_anew_with_a_sign() {
    let mut search = Search::default();
    let mut at = Instant::now();
    let slow = Duration::from_secs(4);
    let pauses = |search: &mut Search, sign, at: &mut _| pauses(search, sign, at, slow);
    let grows = [0.4, 0.8, 1.6, 3.2, 6.4, 12.8, 15.0];
    let first = pauses(&mut search, IDLE, &mut at);
    assert_eq!((first[0], &first[1..]), (0.0, &grows[..]));
    assert_eq!(pauses(&mut search, IDLE, &mut at), [15.0; 8]);
    // Somebody presses Enter. A turn begins and ends. Then another program
    // has the terminal.
    let signs = [
        (7, 1, (None, false)),
        (7, 1, (Some(1), true)),
        (7, 1, (Some(1), false)),
        (8, 1, (None, false)),
    ];
    for (pid, entered, turn) in signs {
        let sign = Sign { pid, entered, turn };
        let anew = pauses(&mut search, sign, &mut at);
        assert_eq!((anew[0], &anew[1..]), (0.4, &grows[..]), "{sign:?}");
        assert_eq!(pauses(&mut search, sign, &mut at), [15.0; 8]);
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
#[cfg(any(windows, target_os = "linux"))]
const OWN_DATA: &str = "TOGLE_TEST_SEARCH_FOLDER";

#[test]
#[cfg(any(windows, target_os = "linux"))]
fn redraws_look_for_nothing_and_enter_or_a_turn_finds_the_conversation() -> anyhow::Result<()> {
    if let Some(root) = std::env::var_os(OWN_DATA) {
        let turn = std::env::var_os("TOGLE_TEST_SEARCH_TURN").is_some();
        return one_session(std::path::Path::new(&root), turn);
    }
    for turn in [true, false] {
        let root = tempfile::tempdir()?;
        let mut test = std::process::Command::new(std::env::current_exe()?);
        if turn {
            test.env("TOGLE_TEST_SEARCH_TURN", "1");
        }
        let done = test
        .args([
            "--exact",
            "cli::transcript::search::tests::redraws_look_for_nothing_and_enter_or_a_turn_finds_the_conversation",
        ])
        .env(OWN_DATA, root.path())
        .env("TOGLE_NATIVE_DEV_DATA", root.path().join("data"))
        .status()?;
        anyhow::ensure!(done.success() && root.path().join("completed").exists());
    }
    Ok(())
}

#[cfg(any(windows, target_os = "linux"))]
/// The conversation shows up with a turn, or after Enter without one that
/// anybody sees, such as with `/resume`.
fn one_session(root: &std::path::Path, turn: bool) -> anyhow::Result<()> {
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
    let launch = resume::Launch::record(&local::account(Codex, "test")?, &folder)?;
    let pid = std::process::id();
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
    let entered = stage.clone();
    let mut looks = std::collections::BTreeSet::new();
    // How often it looked, and in how many rounds no look ran. A round lasts
    // 20 ms or longer, so on a busy computer the same wait has fewer of them.
    let mut play = |state: &mut State, line: &str, time: Duration| {
        looks.clear();
        let mut waits = 0;
        let start = Instant::now();
        for turn in 0.. {
            if start.elapsed() >= time || state.archive.resume.is_some() {
                break;
            }
            stage.show(frame(&format!("{line}{}", ["", " "][turn % 2])));
            state.status(&port);
            looks.extend(state.follow.last.map(|(at, _)| at));
            waits += usize::from(state.follow.pending.is_none());
            std::thread::sleep(Duration::from_millis(20));
        }
        (looks.len(), waits)
    };
    // Nobody has asked anything, so Codex has no record yet. At first Windows
    // doesn't say when the program began.
    state.archive.session.pid = 0;
    play(&mut state, "• Welcome.", Duration::from_millis(100));
    let started = |state: &State| match &state.launch {
        Some(Launch::Codex(launch)) => launch.known(),
        _ => false,
    };
    assert!(!started(&state));
    state.archive.session.pid = pid;
    let (looks, _) = play(&mut state, "• Welcome.", Duration::from_secs(4));
    assert!((1..=4).contains(&looks), "{looks} looks in four seconds");
    assert!(started(&state) && state.archive.resume.is_none());
    // Without a record there is nothing to prove.
    #[cfg(windows)]
    assert_eq!(super::super::questions(&locks), 1);
    // Nothing happened for a long time.
    state.follow.search.pause = LAST;
    let now = chrono::DateTime::from_timestamp_millis(super::super::now() as i64).unwrap();
    let day = home.join(now.format("sessions/%Y/%m/%d").to_string());
    fs::create_dir_all(&day)?;
    let meta = serde_json::json!({"type": "session_meta", "payload": {"id": ID,
        "source": "cli", "cwd": folder, "timestamp": now.to_rfc3339()}});
    fs::write(
        day.join(format!("rollout-test-{ID}.jsonl")),
        format!("{meta}\n"),
    )?;
    let line = match turn {
        true => "• Working (2s • esc to interrupt)",
        false => "• Resumed.",
    };
    if !turn {
        entered.enter();
    }
    let (_, waits) = play(&mut state, line, LAST * 4);
    let found = state
        .archive
        .resume
        .as_ref()
        .map(|record| record.thread.as_str());
    assert_eq!(found, Some(ID));
    assert!(waits <= 60, "it waited for {waits} rounds of 20 ms");
    // The proof isn't made again.
    #[cfg(windows)]
    assert!(super::super::questions(&locks) > 0);
    for _ in 0..50 {
        state.status(&port);
        std::thread::sleep(Duration::from_millis(20));
    }
    #[cfg(windows)]
    assert_eq!(super::super::questions(&locks), 0);
    // Simulate shutdown after the writer check, before the next UI poll.
    let source = state.archive.resume.take().unwrap();
    state.archive.progress = Default::default();
    let read = super::super::Read::next(&state.archive.session, source, Default::default())?;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    assert!(
        tx.send(super::super::Looked {
            read: Some(read),
            ended: Instant::now(),
            locks: Vec::new(),
        })
        .is_ok()
    );
    state.follow.pending = Some(rx);
    stage.end();
    state.finish(&port);
    let persisted: serde_json::Value = serde_json::from_slice(&fs::read(root.join("18.json"))?)?;
    assert_eq!(persisted["resume"]["thread"], ID);
    fs::write(root.join("completed"), b"")?;
    Ok(())
}
