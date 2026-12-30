//! A host on a made-up person's computer. It finds every agent, account and
//! conversation, reads them without changing a file, and goes on with one of
//! them in its own agent.
use super::{Running, endpoint, fixture_host, list, test_agent, until};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env::consts::EXE_SUFFIX,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_session::{Action, Outside, Provider, Reply, Session};

#[path = "../../examples/made-up-home.rs"]
mod made_up_home;
#[path = "moves.rs"]
mod moves;

const WORDS: &str = "Go on with it";
const OPTIONAL_PROGRAMS: [Provider; 2] = [Provider::Grok, Provider::Antigravity];

struct Computer {
    dir: tempfile::TempDir,
    endpoint: PathBuf,
    made: Value,
}

impl Computer {
    fn new() -> anyhow::Result<Self> {
        let dir = tempfile::tempdir()?;
        let agent = test_agent(dir.path());
        // The test itself stands for the editor that has a conversation open.
        let made = made_up_home::build(&dir.path().join("made"), &agent, std::process::id())?;
        // The host also searches the user's registered program folders on
        // Windows. Keep optional CLIs inside this fixture on every platform.
        for provider in OPTIONAL_PROGRAMS {
            let name = format!("{}{EXE_SUFFIX}", provider.key());
            fs::copy(&agent, path(&made["bin"]).join(name))?;
        }
        Ok(Self {
            endpoint: endpoint(dir.path()),
            made,
            dir,
        })
    }

    fn start(&self) -> (Running, Client) {
        let mut host = fixture_host();
        for name in self.made["unset"].as_array().unwrap() {
            host.env_remove(name.as_str().unwrap());
        }
        for (name, value) in self.made["env"].as_object().unwrap() {
            host.env(name, value.as_str().unwrap());
        }
        host.arg(&self.endpoint)
            .arg("serve")
            .env("TOGLE_NATIVE_DEV_DATA", self.dir.path().join("data"))
            .env_remove("TOGLE_NATIVE_GROK")
            .env_remove("TOGLE_NATIVE_AGY")
            .env_remove("GROK_HOME")
            .env_remove("TOGLE_NATIVE_UPDATE_GATE");
        let host = Running(host.spawn().unwrap());
        (host, until(|| Client::connect(&self.endpoint).ok()))
    }

    fn path(&self, name: &str) -> PathBuf {
        path(&self.made[name])
    }

    /// The conversations of the person, the newest first.
    fn sessions(&self) -> Vec<&Value> {
        let mut rows: Vec<_> = self.made["sessions"].as_array().unwrap().iter().collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row["updated_at"].as_u64()));
        rows
    }

    fn session(&self, key: &str) -> &Value {
        let mut rows = self.sessions().into_iter();
        rows.find(|row| row["key"] == key).unwrap()
    }

    /// What the agent with this number was told, as its folder, its account
    /// and its arguments, and then the words that it got.
    fn told(&self, pid: u32) -> Vec<String> {
        let log = self.path("notes").join(format!("fixture-{pid}.txt"));
        until(|| {
            let text = fs::read_to_string(&log).ok()?;
            let lines: Vec<_> = text.lines().map(str::to_owned).collect();
            (lines.len() >= 3).then_some(lines)
        })
    }

    /// The agent of the account runs in the folder of the project, and goes
    /// on with the same conversation.
    #[track_caller]
    fn goes_on(&self, client: &mut Client, made: &Value, started: &Session, args: &str) {
        assert!(!started.ended && started.pid > 0);
        let told = self.told(started.pid);
        let same = |a: &Path, b: &Path| a.canonicalize().unwrap() == b.canonicalize().unwrap();
        assert!(same(Path::new(&told[0]), &path(&made["folder"])));
        // The ordinary Claude Code and Codex find their folder themselves.
        let provider: Provider = serde_json::from_value(made["provider"].clone()).unwrap();
        let variable = provider.home_variable().unwrap();
        if made["account"] == "Default" && provider != Provider::Hermes {
            assert_eq!(told[1], format!("{variable} is not set"));
        } else {
            let folder = told[1].strip_prefix(&format!("{variable}=")).unwrap();
            assert!(same(Path::new(folder), &path(&made["home"])));
        }
        assert_eq!(told[2], args);
        let now = row(client, made);
        assert!(now.id == started.id && now.outside.is_none() && !now.ended);
    }

    /// Every file and folder of the person.
    fn files(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        let mut found = BTreeMap::new();
        let mut folders = vec![self.path("root")];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path == self.path("notes") {
                    continue;
                }
                let data = path.is_file().then(|| fs::read(&path).unwrap());
                if data.is_none() {
                    folders.push(path.clone());
                }
                found.insert(path, data);
            }
        }
        found
    }

    fn changed(&self, before: &BTreeMap<PathBuf, Option<Vec<u8>>>) -> Vec<PathBuf> {
        let now = self.files();
        let every = before.keys().chain(now.keys());
        let mut paths: Vec<_> = every
            .filter(|path| before.get(*path) != now.get(*path))
            .cloned()
            .collect();
        paths.sort();
        paths.dedup();
        paths
    }
}

