//! Made-up homes with made-up conversations. Only the check that somebody has
//! to start by hand reads real ones.
use super::*;
use serde_json::{Value, json};
use std::fs;
use tempfile::TempDir;

const ONE: &str = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
const TWO: &str = "01234567-89ab-cdef-0123-456789abcdef";
const THREE: &str = "fedcba98-7654-3210-fedc-ba9876543210";

/// A person's computer with one project and one account of each agent.
struct Home {
    parent: TempDir,
    root: PathBuf,
    project: PathBuf,
}

impl Home {
    fn new() -> Self {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("togle");
        let project = parent.path().join("Garden");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&project).unwrap();
        Self {
            root,
            project,
            parent,
        }
    }

    fn account(&self, provider: Provider) -> (PathBuf, AgentProfile) {
        let home = self
            .parent
            .path()
            .join(format!("person-{}", provider.key()));
        fs::create_dir_all(&home).unwrap();
        let id = provider.key();
        let profile = local::Account::note_for_test(&self.root, provider, id, &home);
        (home, profile)
    }

    fn claude_file(&self, thread: &str) -> PathBuf {
        let (home, _) = self.account(Provider::Claude);
        let bucket = super::super::legacy_claude::project_bucket(&self.project).unwrap();
        home.join("projects")
            .join(bucket)
            .join(format!("{thread}.jsonl"))
    }

    fn asked(&self, thread: &str, words: &str) -> Value {
        json!({"type": "user", "sessionId": thread, "cwd": self.project, "entrypoint": "cli",
            "timestamp": "2026-12-20T10:00:00.000Z", "message": {"role": "user", "content": words}})
    }

    fn answered(&self, thread: &str, words: &str) -> Value {
        json!({"type": "assistant", "sessionId": thread, "cwd": self.project,
            "timestamp": "2026-12-20T10:00:05.000Z", "message": {"role": "assistant",
            "stop_reason": "end_turn", "content": [{"type": "text", "text": words}]}})
    }

    fn look(&self) -> Vec<Row> {
        look(&self.root, &mut Memory::default(), true)
    }
}

fn write(path: &Path, rows: &[Value]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
    fs::write(path, text).unwrap();
}

fn add(path: &Path, rows: &[Value]) {
    use std::io::Write;
    let mut file = fs::File::options().append(true).open(path).unwrap();
    for row in rows {
        writeln!(file, "{row}").unwrap();
    }
}

fn titles(rows: &[Row]) -> Vec<&str> {
    let mut titles: Vec<_> = rows.iter().map(|row| row.title.as_str()).collect();
    titles.sort_unstable();
    titles
}

#[test]
fn a_claude_conversation_has_the_name_that_the_person_sees_in_claude() {
    let home = Home::new();
    let named =
        |kind: &str, field: &str, name: &str| json!({"type": kind, field: name, "sessionId": ONE});
    let file = home.claude_file(ONE);
    let mut rows = vec![home.asked(ONE, "Please plant\n  the tulips")];
    write(&file, &rows);
    assert_eq!(titles(&home.look()), ["Please plant the tulips"]);
    for (kind, field, name) in [
        ("summary", "summary", "Tulips in spring"),
        ("ai-title", "aiTitle", "Plant tulips"),
        ("custom-title", "customTitle", "My garden"),
    ] {
        rows.push(named(kind, field, name));
        write(&file, &rows);
        assert_eq!(titles(&home.look()), [name]);
    }
    // A later name of the agent does not replace the one that a person gave.
    rows.push(named("ai-title", "aiTitle", "Water the tulips"));
    write(&file, &rows);
    let found = home.look();
    assert_eq!(titles(&found), ["My garden"]);
    assert_eq!(found[0].folder, home.project);
    assert!(found[0].continues && found[0].open.is_none());
}

#[test]
fn only_conversations_that_a_person_had_are_listed() {
    let home = Home::new();
    let script = |mut row: Value| {
        row["entrypoint"] = "sdk-cli".into();
        row
    };
    write(
        &home.claude_file(ONE),
        &[script(home.asked(ONE, "Sort these files"))],
    );
    let mut helper = home.asked(TWO, "Look for the shovel");
    helper["isSidechain"] = true.into();
    write(&home.claude_file(TWO), &[helper]);
    // Somebody opened Claude Code and left again.
    write(
        &home.claude_file(THREE),
        &[json!({"type": "system", "sessionId": THREE, "cwd": home.project})],
    );
    assert!(home.look().is_empty());
    // The person goes on with what the script began.
    add(
        &home.claude_file(ONE),
        &[home.asked(ONE, "Now sort the pictures")],
    );
    assert_eq!(titles(&home.look()), ["Sort these files"]);
}

#[test]
fn a_large_picture_and_a_long_conversation_do_not_hide_the_name() {
    let home = Home::new();
    let picture = json!({"type": "user", "sessionId": ONE, "cwd": home.project, "entrypoint": "cli",
        "message": {"role": "user", "content": [
            {"type": "image", "source": {"type": "base64", "data": "A".repeat(300_000)}},
            {"type": "text", "text": "What grows here?"}]}});
    write(&home.claude_file(ONE), &[picture]);
    let mut long = vec![home.asked(TWO, "Count the seeds")];
    let step = json!({"type": "progress", "sessionId": TWO, "data": "x".repeat(2000)});
    long.push(json!({"type": "ai-title", "aiTitle": "Seed count", "sessionId": TWO}));
    long.extend(std::iter::repeat_n(step, 200));
    write(&home.claude_file(TWO), &long);
    assert_eq!(titles(&home.look()), ["Seed count", "What grows here?"]);
}

#[test]
fn codex_lists_what_a_person_started_and_skips_its_helpers() {
    let home = Home::new();
    let (folder, _) = home.account(Provider::Codex);
    let file = |thread: &str| {
        folder
            .join("sessions/2026/12/20")
            .join(format!("rollout-2026-12-20T10-00-00-{thread}.jsonl"))
    };
    let begin = |thread: &str, source: Value, of: Value| {
        json!({"type": "session_meta", "payload": {"id": thread, "source": source, "thread_source": of,
            "cwd": home.project, "timestamp": "2026-12-20T10:00:00Z"}})
    };
    let asked = |words: &str| json!({"type": "event_msg", "payload": {"type": "user_message", "message": words}});
    write(
        &file(ONE),
        &[
            begin(ONE, "vscode".into(), "user".into()),
            asked("Paint the fence"),
        ],
    );
    write(
        &file(TWO),
        &[
            begin(
                TWO,
                json!({"subagent": {"other": "review"}}),
                "subagent".into(),
            ),
            asked("Review the fence"),
        ],
    );
    write(&file(THREE), &[begin(THREE, "cli".into(), Value::Null)]);
    assert_eq!(titles(&home.look()), ["Paint the fence"]);
    let index = |name: &str| json!({"id": ONE, "thread_name": name, "updated_at": "2026-12-20"});
    write(
        &folder.join("session_index.jsonl"),
        &[index("Fence"), index("A blue fence")],
    );
    let found = home.look();
    assert_eq!(titles(&found), ["A blue fence"]);
    assert!(found[0].continues && found[0].created > 0);
}

