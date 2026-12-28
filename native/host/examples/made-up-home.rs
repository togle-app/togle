//! A made-up person's computer: accounts of Claude Code, Codex and Hermes with
//! conversations, kept the way these programs keep them. Tests point a host
//! that looks for agents at its folders. Everything lies in one new folder, and
//! no sign-in, key, provider or network takes part.
//!
//! `made-up-home <new folder> <test agent> <process>` prints as JSON what the
//! host needs and what it should find. The process stands for an editor that
//! has one of the conversations open.
use anyhow::{Context, Result};
use chrono::DateTime;
use serde_json::{Value, json};
use std::{
    env::consts::EXE_SUFFIX,
    fs::{self, File},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const HOUR: i64 = 60 * 60;
const WEEK: i64 = 7 * 24 * HOUR;

/// Conversations that the person can have open without Togle.
const IN_TERMINAL: &str = "409e5db2-7fa6-415c-9e8b-a26dc4f50718";
const IN_BACKGROUND: &str = "51af6ec3-80b7-426d-8f9c-b37ed506182a";
const JOB: &str = "3f9c01ab";

#[allow(dead_code)] // The Rust test takes only `build`.
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [folder, agent, process] = args.as_slice() else {
        anyhow::bail!("made-up-home <new folder> <test agent> <process>")
    };
    let made = build(Path::new(folder), Path::new(agent), process.parse()?)?;
    println!("{made}");
    Ok(())
}