fn path(value: &Value) -> PathBuf {
    value.as_str().unwrap().into()
}

/// The row of one conversation, which must be in the list once.
#[track_caller]
fn row(client: &mut Client, made: &Value) -> Session {
    let mut rows = list(client);
    rows.retain(|row| row.label.as_deref() == made["title"].as_str());
    assert_eq!(rows.len(), 1, "{} is listed once", made["title"]);
    rows.remove(0)
}

/// Every message of a conversation, read page by page from its end.
fn texts(client: &mut Client, session: u64) -> Vec<String> {
    // Without a renderer the host can't tell what a running agent does, and
    // its notice about that stays.
    let shows = std::env::var_os("TOGLE_GHOSTTY_VT").is_some();
    let mut chat = until(
        || match client.call(Action::CodexChat { session }).unwrap() {
            Reply::Chat(chat) if chat.notice.is_none() || !shows => Some(chat),
            Reply::Chat(_) => None,
            reply => panic!("Expected the conversation, got {reply:?}"),
        },
    );
    let mut cards = std::mem::take(&mut chat.messages);
    while chat.earlier {
        let before = cards[0].id.clone();
        let reply = client.call(Action::EarlierChat { session, before });
        let Reply::EarlierChat(page) = reply.unwrap() else {
            panic!("An earlier part is missing")
        };
        assert!(!page.messages.is_empty());
        chat.earlier = page.earlier;
        cards.splice(0..0, page.messages);
    }
    for (index, card) in cards.iter().enumerate() {
        assert_eq!(card.user, index % 2 == 0, "{}", card.text);
    }
    cards.into_iter().map(|card| card.text).collect()
}

/// Waits until the conversation has these messages and no others.
#[track_caller]
fn reads(client: &mut Client, session: u64, expected: &[String]) {
    let limit = Instant::now() + Duration::from_secs(15);
    let mut read = texts(client, session);
    while read.len() < expected.len() && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(100));
        read = texts(client, session);
    }
    let ends = (read.first(), read.iter().rev().take(3).collect::<Vec<_>>());
    assert_eq!(read.len(), expected.len(), "It reads {ends:?}");
    assert_eq!(read, expected);
}

fn strings(value: &Value) -> Vec<String> {
    serde_json::from_value(value.clone()).unwrap()
}

#[track_caller]
fn started(reply: Reply) -> Session {
    match reply {
        Reply::Started(session) => session,
        reply => panic!("Expected its agent, got {reply:?}"),
    }
}

/// Ends the agent. The conversation stays, as one of Togle now.
#[track_caller]
fn stop(client: &mut Client, session: u64) {
    let keyboard = client.call(Action::Acquire { session }).unwrap();
    assert!(matches!(keyboard, Reply::Acquired { .. }), "{keyboard:?}");
    let stopped = client.call(Action::Stop { session }).unwrap();
    assert!(matches!(stopped, Reply::Ok), "{stopped:?}");
}

#[track_caller]
fn refuses(client: &mut Client, session: u64, why: &str) {
    let reply = client.call(Action::ResumeCli { session }).unwrap();
    assert!(
        matches!(&reply, Reply::Error(text) if text.contains(why)),
        "{reply:?}"
    );
}