#[cfg(feature = "geni-api")]
#[test]
fn continued_codex_terminal_can_wake_only_for_its_original_user_thread() -> Result<()> {
    let home = Home::new();
    let (folder, _) = home.account(Provider::Codex);
    let path = folder
        .join("sessions/2026/12/20")
        .join(format!("rollout-2026-12-20T10-00-00-{ONE}.jsonl"));
    let head = json!({"type":"session_meta","payload":{
        "id":ONE,"session_id":ONE,"source":"cli","originator":"codex-tui",
        "cli_version":"0.179.0","thread_source":"user","cwd":home.project,
        "timestamp":"2026-12-20T10:00:00Z"
    }});
    let ask = json!({"type":"event_msg","payload":{"type":"user_message","message":"Review"}});
    write(&path, &[head.clone(), ask]);
    let record = home.look()[0].source(&home.root)?;
    assert!(record.found);
    assert_eq!(record.codex_pickup_file()?, path);

    // A saved path is insufficient if its contents have changed since Continue.
    for (field, value) in [
        ("source", "vscode"),
        ("originator", "codex_exec"),
        ("id", TWO),
        ("session_id", TWO),
        ("thread_source", "subagent"),
        ("parent_thread_id", TWO),
        ("attached_to_thread_id", TWO),
        ("forked_from_id", TWO),
        ("cwd", folder.to_str().unwrap()),
    ] {
        let mut changed = head.clone();
        changed["payload"][field] = value.into();
        write(&path, &[changed]);
        assert!(record.file().is_ok());
        assert!(record.codex_pickup_file().is_err(), "{field}");
    }
    write(&path, &[head]);
    let mut restricted = record.clone();
    restricted.account = true;
    assert!(restricted.codex_pickup_file().is_err());
    restricted.account = false;
    restricted.original_header = Some("import".into());
    assert!(restricted.codex_pickup_file().is_err());
    fs::remove_file(&path)?;
    assert!(record.codex_pickup_file().is_err());
    Ok(())
}

#[test]
fn external_readonly_fork_is_distinct_from_its_managed_parent_and_helpers() -> Result<()> {
    let home = Home::new();
    let (folder, profile) = home.account(Provider::Codex);
    let file = |id: &str| {
        folder
            .join("sessions/2026/12/20")
            .join(format!("rollout-test-{id}.jsonl"))
    };
    let ask = |id: &str, text: &str| {
        json!({"type":"event_msg","payload":{
        "type":"user_message","thread_id":id,"message":text}})
    };
    let meta = |id: &str, owner: &str, parent: Option<&str>| {
        json!({"type":"session_meta",
        "payload":{"source":"cli","thread_source":"user","id":id,"session_id":owner,
        "forked_from_id":parent,"cwd":home.project,"timestamp":"2026-12-20T10:00:00Z"}})
    };
    let same = "The same opening";
    write(
        &file(ONE),
        &[
            meta(ONE, ONE, None),
            ask(ONE, same),
            ask(ONE, "Parent only"),
        ],
    );
    let mut header = meta(TWO, TWO, Some(ONE));
    header["payload"]["history_base"] =
        json!({"thread_id":ONE,"end_ordinal_exclusive":1,"end_byte_offset":200});
    let mut inherited = ask(TWO, same);
    inherited["payload"]
        .as_object_mut()
        .unwrap()
        .remove("thread_id");
    write(&file(TWO), &[header, inherited, ask(TWO, "Fork only")]);
    write(
        &file(THREE),
        &[meta(THREE, ONE, None), ask(THREE, "Internal")],
    );
    write(
        &folder.join("session_index.jsonl"),
        &[json!({"id":TWO,"thread_name":same})],
    );
    let rows = home.look();
    assert_eq!(rows.len(), 2);
    let parent = rows.iter().find(|r| r.thread == ONE).unwrap();
    let fork = rows.iter().find(|r| r.thread == TWO).unwrap();
    let mut own = parent.session();
    own.id = 7;
    own.outside = None;
    own.queued_start = true;
    own.label = Some("Managed".into());
    let starting = Starting {
        provider: Provider::Codex,
        profile: profile.id,
        folder: home.project.clone(),
        since: parent.created,
    };
    let mut repeated = rows.clone();
    repeated.push(fork.clone());
    let listed = joined(&repeated, vec![(own, Some(parent.thread()))], &[starting]);
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, 7);
    assert!(listed[0].queued_start && !listed[1].queued_start);
    assert_eq!(listed[0].label.as_deref(), Some("Managed"));
    assert_eq!(listed[1].id, fork.id);
    assert_eq!(listed[1].label.as_deref(), Some("Fork · Fork only"));
    for (row, last) in [(parent, "Parent only"), (fork, "Fork only")] {
        let mut record = row.archive(&home.root)?;
        record.follow_found(&mut None)?;
        let cards = all_cards(&record);
        assert_eq!(
            cards.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            [same, last]
        );
    }
    Ok(())
}

#[test]
fn external_readonly_forks_do_not_inherit_titles_or_use_reminders_as_subjects() {
    let home = Home::new();
    let (folder, _) = home.account(Provider::Codex);
    for id in [TWO, THREE] {
        let path = folder.join(format!("sessions/2026/12/20/rollout-test-{id}.jsonl"));
        write(
            &path,
            &[
                json!({"type":"session_meta","payload":{"source":"cli","thread_source":"user",
                "id":id,"session_id":id,"forked_from_id":ONE,"cwd":home.project}}),
                json!({"type":"event_msg","payload":{"type":"user_message",
                "thread_id":ONE,"message":"Parent only"}}),
                json!({"type":"event_msg","payload":{"type":"user_message",
                "message":"Inherited"}}),
                json!({"type":"event_msg","payload":{"type":"user_message",
                "thread_id":id,"message":togle_session::collab::LEGACY_REMINDER}}),
            ],
        );
        let rows = home.look();
        if id == TWO {
            assert_eq!(titles(&rows), ["Fork · Codex"]);
        } else {
            assert_eq!(rows.len(), 2);
            assert_ne!(rows[0].title, rows[1].title);
            assert!(
                rows.iter()
                    .all(|row| row.title.starts_with("Fork · Codex ("))
            );
        }
    }
}

#[test]
fn what_togle_checks_work_in_is_never_listed() {
    let home = Home::new();
    let (folder, _) = home.account(Provider::Codex);
    let data = crate::codex::dev_home().unwrap();
    let write_in = |thread: &str, words: &str, cwd: PathBuf| {
        let name = format!("rollout-2026-12-20T10-00-00-{thread}.jsonl");
        let meta = json!({"type": "session_meta", "payload": {"id": thread, "source": "cli",
            "cwd": cwd, "timestamp": "2026-12-20T10:00:00Z"}});
        let asked = json!({"type": "event_msg",
            "payload": {"type": "user_message", "message": words}});
        write(
            &folder.join("sessions/2026/12/20").join(name),
            &[meta, asked],
        );
    };
    write_in(ONE, "Read the mail", data.join("reading"));
    write_in(TWO, "Paint the fence", data.join("readings"));
    assert_eq!(titles(&home.look()), ["Paint the fence"]);
}