/// Fills a new folder, and says what a host should find in it.
pub fn build(folder: &Path, agent: &Path, editor: u32) -> Result<Value> {
    fs::create_dir(folder).context("Choose a new folder")?;
    let root = plain(folder.canonicalize()?);
    let person = root.join("person");
    let (local, roaming) = (root.join("local"), root.join("roaming"));
    let (garden, bakery) = (root.join("Projects/Garden"), root.join("Projects/Bakery"));
    let (bin, notes) = (person.join(".local").join("bin"), root.join("notes"));
    for folder in [&local, &roaming, &garden, &bakery, &bin, &notes] {
        fs::create_dir_all(folder)?;
    }
    let (garden, bakery) = (plain(garden.canonicalize()?), plain(bakery.canonicalize()?));
    for name in ["claude", "codex", "hermes"] {
        fs::copy(agent, bin.join(format!("{name}{EXE_SUFFIX}")))?;
    }
    // The test agent runs with an account that Togle did not make only when
    // the account lies in here.
    fs::write(notes.join("made-up-home"), root.to_str().context("Path")?)?;

    let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
    let mut home = Home {
        now,
        sessions: Vec::new(),
    };
    let claude = Account::new("claude", "Default", person.join(".claude"));
    let studio = Account::new("claude", "Studio", person.join(".claude-studio"));
    let second = Account::new("claude", "Account 2", person.join(".claude-2"));
    let codex = Account::new("codex", "Default", person.join(".codex"));
    let hermes = if cfg!(windows) {
        local.join("hermes")
    } else {
        person.join(".hermes")
    };
    let hermes = Account::new("hermes", "Default", hermes);

    let said =
        |rows: &[[&str; 2]]| -> Turns { rows.iter().map(|row| row.map(Into::into)).collect() };
    home.claude(
        &claude,
        Talk {
            key: "garden",
            thread: "0c5a1f7e-3b62-4d18-9a47-6e2f80b1c3d4",
            title: "Garden plan",
            folder: &garden,
            turns: said(&[
                ["Plan the garden for spring", "I drew four beds."],
                ["Put the tulips by the gate", "The tulips are by the gate."],
            ]),
            ago: HOUR,
        },
        &[
            json!({"type": "ai-title", "aiTitle": "Four beds for spring"}),
            json!({"type": "custom-title", "customTitle": "Garden plan"}),
        ],
    )?;
    // A script asked this one, so nobody looks for it in a list.
    let script = Talk {
        key: "script",
        thread: "73c18fe5-a2d9-448f-8bbe-d590f728304c",
        title: "Sort the photos",
        folder: &garden,
        turns: said(&[["Sort the photos", "The photos are sorted."]]),
        ago: 60,
    };
    home.claude_file(&claude, &script, "sdk-cli", &[])?;
    // The work between the answers takes more than the host reads at once.
    home.claude(
        &claude,
        Talk {
            key: "long",
            thread: "1d6b2a8f-4c73-4e29-8b58-7f3a91c2d4e5",
            title: "Seed catalogue",
            folder: &garden,
            turns: (1..=160)
                .map(|number| {
                    [
                        format!("Seed {number}?"),
                        format!("Seed {number} is listed."),
                    ]
                })
                .collect(),
            ago: 2 * HOUR,
        },
        &[json!({"type": "ai-title", "aiTitle": "Seed catalogue"})],
    )?;
    home.claude(
        &claude,
        Talk {
            key: "editor",
            thread: "2e7c3b90-5d84-4f3a-9c69-804ba2d3e5f6",
            title: "Water the roses",
            folder: &garden,
            turns: said(&[["Water the roses", "The roses have water."]]),
            ago: 3 * HOUR,
        },
        &[],
    )?;
    let open = claude.home.join("sessions").join(format!("{editor}.json"));
    fs::create_dir_all(open.parent().context("Folder")?)?;
    fs::write(
        &open,
        json!({"sessionId": "2e7c3b90-5d84-4f3a-9c69-804ba2d3e5f6", "status": "idle",
            "kind": "interactive", "entrypoint": "claude-vscode", "startedAt": now * 1000})
        .to_string(),
    )?;
    home.claude(
        &claude,
        Talk {
            key: "gone",
            thread: "3f8d4ca1-6e95-404b-8d7a-915cb3e4f607",
            title: "Paint the old shed",
            folder: &garden.with_file_name("Shed"),
            turns: said(&[["Paint the old shed", "The shed is green."]]),
            ago: 5 * HOUR,
        },
        &[],
    )?;
    home.claude(
        &studio,
        Talk {
            key: "studio",
            thread: IN_TERMINAL,
            title: "Label for the rye bread",
            folder: &bakery,
            turns: said(&[["Label for the rye bread", "The label says rye."]]),
            ago: 6 * HOUR,
        },
        &[],
    )?;
    home.claude(
        &second,
        Talk {
            key: "old",
            thread: IN_BACKGROUND,
            title: "Winter opening hours",
            folder: &bakery,
            turns: said(&[["Winter opening hours", "Open from eight to two."]]),
            ago: WEEK + 48 * HOUR,
        },
        &[],
    )?;
    home.codex(
        &codex,
        Talk {
            key: "codex",
            thread: "62b07fd4-91c8-437e-9aad-c48fe617293b",
            title: "A blue fence",
            folder: &garden,
            turns: said(&[
                ["Paint the fence", "Which colour?"],
                ["Blue", "The fence is blue."],
            ]),
            ago: 4 * HOUR,
        },
    )?;
    home.hermes(
        &hermes,
        Talk {
            key: "hermes",
            thread: "20261221_205059_389fe2",
            title: "Order more flour",
            folder: &bakery,
            turns: said(&[["How much flour is left?", "Two bags are left."]]),
            ago: 7 * HOUR,
        },
    )?;
    let accounts = [&claude, &studio, &second, &codex, &hermes].map(
        |account| json!({"provider": account.provider, "name": account.name, "home": account.home}),
    );
    // The test starts these in the place of the person, who works without
    // Togle: one in a terminal, and one in the background, which goes on
    // until its input closes.
    let program = bin.join(format!("claude{EXE_SUFFIX}"));
    let run = |key: &str, account: &Account, args: &[&str]| {
        json!({"session": key, "program": program, "args": args, "folder": bakery,
            "env": {"CLAUDE_CONFIG_DIR": account.home}})
    };
    let programs = json!({
        "terminal": run("studio", &studio, &["--resume", IN_TERMINAL, "--model", "opus"]),
        "background": run("old", &second, &["--bg-job", JOB, "--resume", IN_BACKGROUND]),
    });
    Ok(json!({
        "root": root, "projects": {"garden": garden, "bakery": bakery},
        "bin": bin, "notes": notes, "editor": open,
        "accounts": accounts, "sessions": home.sessions, "programs": programs, "job": JOB,
        "env": {
            "HOME": person, "USERPROFILE": person, "LOCALAPPDATA": local, "APPDATA": roaming,
            "XDG_CONFIG_HOME": roaming, "PATH": path(&bin)?,
            "TOGLE_NATIVE_FIND_AGENTS": "1", "TOGLE_NATIVE_SHARE_ALL": "1",
            "TOGLE_TEST_AGENT_NOTES": notes,
        },
        // What this computer's own agents leave in the environment.
        "unset": [
            "CLAUDE_CONFIG_DIR", "CODEX_HOME", "HERMES_HOME", "ANTHROPIC_API_KEY",
            "OPENAI_API_KEY", "HERMES_YOLO_MODE", "TOGLE_NATIVE_CLAUDE", "TOGLE_NATIVE_CODEX",
            "TOGLE_NATIVE_HERMES", "TOGLE_SESSION_KEY", "TOGLE_SESSION_KEY_COPY",
        ],
    }))
}

