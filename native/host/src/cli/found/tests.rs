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
        look(&self.root, &mut Heads::new())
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
    let saved = super::super::saved(&home.root)?;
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
        pid: 0,
        working: true,
        waiting: false,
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
        let counts: Result<Vec<_>> = Provider::ALL.into_iter().map(count).collect();
        Ok(format!(", {:?} of {:?}", counts?, Provider::ALL))
    })?;
    let mut known = Heads::new();
    let mut rows = Vec::new();
    for name in ["first look", "next look"] {
        timed(name, &mut || {
            rows = look(root, &mut known);
            Ok(format!(", {} conversations", rows.len()))
        })?;
    }
    for provider in Provider::ALL {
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