#[test]
fn a_look_each_minute_asks_about_the_whole() {
    let (tell, looks) = std::sync::mpsc::channel();
    let (mut finder, start) = (Finder::default(), Instant::now());
    let mut seen = Vec::new();
    for second in 0..=125 {
        let now = start + Duration::from_secs(second);
        loop {
            let tell = tell.clone();
            finder.poll(Path::new("unused"), now, move |_, _, whole| {
                tell.send(whole).unwrap();
                Vec::new()
            });
            if finder.work.is_none() {
                break;
            }
            std::thread::yield_now();
        }
        seen.extend(looks.try_iter().map(|whole| (second, whole)));
    }
    let expected = (0..=124)
        .step_by(4)
        .map(|second| (second, second % 60 == 0));
    assert_eq!(seen, expected.collect::<Vec<_>>());
}

/// A backup or a virus scanner can keep the index to itself for a moment.
#[cfg(windows)]
#[test]
fn names_come_with_the_look_after_one_that_could_not_read_them() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let home = Home::new();
    let (folder, _) = home.account(Provider::Codex);
    let file = folder
        .join("sessions/2026/12/20")
        .join(format!("rollout-2026-12-20T10-00-00-{ONE}.jsonl"));
    write(
        &file,
        &[
            json!({"type": "session_meta", "payload": {"id": ONE, "source": "cli",
                "cwd": home.project, "timestamp": "2026-12-20T10:00:00Z"}}),
            json!({"type": "event_msg", "payload": {"type": "user_message",
                "message": "Paint the fence"}}),
        ],
    );
    let index = folder.join("session_index.jsonl");
    write(&index, &[json!({"id": ONE, "thread_name": "A blue fence"})]);
    // It is old enough to be remembered.
    fs::File::options()
        .write(true)
        .open(&index)?
        .set_modified(SystemTime::now() - Duration::from_secs(60))?;
    let mut memory = Memory::default();
    let mut title = || look(&home.root, &mut memory, false)[0].title.clone();
    let held = fs::File::options().read(true).share_mode(0).open(&index)?;
    assert_eq!(title(), "Paint the fence");
    drop(held);
    assert_eq!(title(), "A blue fence");
    Ok(())
}

/// The same steps with a look that remembers the ones before it and with one
/// that knows nothing. Both show the same, in the same order.
#[test]
fn a_look_that_remembers_finds_what_a_first_one_finds() -> Result<()> {
    const FOUR: &str = "41234567-89ab-cdef-0123-456789abcdef";
    let home = Home::new();
    let (folder, _) = home.account(Provider::Codex);
    let file = |day: &str, thread: &str| {
        folder
            .join("sessions")
            .join(day)
            .join(format!("rollout-2026-12-20T10-00-00-{thread}.jsonl"))
    };
    let begins = |thread: &str, words: &str| {
        [
            json!({"type": "session_meta", "payload": {"id": thread, "source": "cli",
                "cwd": home.project, "timestamp": "2026-12-20T10:00:00Z"}}),
            json!({"type": "event_msg", "payload": {"type": "user_message", "message": words}}),
        ]
    };
    let event = |kind: &str| {
        let now = chrono::DateTime::<chrono::Utc>::from(SystemTime::now());
        json!({"type": "event_msg", "timestamp": now.to_rfc3339(), "payload": {"type": kind}})
    };
    let age = |path: &Path, days: u64| -> Result<()> {
        let changed = SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60);
        let file = fs::File::options().write(true).open(path)?;
        Ok(file.set_modified(changed)?)
    };
    let show = |rows: Vec<Row>| -> Vec<_> {
        let session = |row: &Row| serde_json::to_value(row.session()).unwrap();
        rows.iter()
            .map(|row| (session(row), row.created, row.open.clone()))
            .collect()
    };
    let mut memory = Memory::default();
    // On Windows also how many files it asked, one of them the index.
    let mut check = |whole: bool, asks: Option<usize>| {
        #[cfg(windows)]
        let before = ASKED.get();
        let remembers = look(&home.root, &mut memory, whole);
        #[cfg(windows)]
        if let Some(asks) = asks {
            assert_eq!(ASKED.get() - before, asks);
        }
        #[cfg(not(windows))]
        let _ = asks;
        let count = remembers.len();
        assert_eq!(show(remembers), show(home.look()));
        count
    };
    let (one, two) = (file("2026/12/20", ONE), file("2026/11/02", TWO));
    let three = home.claude_file(THREE);
    write(&one, &begins(ONE, "Paint the fence"));
    write(&two, &begins(TWO, "Build a shed"));
    write(&three, &[home.asked(THREE, "Plant tulips")]);
    for (path, days) in [(&one, 3), (&two, 4), (&three, 5)] {
        age(path, days)?;
    }
    assert_eq!(check(false, Some(4)), 3);
    assert_eq!(check(false, Some(1)), 3);
    // An old one goes on and comes to the front.
    add(&two, &[event("task_started")]);
    check(false, Some(2));
    check(false, Some(2));
    // A new file in an old folder, with an old time.
    let four = file("2026/11/02", FOUR);
    write(&four, &begins(FOUR, "Mow the lawn"));
    age(&four, 6)?;
    assert_eq!(check(false, Some(3)), 4);
    age(&two, 4)?;
    check(false, Some(2));
    check(false, Some(1));
    // Names come and change.
    let index = folder.join("session_index.jsonl");
    let named = |name: &str| json!({"id": ONE, "thread_name": name});
    write(&index, &[named("Fence")]);
    check(false, Some(1));
    write(&index, &[named("Paint")]);
    check(false, Some(1));
    age(&index, 1)?;
    check(false, Some(1));
    add(&index, &[named("A blue fence")]);
    check(false, Some(1));
    #[cfg(windows)]
    {
        use std::{io::Write, os::windows::fs::OpenOptionsExt};
        // Codex holds the lock and keeps the file open. The folder can show
        // the old size until it closes the file.
        let locks = folder.join("thread-writer-locks");
        fs::create_dir(&locks)?;
        let lock = fs::File::options()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(locks.join(format!("{ONE}.lock")))?;
        let mut writer = fs::File::options().append(true).open(&one)?;
        for kind in ["task_started", "exec_approval_request", "task_complete"] {
            writeln!(writer, "{}", event(kind))?;
            check(false, Some(2));
        }
        drop((writer, lock));
        check(false, None);
        // The same without a lock. The look at the whole finds it.
        age(&one, 3)?;
        check(false, None);
        let mut writer = fs::File::options().append(true).open(&one)?;
        writeln!(writer, "{}", event("task_started"))?;
        check(true, Some(5));
    }
    fs::remove_file(&four)?;
    assert_eq!(check(false, None), 3);
    Ok(())
}