/// The PATH of the host. A real agent of this computer must not be on it. The
/// host finds the made-up ones on Windows by itself. Another system can have a
/// real one in a system folder, so the made-up ones come first there.
fn path(bin: &Path) -> Result<String> {
    let folders: Vec<PathBuf> = if cfg!(windows) {
        let windows = std::env::var_os("SystemRoot").context("SystemRoot")?;
        let system = Path::new(&windows).join("System32");
        vec![
            system.clone(),
            windows.into(),
            system.join("WindowsPowerShell\\v1.0"),
        ]
    } else {
        vec![
            bin.into(),
            "/usr/local/bin".into(),
            "/usr/bin".into(),
            "/bin".into(),
        ]
    };
    let path = std::env::join_paths(folders)?;
    Ok(path.to_str().context("PATH")?.into())
}

/// A path the way a person's own terminal spells it.
fn plain(path: PathBuf) -> PathBuf {
    let short = path.to_str().and_then(|path| path.strip_prefix(r"\\?\"));
    short.map(PathBuf::from).unwrap_or(path)
}

struct Account {
    provider: &'static str,
    name: &'static str,
    home: PathBuf,
}

impl Account {
    fn new(provider: &'static str, name: &'static str, home: PathBuf) -> Self {
        Self {
            provider,
            name,
            home,
        }
    }
}

/// What the person asked, each with the answer.
type Turns = Vec<[String; 2]>;

struct Talk<'a> {
    key: &'a str,
    thread: &'a str,
    /// What the list shows. The records say it in different places.
    title: &'a str,
    folder: &'a Path,
    turns: Turns,
    /// Seconds since its agent last wrote to it.
    ago: i64,
}

struct Home {
    now: i64,
    /// What the host should list, in the order of these calls.
    sessions: Vec<Value>,
}

impl Home {
    fn listed(&mut self, account: &Account, talk: &Talk<'_>) {
        self.sessions.push(json!({
            "key": talk.key, "provider": account.provider, "account": account.name,
            "home": account.home, "thread": talk.thread, "title": talk.title,
            "folder": talk.folder, "folder_exists": talk.folder.is_dir(),
            "texts": talk.turns.concat(), "updated_at": (self.now - talk.ago) * 1000,
            "this_week": talk.ago < WEEK,
        }));
    }

    /// One minute for each turn, and the last one ends when the file changed.
    fn time(&self, talk: &Talk<'_>, turn: usize) -> Result<DateTime<chrono::Utc>> {
        let minutes = i64::try_from(talk.turns.len() - turn)? - 1;
        DateTime::from_timestamp(self.now - talk.ago - 60 * minutes, 0).context("Time")
    }

    fn claude(&mut self, account: &Account, talk: Talk<'_>, names: &[Value]) -> Result<()> {
        self.claude_file(account, &talk, "cli", names)?;
        self.listed(account, &talk);
        Ok(())
    }

    fn claude_file(
        &self,
        account: &Account,
        talk: &Talk<'_>,
        by: &str,
        names: &[Value],
    ) -> Result<()> {
        let rows = self.claude_rows(talk, by, names)?;
        let folder = account.home.join("projects").join(bucket(talk.folder)?);
        let file = folder.join(format!("{}.jsonl", talk.thread));
        write(&file, &rows, self.now - talk.ago)
    }

    fn claude_rows(&self, talk: &Talk<'_>, by: &str, names: &[Value]) -> Result<Vec<Value>> {
        let long = talk.turns.len() > 10;
        let mut rows = Vec::new();
        for (turn, [asked, answered]) in talk.turns.iter().enumerate() {
            let row = |kind: &str, message: Value| -> Result<Value> {
                Ok(
                    json!({"type": kind, "sessionId": talk.thread, "cwd": talk.folder,
                    "entrypoint": by, "timestamp": self.time(talk, turn)?.to_rfc3339(),
                    "message": message}),
                )
            };
            rows.push(row("user", json!({"role": "user", "content": asked}))?);
            if long {
                rows.push(json!({"type": "progress", "sessionId": talk.thread,
                    "data": "x".repeat(20_000)}));
            }
            rows.push(row(
                "assistant",
                json!({"role": "assistant", "stop_reason": "end_turn",
                    "content": [{"type": "text", "text": answered}]}),
            )?);
        }
        for name in names {
            let mut row = name.clone();
            row["sessionId"] = json!(talk.thread);
            rows.push(row);
        }
        Ok(rows)
    }

    fn codex(&mut self, account: &Account, talk: Talk<'_>) -> Result<()> {
        let helper = Talk {
            key: "helper",
            thread: "84d290f6-b3ea-459a-9ccf-e6a1083a415d",
            title: "Review the fence",
            folder: talk.folder,
            turns: vec![["Review the fence".into(), "It is fine.".into()]],
            ago: talk.ago - 60,
        };
        let of = json!({"subagent": {"other": "review"}});
        for (talk, source, begun_by) in [
            (&talk, json!("cli"), json!("user")),
            (&helper, of, json!("subagent")),
        ] {
            let began = self.time(talk, 0)?;
            let mut rows = vec![
                json!({"timestamp": began.to_rfc3339(), "type": "session_meta", "payload": {
                "id": talk.thread, "timestamp": began.to_rfc3339(), "cwd": talk.folder,
                "source": source, "thread_source": begun_by}}),
            ];
            for (turn, [asked, answered]) in talk.turns.iter().enumerate() {
                let time = self.time(talk, turn)?.to_rfc3339();
                let mut event = |payload: Value| {
                    rows.push(json!({"timestamp": time, "type": "event_msg", "payload": payload}));
                };
                event(json!({"type": "task_started"}));
                event(json!({"type": "user_message", "message": asked}));
                event(json!({"type": "agent_message", "message": answered}));
                event(json!({"type": "task_complete"}));
            }
            let day = began.format("sessions/%Y/%m/%d").to_string();
            let name = began.format("rollout-%Y-%m-%dT%H-%M-%S").to_string();
            let file = account
                .home
                .join(day)
                .join(format!("{name}-{}.jsonl", talk.thread));
            write(&file, &rows, self.now - talk.ago)?;
        }
        let name = |name: &str| json!({"id": talk.thread, "thread_name": name});
        write(
            &account.home.join("session_index.jsonl"),
            &[name("Fence"), name(talk.title)],
            self.now - talk.ago,
        )?;
        self.listed(account, &talk);
        Ok(())
    }

    fn hermes(&mut self, account: &Account, talk: Talk<'_>) -> Result<()> {
        fs::create_dir_all(&account.home)?;
        let db = rusqlite::Connection::open(account.home.join("state.db"))?;
        db.execute_batch(
            "CREATE TABLE sessions(id TEXT, source TEXT, cwd TEXT, title TEXT, started_at REAL,
                 ended_at REAL, last_activity_at REAL, archived INTEGER, hidden INTEGER);
             CREATE TABLE messages(id INTEGER PRIMARY KEY, session_id TEXT, role TEXT, content TEXT,
                 timestamp REAL, active INTEGER DEFAULT 1, _compressed_summary INTEGER);",
        )?;
        let folder = talk.folder.to_str().context("Path")?;
        let ends = self.now - talk.ago;
        // A schedule asked the newer one.
        for (thread, source, title, ends) in [
            (talk.thread, "cli", talk.title, ends),
            ("20261221_215059_4a90f3", "cron", "Nightly count", ends + 60),
        ] {
            db.execute(
                "INSERT INTO sessions VALUES(?1,?2,?3,?4,?5,?6,?6,0,0)",
                rusqlite::params![thread, source, folder, title, ends - 60, ends],
            )?;
            for (turn, [asked, answered]) in talk.turns.iter().enumerate() {
                let time = self.time(&talk, turn)?.timestamp();
                for (role, content) in [("user", asked), ("assistant", answered)] {
                    db.execute(
                        "INSERT INTO messages(session_id,role,content,timestamp) VALUES(?1,?2,?3,?4)",
                        rusqlite::params![thread, role, content, time],
                    )?;
                }
            }
        }
        self.listed(account, &talk);
        Ok(())
    }
}

/// Claude Code names the folder of a project after its path.
fn bucket(folder: &Path) -> Result<String> {
    let path = folder.to_str().context("Path")?;
    let plain = |letter: char| match letter {
        letter if letter.is_ascii_alphanumeric() => letter,
        _ => '-',
    };
    anyhow::ensure!(path.len() < 200, "Choose a shorter folder");
    Ok(path.chars().map(plain).collect())
}

fn write(path: &Path, rows: &[Value], changed: i64) -> Result<()> {
    fs::create_dir_all(path.parent().context("Folder")?)?;
    let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
    fs::write(path, text)?;
    let changed = UNIX_EPOCH + Duration::from_secs(changed.try_into()?);
    File::options()
        .write(true)
        .open(path)?
        .set_modified(changed)?;
    Ok(())
}