/// Sends words to an agent that waits at its prompt. Returns whether Chat
/// sent them.
fn say(client: &mut Client, session: u64) -> bool {
    let shows = std::env::var_os("TOGLE_GHOSTTY_VT").is_some();
    if shows {
        until(
            || match client.call(Action::CodexChat { session }).unwrap() {
                Reply::Chat(chat) => chat.ready.then_some(()),
                reply => panic!("Expected the conversation, got {reply:?}"),
            },
        );
        let reply = client.call(Action::CodexSend {
            session,
            text: WORDS.into(),
            quote: None,
            draft_version: None,
        });
        let reply = reply.unwrap();
        assert!(!matches!(reply, Reply::Error(_)), "{reply:?}");
        return true;
    }
    // A host without a renderer cannot tell a prompt from another screen.
    let reply = client.call(Action::Acquire { session }).unwrap();
    let Reply::Acquired { next_input } = reply else {
        panic!("Expected the keyboard, got {reply:?}")
    };
    let reply = client.call(Action::Input {
        session,
        sequence: next_input,
        bytes: format!("{WORDS}\r").into(),
    });
    assert!(matches!(reply.unwrap(), Reply::Queued));
    false
}

#[test]
fn a_host_reads_and_continues_what_the_persons_own_agents_keep() -> anyhow::Result<()> {
    let computer = Computer::new()?;
    let before = computer.files();
    let (mut running, mut client) = computer.start();

    // The programs and the accounts, without being told where they are.
    let Reply::LocalSetup(setup) = client.call(Action::LocalSetup)? else {
        panic!("Expected the agents of this computer")
    };
    for agent in &setup.agents {
        let name = format!("{}{EXE_SUFFIX}", agent.provider.key());
        assert_eq!(agent.executable, Some(computer.path("bin").join(name)));
    }
    let mut accounts: Vec<_> = setup
        .profiles
        .iter()
        .map(|account| (account.provider.key().to_owned(), account.name.clone()))
        .collect();
    let made = computer.made["accounts"].as_array().unwrap();
    let mut expected: Vec<_> = made
        .iter()
        .map(|account| {
            let text = |name: &str| account[name].as_str().unwrap().to_owned();
            (text("provider"), text("name"))
        })
        .collect();
    expected.extend(OPTIONAL_PROGRAMS.map(|p| (p.key().to_owned(), "Default".to_owned())));
    accounts.sort();
    expected.sort();
    assert_eq!(accounts, expected);

    // The list has each conversation of a person, and none of a script, a
    // helper or a schedule.
    let rows = until(|| Some(list(&mut client)).filter(|rows| !rows.is_empty()));
    let told: Vec<_> = rows
        .iter()
        .map(|row| {
            let account = row.cli.as_ref().unwrap();
            assert!(row.ended && row.pid == 0 && row.agent_item());
            assert!(!row.working && row.waiting == 0);
            (
                row.label.clone().unwrap(),
                account.provider.key(),
                account.name.as_str(),
                row.folder.clone(),
                row.updated_at,
                row.can_resume,
                row.outside.unwrap(),
            )
        })
        .collect();
    let expected: Vec<_> = computer
        .sessions()
        .into_iter()
        .map(|made| {
            let text = |name: &str| made[name].as_str().unwrap();
            let open = made["key"] == "editor";
            (
                text("title").to_owned(),
                text("provider"),
                text("account"),
                path(&made["folder"]),
                made["updated_at"].as_u64().unwrap(),
                !open && made["folder_exists"] == true,
                if open {
                    Outside::Window
                } else {
                    Outside::Saved
                },
            )
        })
        .collect();
    assert_eq!(told, expected);

    // Each one reads to its start, and only its agent writes to it.
    for made in computer.sessions() {
        let session = row(&mut client, made).id;
        assert_eq!(texts(&mut client, session), strings(&made["texts"]));
    }
    assert_eq!(computer.changed(&before), Vec::<PathBuf>::new());

    // One that is open in an editor goes on here after the editor closed it.
    let editor = computer.session("editor");
    let open = row(&mut client, editor).id;
    refuses(&mut client, open, "open in another window");
    fs::remove_file(computer.path("editor"))?;
    let gone = row(&mut client, computer.session("gone")).id;
    refuses(&mut client, gone, "The folder of this conversation is gone");
    until(|| {
        let row = row(&mut client, editor);
        (row.can_resume && row.outside == Some(Outside::Saved)).then_some(())
    });
    assert_eq!(fs::read_dir(computer.path("notes"))?.count(), 1);

    // Continue starts the agent of the account in the folder of the project.
    let before = computer.files();
    let continued = ["garden", "long", "studio", "codex", "hermes"];
    for key in continued {
        let made = computer.session(key);
        let provider: Provider = serde_json::from_value(made["provider"].clone())?;
        let found = row(&mut client, made);
        let agent = started(client.call(Action::ResumeCli { session: found.id })?);
        assert_eq!((agent.id, &agent.folder), (found.id, &found.folder));
        let thread = made["thread"].as_str().unwrap();
        let args = match provider {
            Provider::Claude => format!("--resume {thread}"),
            Provider::Grok => format!("--resume {thread} --fullscreen"),
            Provider::Antigravity => format!("--conversation {thread}"),
            Provider::Codex => format!("--no-daemon resume {thread}"),
            Provider::Hermes => format!("--tui --resume {thread} --no-restore-cwd"),
        };
        computer.goes_on(&mut client, made, &agent, &args);

        let through_chat = say(&mut client, found.id);
        until(|| {
            let log = computer.told(agent.pid);
            // terminal-agent records its MCP child before the first input.
            // Accept a single valid PID there and still check every input.
            let input = match &log[3..] {
                [server, rest @ ..]
                    if matches!(provider, Provider::Claude | Provider::Codex)
                        && server
                            .strip_prefix("server ")
                            .is_some_and(|id| id.parse::<u32>().is_ok_and(|pid| pid > 0)) =>
                {
                    rest
                }
                rows => rows,
            };
            (input == [WORDS]).then_some(())
        });
        // The test agent cannot write the database of Hermes. Chat still
        // shows what it sent there.
        let mut expected = strings(&made["texts"]);
        if provider != Provider::Hermes {
            expected.extend([WORDS.into(), format!("CLI received {WORDS}")]);
        } else if through_chat {
            expected.push(WORDS.into());
        }
        reads(&mut client, found.id, &expected);
        stop(&mut client, found.id);
        until(|| {
            let row = row(&mut client, made);
            (row.ended && row.can_resume && row.outside.is_none()).then_some(())
        });
    }
    let mut records: Vec<_> = computer
        .changed(&before)
        .into_iter()
        .filter(|path| path.extension().is_some_and(|end| end == "jsonl"))
        .map(|path| path.file_stem().unwrap().to_str().unwrap().to_owned())
        .collect();
    let mut threads: Vec<_> = continued[..4]
        .iter()
        .map(|key| computer.session(key)["thread"].as_str().unwrap())
        .collect();
    threads.sort_unstable();
    records.sort_by_key(|name| name[name.len() - 36..].to_owned());
    assert_eq!(records.len(), threads.len(), "{records:?}");
    for (record, thread) in records.iter().zip(threads) {
        assert!(record.ends_with(thread), "{record} is not {thread}");
    }

    // The next start knows which ones went on here.
    assert!(matches!(client.call(Action::Shutdown)?, Reply::Ok));
    assert!(running.0.wait()?.success());
    drop(client);
    let (_running, mut client) = computer.start();
    until(|| (list(&mut client).len() == rows.len()).then_some(()));
    for made in computer.sessions() {
        let row = row(&mut client, made);
        let own = continued.iter().any(|key| made["key"] == *key);
        assert_eq!(row.outside.is_none(), own, "{}", made["title"]);
        assert!(row.ended && row.can_resume == (made["folder_exists"] == true));
    }
    let long = computer.session("long");
    let session = row(&mut client, long).id;
    let read = texts(&mut client, session);
    assert_eq!(read[..read.len() - 2], strings(&long["texts"]));
    Ok(())
}