fn hermes(home: &Path, rows: &[(&str, &str, &str, f64)], project: &Path) {
    let db = rusqlite::Connection::open(home.join("state.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE sessions(id TEXT, source TEXT, cwd TEXT, title TEXT, started_at REAL,
             ended_at REAL, last_activity_at REAL, archived INTEGER, hidden INTEGER);
         CREATE TABLE messages(id INTEGER PRIMARY KEY, session_id TEXT, role TEXT, content TEXT,
             timestamp REAL, active INTEGER DEFAULT 1, _compressed_summary INTEGER);",
    )
    .unwrap();
    for (id, source, title, at) in rows {
        db.execute(
            "INSERT INTO sessions VALUES(?1,?2,?3,?4,?5,?5,?5,0,0)",
            rusqlite::params![id, source, project.to_str(), title, at],
        )
        .unwrap();
        db.execute(
            "INSERT INTO messages(session_id,role,content,timestamp) VALUES(?1,'user','Water the roses',?2)",
            rusqlite::params![id, at],
        )
        .unwrap();
    }
}

#[test]
fn a_recent_hermes_session_uses_its_actual_finish_reason() -> Result<()> {
    use togle_session::AgentStatus::*;
    let home = Home::new();
    let (folder, _) = home.account(Provider::Hermes);
    let thread = "20261220_100000_abcdef";
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs_f64();
    hermes(&folder, &[(thread, "cli", "Test", at)], &home.project);
    let db = rusqlite::Connection::open(folder.join("state.db"))?;
    db.execute_batch(
        "UPDATE sessions SET ended_at=NULL;
        ALTER TABLE messages ADD COLUMN tool_calls TEXT;
        ALTER TABLE messages ADD COLUMN finish_reason TEXT;
        ALTER TABLE messages ADD COLUMN display_kind TEXT;",
    )?;
    let shown = || home.look()[0].session().agent_status();
    assert_eq!(shown(), Working);
    for (reason, calls, kind, expected) in [
        ("stop", "[{}]", "", Working),
        ("stop", "[]", "", Ready),
        ("error", "[]", "hidden", Ready),
        ("error", "[]", "", Failed),
        ("interrupted", "[]", "", Idle),
    ] {
        db.execute(
            "INSERT INTO messages(session_id,role,finish_reason,tool_calls,display_kind)
                    VALUES(?1,'assistant',?2,?3,?4)",
            rusqlite::params![thread, reason, calls, kind],
        )?;
        assert_eq!(shown(), expected, "{reason}");
    }
    db.execute("UPDATE sessions SET last_activity_at = ?1", [at - 120.0])?;
    assert!(home.look()[0].open.is_none());
    Ok(())
}

#[test]
fn hermes_lists_screens_and_leaves_schedules_out() {
    let home = Home::new();
    let (folder, _) = home.account(Provider::Hermes);
    hermes(
        &folder,
        &[
            ("20261220_100000_abcdef", "cli", "", 1_797_000_000.),
            ("20261220_110000_abcdef", "tui", "Roses", 1_797_000_100.),
            ("20261220_120000_abcdef", "cron", "Nightly", 1_797_000_200.),
            ("20261220_130000_abcdef", "tool", "Togle", 1_797_000_300.),
        ],
        &home.project,
    );
    let found = home.look();
    assert_eq!(titles(&found), ["Roses", "Water the roses"]);
    assert_eq!(found[0].updated, 1_797_000_100_000);
    assert!(found.iter().all(|row| row.continues && row.open.is_none()));
}

/// Every card of a conversation, page by page from the end.
fn all_cards(archive: &Archive) -> Vec<togle_session::ChatMessage> {
    let recent = archive.snapshot();
    let mut cards = recent.messages;
    let mut earlier = recent.earlier;
    while earlier {
        let page = archive.page_before(&cards[0].id).unwrap();
        assert!(!page.messages.is_empty());
        earlier = page.earlier;
        cards.splice(0..0, page.messages);
    }
    cards
}

#[test]
fn a_long_conversation_opens_at_its_end_and_pages_back_to_the_start() -> Result<()> {
    let home = Home::new();
    let file = home.claude_file(ONE);
    let mut rows = Vec::new();
    for turn in 0..400 {
        rows.push(home.asked(ONE, &format!("Question {turn}")));
        // Work of the agent that Chat does not show.
        rows.push(json!({"type": "progress", "sessionId": ONE, "data": "x".repeat(20_000)}));
        rows.push(home.answered(ONE, &format!("Answer {turn}")));
    }
    write(&file, &rows);
    let row = home.look().remove(0);
    let mut archive = row.archive(&home.root)?;
    let mut line = None;
    archive.follow_found(&mut line)?;
    assert!(archive.progress.has_older(&archive.messages));
    assert!(
        archive.messages.len() < 200,
        "only the newest part is in memory"
    );
    assert_eq!(archive.messages.last().unwrap().text, "Answer 399");
    let words: Vec<_> = all_cards(&archive)
        .into_iter()
        .map(|card| card.text)
        .collect();
    let expected: Vec<_> = (0..400)
        .flat_map(|turn| [format!("Question {turn}"), format!("Answer {turn}")])
        .collect();
    assert_eq!(words, expected);
    // The agent goes on. Only the new part is read, and no card changes.
    let before: Vec<_> = archive
        .messages
        .iter()
        .map(|card| card.id.clone())
        .collect();
    add(
        &file,
        &[home.asked(ONE, "One more"), home.answered(ONE, "Done")],
    );
    archive.follow_found(&mut line)?;
    let after: Vec<_> = archive
        .messages
        .iter()
        .map(|card| card.id.clone())
        .collect();
    assert_eq!(after[..before.len()], before);
    assert_eq!(after.len(), before.len() + 2);
    assert_eq!(archive.messages.last().unwrap().text, "Done");
    Ok(())
}

/// One message of the agent over two records, with a long one of its work in
/// between. It reads one token, `cached` old ones, and writes nine.
fn counted(home: &Home, cached: u64) -> [Value; 3] {
    let row = |written: u64| {
        let mut row = home.answered(ONE, &format!("Answer {cached}"));
        row["message"]["id"] = format!("message-{cached}").into();
        row["message"]["model"] = "claude-opus-5-6".into();
        row["message"]["usage"] = json!({"input_tokens": 1, "cache_read_input_tokens": cached,
            "output_tokens": written});
        row
    };
    let work = json!({"type": "progress", "sessionId": ONE, "data": "x".repeat(20_000)});
    [row(1), work, row(9)]
}

#[test]
fn a_long_claude_conversation_is_counted_once_and_a_part_at_a_time() -> Result<()> {
    let home = Home::new();
    let file = home.claude_file(ONE);
    let mut rows = vec![home.asked(ONE, "Count the tulips")];
    rows.extend((0..150).flat_map(|turn| counted(&home, turn)));
    write(&file, &rows);
    let mut archive = home.look().remove(0).archive(&home.root)?;
    let mut line = None;
    archive.follow_found(&mut line)?;
    // The page does not wait for the count. The model and the context do not
    // need it.
    let shown = archive.snapshot().usage;
    assert_eq!(shown.model.unwrap().line(), "Opus 5.6");
    let context = shown.context.unwrap();
    assert_eq!((context.used, context.capacity), (159, 1_000_000));
    assert_eq!(shown.session_tokens, None);
    let count = |archive: &mut Archive| -> Result<usize> {
        let mut reads = 0;
        while archive.progress.counting() && reads < 1_000 {
            archive.follow_found(&mut None)?;
            reads += 1;
        }
        Ok(reads)
    };
    assert!(count(&mut archive)? > 1);
    let total: u64 = (0..150).map(|cached| 1 + cached + 9).sum();
    let tokens = |archive: &Archive| archive.snapshot().usage.session_tokens;
    assert_eq!(tokens(&archive), Some(total));

    // The agent goes on. Only its new records are read.
    add(&file, &counted(&home, 150));
    archive.follow_found(&mut line)?;
    let total = total + 160;
    assert_eq!(tokens(&archive), Some(total));
    assert_eq!(archive.snapshot().usage.context.unwrap().used, 160);

    // An archive keeps the count. One of an earlier version has only its
    // place in the record.
    let mut saved = serde_json::to_value(&archive)?;
    let kept: Archive = serde_json::from_value(saved.clone())?;
    assert_eq!(tokens(&kept), Some(total));
    assert!(!kept.progress.counting());
    let cursor = saved["progress"]["cursor"].as_object_mut().unwrap();
    assert!(cursor.remove("usage").is_some());
    let mut old: Archive = serde_json::from_value(saved)?;
    let cards = old.messages.len();
    assert_eq!(tokens(&old), None);
    old.follow_found(&mut line)?;
    assert_eq!(old.snapshot().usage.context.unwrap().used, 160);
    assert!(count(&mut old)? > 1);
    assert_eq!(tokens(&old), Some(total));
    assert_eq!(old.messages.len(), cards);
    Ok(())
}

#[test]
fn an_open_conversation_is_counted_to_its_start_while_nothing_changes() -> Result<()> {
    let home = Home::new();
    let mut rows = vec![home.asked(ONE, "Count the tulips")];
    rows.extend((0..80).flat_map(|turn| counted(&home, turn)));
    write(&home.claude_file(ONE), &rows);
    let rows = home.look();
    let id = rows[0].id;
    FINDERS.lock().unwrap().insert(
        home.root.clone(),
        Finder {
            rows: Arc::new(rows),
            looked: Some(Instant::now()),
            ..Default::default()
        },
    );
    settle(&home.root, id, Duration::from_secs(20));
    let limit = Instant::now() + Duration::from_secs(60);
    let tokens = loop {
        let view = chat(&home.root, id).unwrap()?;
        assert_eq!(view.usage.context.unwrap().used, 89);
        if view.usage.session_tokens.is_some() || Instant::now() > limit {
            break view.usage.session_tokens;
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    assert_eq!(tokens, Some((0..80).map(|cached| 1 + cached + 9).sum()));
    assert_eq!(
        account(&home.root, id).unwrap().provider,
        togle_session::Provider::Claude
    );
    Ok(())
}

#[test]
fn an_external_codex_turn_has_one_live_line_and_verified_user_thumbnails() -> Result<()> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    let home = Home::new();
    let (folder, _) = home.account(Provider::Codex);
    let file = folder
        .join("sessions/2026/12/20")
        .join(format!("rollout-2026-12-20T10-00-00-{ONE}.jsonl"));
    let item = |kind: &str, phase: &str, content: Value| {
        json!({
            "type":"event_msg","payload":{"type":"item_completed","thread_id":ONE,
                "item":{"type":kind,"phase":phase,"content":content}}
        })
    };
    write(
        &file,
        &[
            json!({"type":"session_meta","payload":{"id":ONE,"source":"cli","cwd":home.project,
            "history_mode":"paginated","timestamp":"2026-12-20T10:00:00Z"}}),
            json!({"type":"event_msg","payload":{"type":"task_started"}}),
            json!({"type":"turn_context","payload":{"model":"gpt-6.3-astra","effort":"persistent"}}),
            json!({"type":"event_msg","payload":{"type":"token_count",
                "info":{"total_token_usage":{"total_tokens":54321}}}}),
            item(
                "UserMessage",
                "",
                json!([
                    {"type":"image","url":format!("data:image/png;base64,{PNG}")},
                    {"type":"localImage","path":"not_an_attachment.png"},
                    {"type":"text","text":"[Image #1] red [Image #2] blue"}
                ]),
            ),
            item(
                "AgentMessage",
                "commentary",
                json!([{"type":"text","text":"Comparing the pictures."}]),
            ),
            json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command",
            "arguments":"do not show"}}),
        ],
    );
    let refresh = || {
        let rows = home.look();
        let session = rows[0].session();
        FINDERS.lock().unwrap().insert(
            home.root.clone(),
            Finder {
                rows: Arc::new(rows),
                looked: Some(Instant::now()),
                ..Default::default()
            },
        );
        session
    };
    let first = refresh();
    assert_eq!(first.label.as_deref(), Some("red blue"));
    assert!(first.ended && first.elsewhere() && first.working && !first.can_resume);
    let id = first.id;
    let read = || -> Result<Chat> {
        settle(&home.root, id, Duration::from_secs(10));
        chat(&home.root, id).unwrap()
    };
    let view = read()?;
    assert!(view.working && view.disconnected && !view.ready && !view.can_resume);
    assert_eq!(view.progress.as_deref(), Some("Comparing the pictures."));
    assert_eq!(view.usage.session_tokens, Some(54321));
    assert_eq!(
        view.usage.model.as_ref().unwrap().line(),
        "GPT 6.3 Astra · persistent"
    );
    assert_eq!(view.messages.len(), 1);
    let card = &view.messages[0];
    assert_eq!(card.text, "red blue");
    assert_eq!(card.images.len(), 2);
    let image = card.images[0].id;
    assert_eq!(
        picture(&home.root, id, &card.id, image)?,
        STANDARD.decode(PNG)?
    );
    assert!(picture(&home.root, id, &card.id, card.images[1].id).is_err());
    assert!(picture(&home.root, id, "cli-0", image).is_err());
    assert!(picture(&home.root, id, &card.id, image + 1).is_err());
    assert!(!serde_json::to_string(&view)?.contains("not_an_attachment"));
    add(
        &file,
        &[json!({"type":"event_msg","payload":{"type":"exec_approval_request"}})],
    );
    let waiting = refresh();
    assert!(!waiting.working && waiting.waiting == 1 && !waiting.can_resume);
    let paused = read()?;
    assert!(paused.progress.is_none() && !paused.working && paused.disconnected);
    add(
        &file,
        &[
            item(
                "AgentMessage",
                "final_answer",
                json!([{"type":"text","text":"The colors match."}]),
            ),
            json!({"type":"event_msg","payload":{"type":"task_complete"}}),
        ],
    );
    let last = refresh();
    assert_eq!(last.id, id);
    assert!(!last.working && last.waiting == 0 && last.updated_at >= first.updated_at);
    let view = read()?;
    assert!(!view.working && view.progress.is_none());
    assert_eq!(view.messages.len(), 2);
    assert_eq!(view.messages[1].text, "The colors match.");
    assert_eq!(view.usage.session_tokens, Some(54321));
    assert_eq!(
        picture(&home.root, id, &card.id, image)?,
        STANDARD.decode(PNG)?
    );
    Ok(())
}

#[test]
fn codex_and_hermes_conversations_page_back_too() -> Result<()> {
    let home = Home::new();
    let (folder, _) = home.account(Provider::Codex);
    let file = folder
        .join("sessions/2026/12/20")
        .join(format!("rollout-2026-12-20T10-00-00-{ONE}.jsonl"));
    let mut rows = vec![
        json!({"type": "session_meta", "payload": {"id": ONE, "source": "cli", "cwd": home.project,
            "history_mode": "paginated", "timestamp": "2026-12-20T10:00:00Z"}}),
    ];
    let item = |kind: &str, text: String| {
        json!({"type": "event_msg", "payload": {"type": "item_completed", "thread_id": ONE,
            "item": {"type": kind, "content": [{"type": "text", "text": text}]}}})
    };
    for turn in 0..300 {
        rows.push(item("UserMessage", format!("Question {turn}")));
        rows.push(json!({"type": "response_item", "payload": "x".repeat(20_000)}));
        rows.push(item("AgentMessage", format!("Answer {turn}")));
    }
    write(&file, &rows);
    let (folder, _) = home.account(Provider::Hermes);
    let thread = "20261220_100000_abcdef";
    hermes(
        &folder,
        &[(thread, "cli", "Roses", 1_797_000_000.)],
        &home.project,
    );
    let db = rusqlite::Connection::open(folder.join("state.db"))?;
    for turn in 0..300 {
        for (role, text) in [("user", "Question"), ("assistant", "Answer")] {
            db.execute(
                "INSERT INTO messages(session_id,role,content,timestamp) VALUES(?1,?2,?3,1.0)",
                rusqlite::params![thread, role, format!("{text} {turn}")],
            )?;
        }
    }
    for row in home.look() {
        let mut archive = row.archive(&home.root)?;
        archive.follow_found(&mut None)?;
        let cards = all_cards(&archive);
        let first = usize::from(row.profile.provider == Provider::Hermes);
        assert_eq!(cards.len(), 600 + first, "{:?}", row.profile.provider);
        assert_eq!(cards[first].text, "Question 0");
        assert_eq!(cards.last().unwrap().text, "Answer 299");
    }
    Ok(())
}

#[test]
fn a_working_external_session_keeps_pending_words_out_of_saved_chat() -> Result<()> {
    let home = Home::new();
    let file = home.claude_file(ONE);
    let mut words = home.answered(ONE, "I am checking the soil.");
    words["message"]["stop_reason"] = Value::Null;
    write(&file, &[home.asked(ONE, "Plant tulips"), words]);
    let (account, _) = home.account(Provider::Claude);
    let pid = std::process::id();
    let note = account.join("sessions").join(format!("{pid}.json"));
    write(&note, &[json!({"sessionId":ONE,"status":"busy"})]);
    let row = home.look().remove(0);
    assert!(row.session().working);
    let read = || -> Result<Chat> {
        let limit = Instant::now() + Duration::from_secs(15);
        loop {
            settle(&home.root, row.id, Duration::from_secs(5));
            if let Ok(chat) = chat(&home.root, row.id).unwrap()
                && chat.notice.is_none()
            {
                return Ok(chat);
            }
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let view = read()?;
    assert!(view.disconnected && view.working && !view.ready && !view.can_resume);
    assert_eq!(view.progress.as_deref(), Some("I am checking the soil."));
    assert_eq!(view.messages.len(), 1);
    add(
        &file,
        &[
            json!({"type":"assistant","sessionId":ONE,"message":{"role":"assistant",
            "content":[{"type":"tool_use","name":"Read","input":{"file_path":"private"}}]}}),
            home.answered(ONE, "Planted"),
        ],
    );
    let view = read()?;
    assert_eq!(view.progress, None);
    assert_eq!(view.messages.len(), 2);
    assert_eq!(view.messages[1].text, "Planted");
    assert_eq!(view.messages[1].meta.steps.reads, 1);
    Ok(())
}

#[test]
fn a_number_leads_to_its_conversation_and_stays_the_same() -> Result<()> {
    let home = Home::new();
    write(
        &home.claude_file(ONE),
        &[
            home.asked(ONE, "Plant tulips"),
            home.answered(ONE, "Planted"),
        ],
    );
    let id = home.look()[0].id;
    assert!(is(id) && id == number(Provider::Claude, "claude", ONE));
    assert_ne!(id, number(Provider::Claude, "claude", TWO));
    assert!(outside(&home.root, id));
    let limit = Instant::now() + Duration::from_secs(20);
    // The window asks again until both the look and the read are done.
    let chat = loop {
        settle(&home.root, id, Duration::from_secs(5));
        match chat(&home.root, id).unwrap() {
            Ok(chat) if chat.notice.is_none() => break chat,
            answer => {
                let _ = answer;
                assert!(Instant::now() < limit);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(chat.messages.len(), 2);
    assert!(chat.can_resume && chat.disconnected && !chat.working);
    let record = super::super::history::archive(&home.root, id)?;
    assert_eq!(record.session.id, id);
    let file = record.resume.as_ref().unwrap().file()?;
    assert_eq!(file, home.claude_file(ONE));
    // Continue keeps the number and its own record from then on.
    let path = history::path(&home.root, id);
    assert!(path.starts_with(home.root.join("terminal-sessions")));
    fs::create_dir_all(path.parent().unwrap())?;
    history::persist(&path, &record)?;
    assert!(!outside(&home.root, id));
    let mut damage = crate::damaged::Damage::open(&home.root, false);
    let saved = super::super::saved(&home.root, &mut damage)?;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].0.id, id);
    assert_eq!(
        saved[0].1.as_ref().map(|thread| thread.thread.as_str()),
        Some(ONE)
    );
    Ok(())
}

#[test]
fn togle_shows_a_conversation_once_with_the_name_from_its_agent() {
    let home = Home::new();
    write(&home.claude_file(ONE), &[home.asked(ONE, "Plant tulips")]);
    write(
        &home.claude_file(TWO),
        &[home.asked(TWO, "Paint the fence")],
    );
    let rows = home.look();
    let mut own = rows[0].session();
    own.id = 7;
    own.outside = None;
    own.label = Some("Default · Claude Code".into());
    let known = rows.iter().find(|row| row.thread == ONE).unwrap().thread();
    let listed = joined(&rows, vec![(own.clone(), Some(known))], &[]);
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].label.as_deref(), Some("Plant tulips"));
    assert_eq!(listed[1].label.as_deref(), Some("Paint the fence"));
    assert_eq!(listed[1].outside, Some(Outside::Saved));
    // A session that just began has no name for its conversation yet.
    let starting = |since| Starting {
        provider: Provider::Claude,
        profile: "claude".into(),
        folder: home.project.clone(),
        since,
    };
    let began = rows[0].created;
    assert_eq!(
        joined(&rows, vec![(own.clone(), None)], &[starting(began)]).len(),
        1
    );
    assert_eq!(
        joined(&rows, vec![(own, None)], &[starting(began + 60_000)]).len(),
        3
    );
}

#[test]
fn a_session_of_togle_that_goes_on_in_another_window_says_so() {
    let home = Home::new();
    write(&home.claude_file(ONE), &[home.asked(ONE, "Plant tulips")]);
    let mut rows = home.look();
    rows[0].open = Some(open::Open {
        how: Outside::Terminal,
        pid: std::process::id(),
        working: true,
        waiting: false,
        reported: None,
        #[cfg(feature = "reach-setup")]
        commands: false,
        job: None,
    });
    let mut own = rows[0].session();
    own.id = 7;
    own.outside = None;
    own.working = false;
    own.can_resume = true;
    own.updated_at = 1;
    let shown = |own: &Session| {
        let listed = joined(&rows, vec![(own.clone(), Some(rows[0].thread()))], &[]);
        assert_eq!((listed.len(), listed[0].id), (1, 7));
        let row = &listed[0];
        (row.outside, row.working, row.can_resume, row.updated_at)
    };
    let newest = rows[0].updated;
    assert_eq!(shown(&own), (Some(Outside::Terminal), true, false, newest));
    // While Togle runs it, the open program is Togle's own.
    own.ended = false;
    assert_eq!(shown(&own), (None, false, true, 1));
}

/// The look that finds them comes only every few seconds.
#[test]
fn claude_idle_note_only_shows_a_result_from_this_run() -> Result<()> {
    use togle_session::AgentStatus::*;
    let home = Home::new();
    let file = home.claude_file(ONE);
    let (account, _) = home.account(Provider::Claude);
    let note = account
        .join("sessions")
        .join(format!("{}.json", std::process::id()));
    let now = std::time::SystemTime::now();
    let started = millis(now);
    let says = |state, began| {
        write(
            &note,
            &[json!({"sessionId": ONE, "status": state, "startedAt": began})],
        )
    };
    let mut done = home.answered(ONE, "Done");
    done["timestamp"] = chrono::DateTime::<chrono::Utc>::from(now)
        .to_rfc3339()
        .into();
    write(&file, &[home.asked(ONE, "Plant tulips"), done.clone()]);
    says("idle", started);
    let row = home.look().remove(0);
    assert_eq!(row.session().agent_status(), Ready);
    says("busy", started);
    assert_eq!(row.session().agent_status(), Working);
    says("idle", started + 1);
    assert_eq!(row.session().agent_status(), Idle);
    says("idle", started);
    add(&file, &[home.asked(ONE, "Another turn")]);
    assert_eq!(home.look()[0].session().agent_status(), Idle);
    done["isApiErrorMessage"] = true.into();
    add(&file, &[done]);
    assert_eq!(home.look()[0].session().agent_status(), Failed);
    Ok(())
}

#[test]
fn an_open_conversation_shows_what_its_program_says_now() {
    let home = Home::new();
    write(&home.claude_file(ONE), &[home.asked(ONE, "Plant tulips")]);
    let (account, _) = home.account(Provider::Claude);
    let note = format!("{}.json", std::process::id());
    let note = account.join("sessions").join(note);
    let says = |thread: &str, status: &str| {
        write(&note, &[json!({"sessionId": thread, "status": status})]);
    };
    says(ONE, "busy");
    let row = home.look().remove(0);
    let shown = || {
        let session = row.session();
        (session.outside, session.working, session.waiting)
    };
    let open = Some(Outside::Terminal);
    assert_eq!(shown(), (open, true, 0));
    assert_eq!(
        row.session().agent_status(),
        togle_session::AgentStatus::Working
    );
    says(ONE, "waiting");
    assert_eq!(shown(), (open, false, 1));
    assert_eq!(
        row.session().agent_status(),
        togle_session::AgentStatus::Waiting
    );
    says(ONE, "shell");
    assert_eq!(
        row.session().agent_status(),
        togle_session::AgentStatus::Watching
    );
    says(ONE, "idle");
    assert_eq!(shown(), (open, false, 0));
    assert_eq!(
        row.session().agent_status(),
        togle_session::AgentStatus::Idle
    );
    // It went on with another conversation.
    says(TWO, "busy");
    assert_eq!(shown(), (Some(Outside::Saved), false, 0));

    let (folder, _) = home.account(Provider::Codex);
    let file = format!("sessions/2026/12/20/rollout-2026-12-20T10-00-00-{TWO}.jsonl");
    let file = folder.join(file);
    let event = |kind: &str| {
        let now = chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now());
        json!({"type": "event_msg", "timestamp": now.to_rfc3339(),
            "payload": {"type": kind, "message": "Paint the fence"}})
    };
    let begin = json!({"type": "session_meta", "payload": {"id": TWO, "source": "cli",
        "thread_source": "user", "cwd": home.project, "timestamp": "2026-12-20T10:00:00Z"}});
    write(
        &file,
        &[begin, event("user_message"), event("task_started")],
    );
    let mut rows = home.look();
    rows.retain(|row| row.profile.provider == Provider::Codex);
    assert!(rows[0].session().working);
    add(&file, &[event("task_complete")]);
    assert!(!rows[0].session().working);
}

#[test]
fn work_in_the_background_opens_here_and_a_closed_program_is_not_open() {
    let home = Home::new();
    write(&home.claude_file(ONE), &[home.asked(ONE, "Plant tulips")]);
    let mut row = home.look().remove(0);
    let mut open = open::Open {
        how: Outside::Background,
        pid: std::process::id(),
        working: false,
        waiting: true,
        reported: None,
        #[cfg(feature = "reach-setup")]
        commands: false,
        job: Some("3f9c01ab".into()),
    };
    row.open = Some(open.clone());
    let shown = row.session();
    assert_eq!(shown.outside, Some(Outside::Background));
    assert!(shown.can_resume && shown.waiting == 1);
    // Its agent did not name it, so nobody can open its screen.
    open.job = None;
    row.open = Some(open.clone());
    assert!(!row.session().can_resume);
    // The last look saw this program, and it has ended since.
    open.pid = 4_294_967_294;
    row.open = Some(open);
    let shown = row.session();
    assert_eq!(shown.outside, Some(Outside::Saved));
    assert!(shown.can_resume && shown.waiting == 0);
}

#[test]
fn a_title_is_one_short_line_without_credentials() {
    assert_eq!(title("  Plant\n\n the   tulips "), "Plant the tulips");
    let long = title(&"tulip ".repeat(60));
    assert!(long.chars().count() <= TITLE && long.ends_with('…'));
    assert!(!title("Use sk-ant-0123456789abcdefghijklmnop please").contains("0123456789"));
}

#[test]
fn grok_lists_interactive_sessions_skips_headless_and_reading_and_resolves_found_file() -> Result<()>
{
    let home = Home::new();
    let (folder, _) = home.account(Provider::Grok);
    let data = crate::codex::dev_home()?;
    let write_session = |thread: &str, summary: Value, updates: &[Value]| {
        let dir = folder.join("sessions/bucket").join(thread);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("summary.json"), summary.to_string()).unwrap();
        write(&dir.join("updates.jsonl"), updates);
    };
    let user_msg = |thread: &str, text: &str| {
        json!({
            "method": "session/update",
            "params": {
                "sessionId": thread,
                "update": {
                    "sessionUpdate": "user_message_chunk",
                    "content": {"type": "text", "text": text}
                }
            }
        })
    };
    write_session(
        ONE,
        json!({
            "info": {"id": ONE, "cwd": home.project},
            "generated_title": "Prune the hedges",
            "created_at": "2026-12-28T10:00:00Z",
            "updated_at": "2026-12-28T10:05:00Z",
            "num_messages": 2
        }),
        &[user_msg(ONE, "Please prune the hedges")],
    );
    write_session(
        TWO,
        json!({
            "info": {"id": TWO, "cwd": home.project},
            "session_kind": "headless",
            "session_summary": "Batch run",
            "num_messages": 2
        }),
        &[user_msg(TWO, "Hidden batch")],
    );
    write_session(
        THREE,
        json!({
            "info": {"id": THREE, "cwd": data.join("reading")},
            "generated_title": "Read mail",
            "num_messages": 2
        }),
        &[user_msg(THREE, "Mail check")],
    );
    const FOUR: &str = "41234567-89ab-cdef-0123-456789abcdef";
    write_session(
        FOUR,
        json!({
            "info": {"id": FOUR, "cwd": home.project},
            "num_messages": 1
        }),
        &[user_msg(FOUR, "Fallback prompt title")],
    );
    let now_us = millis(std::time::SystemTime::now()) * 1000;
    fs::write(
        folder.join("active_sessions.json"),
        json!([{"session_id": ONE, "pid": std::process::id(), "pid_start": now_us}]).to_string(),
    )?;
    let found = home.look();
    assert_eq!(
        titles(&found),
        ["Fallback prompt title", "Prune the hedges"]
    );
    let one = found.iter().find(|row| row.thread == ONE).unwrap();
    assert_eq!(one.session().outside, Some(Outside::Terminal));
    let record = one.source(&home.root)?;
    assert_eq!(
        record.file()?,
        folder
            .join("sessions/bucket")
            .join(ONE)
            .join("updates.jsonl")
    );
    Ok(())
}

#[test]
fn agy_lists_top_level_sessions_skips_subagents_and_resolves_found_file() -> Result<()> {
    let home = Home::new();
    let (folder, _) = home.account(Provider::Antigravity);
    let db = rusqlite::Connection::open(folder.join("conversation_summaries.db"))?;
    db.execute_batch(
        "CREATE TABLE conversation_summaries(
            conversation_id TEXT, title TEXT, preview TEXT, step_count INTEGER,
            last_modified_time TEXT, status TEXT, not_fully_idle INTEGER,
            has_waiting_steps INTEGER, workspace_uris TEXT,
            parent_conversation_id TEXT, non_top_level INTEGER, killed INTEGER
        );",
    )?;
    let convs = folder.join("conversations");
    fs::create_dir_all(&convs)?;
    for id in [ONE, TWO, THREE] {
        fs::write(convs.join(format!("{id}.db")), b"stub")?;
    }
    let uri = url::Url::from_directory_path(&home.project).unwrap();
    let uris = serde_json::to_string(&[uri.as_str()])?;
    let now = chrono::DateTime::<chrono::Utc>::from(SystemTime::now())
        .format("%Y-%m-%d %H:%M:%S%.6f+00:00")
        .to_string();
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1,'Fix parser','preview',5,?2,'CASCADE_RUN_STATUS_RUNNING',1,0,?3,'',0,0)",
        rusqlite::params![ONE, now, uris],
    )?;
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1,'','Preview title',3,?2,'CASCADE_RUN_STATUS_IDLE',0,1,?3,'',0,0)",
        rusqlite::params![TWO, now, uris],
    )?;
    // Subagent and empty and killed rows must be skipped.
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1,'Subagent','sub',2,?2,'CASCADE_RUN_STATUS_IDLE',0,0,?3,?4,1,0)",
        rusqlite::params![THREE, now, uris, ONE],
    )?;
    const FOUR: &str = "41234567-89ab-cdef-0123-456789abcdef";
    fs::write(convs.join(format!("{FOUR}.db")), b"stub")?;
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1,'Empty','empty',0,?2,'CASCADE_RUN_STATUS_IDLE',0,0,?3,'',0,0)",
        rusqlite::params![FOUR, now, uris],
    )?;
    const FIVE: &str = "51234567-89ab-cdef-0123-456789abcdef";
    fs::write(convs.join(format!("{FIVE}.db")), b"stub")?;
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1,'Killed','killed',4,?2,'CASCADE_RUN_STATUS_IDLE',0,0,?3,'',0,1)",
        rusqlite::params![FIVE, now, uris],
    )?;
    let found = home.look();
    assert_eq!(titles(&found), ["Fix parser", "Preview title"]);
    let one = found.iter().find(|row| row.thread == ONE).unwrap();
    assert!(one.session().working);
    assert_eq!(one.session().outside, Some(Outside::Terminal));
    let two = found.iter().find(|row| row.thread == TWO).unwrap();
    assert_eq!(two.session().waiting, 1);
    let record = one.source(&home.root)?;
    assert_eq!(record.file()?, convs.join(format!("{ONE}.db")));
    Ok(())
}

/// How long the real folders take. It prints numbers only, no name and no text.
#[test]
#[ignore = "Reads the agent folders of this computer. Set TOGLE_NATIVE_FIND_AGENTS=1."]
fn this_computer_in_numbers() -> Result<()> {
    let root = tempfile::tempdir()?;
    let root = root.path();
    let timed = |name: &str, work: &mut dyn FnMut() -> Result<String>| -> Result<()> {
        let start = Instant::now();
        let text = work()?;
        println!("{name}: {} ms{text}", start.elapsed().as_millis());
        Ok(())
    };
    timed("accounts", &mut || {
        accounts::refresh(root)?;
        let count = |provider| local::profiles_in(root, provider).map(|rows| rows.len());
        let counts: Result<Vec<_>> = Provider::WORKERS.into_iter().map(count).collect();
        Ok(format!(", {:?} of {:?}", counts?, Provider::WORKERS))
    })?;
    let mut memory = Memory::default();
    let mut rows = Vec::new();
    for name in ["first look", "next look"] {
        timed(name, &mut || {
            rows = look(root, &mut memory, false);
            Ok(format!(", {} conversations", rows.len()))
        })?;
    }
    for provider in Provider::WORKERS {
        let of = || rows.iter().filter(|row| row.profile.provider == provider);
        let open = of().filter_map(|row| row.open.as_ref().map(|open| open.how));
        println!(
            "{provider:?}: {} conversations, {} can go on here, open {:?}, {} work, {} wait",
            of().count(),
            of().filter(|row| row.session().can_resume).count(),
            open.collect::<Vec<_>>(),
            of().filter(|row| row.session().working).count(),
            of().filter(|row| row.session().waiting > 0).count(),
        );
    }
    let mut largest: Vec<_> = rows.iter().collect();
    largest.sort_by_key(|row| std::cmp::Reverse(row.state().size));
    let hermes = rows.iter().find(|row| row.file.is_none());
    for row in largest.into_iter().take(6).chain(hermes) {
        let size = row.state().size >> 20;
        let name = format!("open {:?} of {size} MB", row.profile.provider);
        timed(&name, &mut || {
            let mut archive = row.archive(root)?;
            archive.follow_found(&mut None)?;
            Ok(format!(", {} cards", archive.messages.len()))
        })?;
    }
    Ok(())
}
