use super::*;
use togle_session::{AgentStarted, LocalSetup};

#[derive(Default)]
struct Fake {
    here: PathBuf,
    piped: Option<String>,
    replies: Vec<Result<Reply, Silent>>,
    asked: Vec<Action>,
    pauses: usize,
    out: String,
    err: String,
}

impl Io for Fake {
    fn here(&self) -> PathBuf {
        self.here.clone()
    }
    fn piped(&mut self) -> io::Result<Option<String>> {
        Ok(self.piped.take())
    }
    fn ask(&mut self, action: Action) -> Result<Reply, Silent> {
        self.asked.push(action);
        self.replies.remove(0)
    }
    fn out(&mut self, text: &str) {
        self.out.push_str(text);
    }
    fn err(&mut self, text: &str) {
        self.err.push_str(text);
    }
    fn pause(&mut self) -> bool {
        self.pauses += 1;
        self.pauses < 4
    }
}

fn words(line: &[&str]) -> Vec<String> {
    line.iter().map(|word| (*word).to_owned()).collect()
}

fn session(id: u64, more: serde_json::Value) -> Session {
    let mut row = serde_json::json!({
        "id": id, "pid": 1, "folder": "work/site",
        "cli": {"provider": "claude", "id": "one", "name": "Personal"}
    });
    for (key, value) in more.as_object().unwrap() {
        row[key] = value.clone();
    }
    serde_json::from_value(row).unwrap()
}

fn started(problem: Option<&str>) -> Reply {
    Reply::AgentStarted(Box::new(AgentStarted {
        session: session(4, serde_json::json!({})),
        title: "Fix the test".into(),
        task: None,
        problem: problem.map(str::to_owned),
    }))
}

fn setup(executable: Option<&str>) -> Reply {
    Reply::LocalSetup(
        serde_json::from_value::<LocalSetup>(serde_json::json!({
            "agents": [{"provider": "codex", "executable": executable}],
            "profiles": []
        }))
        .unwrap(),
    )
}

#[test]
fn a_command_line_names_the_agent_the_folder_and_the_task() {
    let here = std::path::absolute("work").unwrap();
    let wanted = |line: &[&str]| parse(&words(line), &here);
    assert_eq!(
        wanted(&["Fix", "the test"]).unwrap(),
        Run {
            agent: Provider::Claude,
            folder: here.clone(),
            title: None,
            words: "Fix the test".into(),
        }
    );
    let run = wanted(&[
        "Codex",
        "--folder",
        "site",
        "--title=Weekly report",
        "Sum up",
    ])
    .unwrap();
    assert_eq!(run.agent, Provider::Codex);
    assert_eq!(run.folder, here.join("site"));
    assert_eq!(run.title.as_deref(), Some("Weekly report"));
    assert_eq!(run.words, "Sum up");
    // Behind -- everything is the task.
    let run = wanted(&["hermes", "--", "codex", "--title"]).unwrap();
    assert_eq!(
        (run.agent, run.words.as_str()),
        (Provider::Hermes, "codex --title")
    );
    let run = wanted(&["--", "codex", "is slow"]).unwrap();
    assert_eq!(
        (run.agent, run.words.as_str()),
        (Provider::Claude, "codex is slow")
    );
    assert_eq!(
        wanted(&["--yolo"]).unwrap_err(),
        "Togle does not know --yolo."
    );
    for line in [&["--title"][..], &["--title="], &["--folder", ""]] {
        assert!(wanted(line).unwrap_err().ends_with(" needs a value."));
    }
}

#[test]
fn what_is_not_understood_ends_with_two_and_asks_nothing() {
    for (line, text) in [
        (&[][..], ""),
        (&["start"], "Togle does not know \"start\"."),
        (&["run", "--fast"], "Togle does not know --fast."),
        (&["run", "--title", "Report"], "Say what the task is."),
    ] {
        let mut io = Fake::default();
        assert_eq!(run(&words(line), &mut io), 2, "{line:?}");
        assert!(io.err.starts_with(text) && io.asked.is_empty());
        assert!((io.out + &io.err).contains("togle tasks\n"));
    }
    let mut io = Fake::default();
    assert_eq!(run(&words(&["--help"]), &mut io), 0);
    assert_eq!(io.out, USAGE);
    // An empty pipe is a script that went wrong, not a person at the keys.
    let mut io = Fake {
        piped: Some(" \r\n".into()),
        ..Fake::default()
    };
    assert_eq!(run(&words(&["run"]), &mut io), 2);
    assert!(io.asked.is_empty());
}

#[test]
fn typed_or_piped_words_start_one_agent() {
    let here = std::path::absolute("work").unwrap();
    for (line, piped, text) in [
        (&["run", "codex", "Fix it"][..], None, "Fix it"),
        // Typed words win. The pipe stays unread.
        (&["run", "codex", "Fix it"], Some("Other"), "Fix it"),
        (
            &["run", "codex", "--folder", "."],
            Some("\r\nFix\r\n\tit\r\n"),
            "Fix\n    it",
        ),
    ] {
        let mut io = Fake {
            here: here.clone(),
            piped: piped.map(str::to_owned),
            replies: vec![Ok(started(None))],
            ..Fake::default()
        };
        assert_eq!(run(&words(line), &mut io), 0, "{}", io.err);
        let [Action::StartAgentTask { start }] = &io.asked[..] else {
            panic!("{:?}", io.asked)
        };
        assert_eq!(
            (start.provider, start.text.as_str()),
            (Provider::Codex, text)
        );
        assert_eq!(start.folder, here);
        assert!(
            io.out
                .starts_with("Started in Togle: Fix the test (Codex, ")
        );
        assert!(io.err.is_empty());
    }
}

#[test]
fn a_script_sees_why_a_task_did_not_start() {
    for (reply, text) in [
        (Err(Silent::NotRunning), "Togle is not running"),
        (Err(Silent::Lost), "Togle did not answer. Look in Sessions"),
        (Err(Silent::Old), "This Togle is older than the command."),
        (
            Ok(Reply::Error("That folder is not there.".into())),
            "That folder is not there.\n",
        ),
        (
            Ok(started(Some("The queue is full."))),
            "Claude Code is open in Togle, but",
        ),
    ] {
        let mut io = Fake {
            replies: vec![reply],
            ..Fake::default()
        };
        assert_eq!(run(&words(&["run", "Fix it"]), &mut io), 1);
        assert!(io.err.starts_with(text), "{}", io.err);
        assert!(io.out.is_empty() && io.asked.len() == 1);
    }
}

#[test]
fn without_words_the_open_window_shows_its_task_box() {
    let folder = tempfile::tempdir().unwrap();
    let asked = |open, waits| Ok(Reply::WindowAsked { open, waits });
    let look = |replies| {
        let mut io = Fake {
            here: folder.path().into(),
            replies,
            ..Fake::default()
        };
        let code = run(&words(&["run", "codex"]), &mut io);
        (code, io)
    };
    let (code, io) = look(vec![
        Ok(setup(Some("codex"))),
        asked(true, true),
        asked(true, true),
        asked(true, false),
    ]);
    assert_eq!(code, 0, "{}", io.err);
    assert!(
        io.out
            .starts_with("Togle's task box is open, with Codex in ")
    );
    assert!(matches!(
        &io.asked[1],
        Action::AskWindow {
            request: Some(WindowRequest::TaskBox {
                provider: Provider::Codex,
                ..
            }),
            ..
        }
    ));

    let (code, io) = look(vec![Ok(setup(None))]);
    assert_eq!(
        (code, io.err.as_str()),
        (1, "Codex is not installed on this computer.\n")
    );
    let (code, io) = look(vec![Ok(setup(Some("codex"))), asked(false, false)]);
    assert!(code == 1 && io.err.starts_with("Togle has no open window here"));
    // The window hangs, or it closes before it looks.
    let hangs = (0..5).map(|_| asked(true, true));
    for replies in [
        hangs.collect::<Vec<_>>(),
        vec![asked(true, true), asked(false, false)],
    ] {
        let (code, io) = look([vec![Ok(setup(Some("codex")))], replies].concat_replies());
        assert!(code == 1 && io.err.starts_with("Togle did not open its task box."));
        assert!(io.out.is_empty());
    }
}

trait Concat {
    fn concat_replies(self) -> Vec<Result<Reply, Silent>>;
}

impl Concat for [Vec<Result<Reply, Silent>>; 2] {
    fn concat_replies(self) -> Vec<Result<Reply, Silent>> {
        self.into_iter().flatten().collect()
    }
}

#[test]
fn the_list_puts_what_waits_for_a_person_first() {
    let mut groups = AgentGroups::default();
    groups.titles.insert(2, "Review\nthe plan".into());
    let rows = vec![
        session(
            1,
            serde_json::json!({"working": true, "updated_at": 9, "label": "Claude Code · Personal"}),
        ),
        session(2, serde_json::json!({"waiting": 1, "updated_at": 3})),
        session(
            3,
            serde_json::json!({"ended": true, "updated_at": 5,
            "cli": {"provider": "hermes", "id": "one", "name": "Personal"}}),
        ),
        // A shell beside an agent is not a task.
        session(4, serde_json::json!({"parent": 1, "cli": null})),
    ];
    let mut io = Fake {
        replies: vec![Ok(Reply::Sessions(rows)), Ok(Reply::AgentGroups(groups))],
        ..Fake::default()
    };
    assert_eq!(run(&words(&["tasks"]), &mut io), 0);
    assert_eq!(
        io.out,
        "waiting    Claude Code  Review the plan  (site)\n\
         working    Claude Code  Claude Code · Personal  (site)\n\
         stopped    Hermes       Hermes  (site)\n"
    );
    let mut io = Fake {
        replies: vec![Ok(Reply::Sessions(Vec::new()))],
        ..Fake::default()
    };
    assert_eq!(run(&words(&["tasks"]), &mut io), 0);
    assert_eq!(io.out, "No tasks.\n");
    let mut io = Fake {
        replies: vec![Err(Silent::NotRunning)],
        ..Fake::default()
    };
    assert_eq!(run(&words(&["tasks"]), &mut io), 1);
    assert_eq!(io.err, NOT_RUNNING);
}

#[cfg(windows)]
#[test]
fn the_command_file_takes_the_persons_folder_from_windows() {
    let variable =
        |name: &str| (name == "LOCALAPPDATA").then(|| r"C:\Users\Zoë\AppData\Local".to_owned());
    let (name, text) = script(
        r"C:\Users\Zoë\AppData\Local\togle\100%\togle-native-host.exe",
        "togle-native-dev-S-1",
        variable,
    );
    assert_eq!(name, "togle.cmd");
    assert_eq!(
        text.unwrap(),
        "@\"%LOCALAPPDATA%\\togle\\100%%\\togle-native-host.exe\" \"togle-native-dev-S-1\" togle %*\r\n"
    );
    assert!(script(r"D:\Büro\host.exe", "pipe", variable).1.is_none());
}

#[cfg(unix)]
#[test]
fn the_command_file_quotes_its_paths() {
    let (name, text) = script("/home/o'neil/host", "/run/togle/host.sock", |_| None);
    assert_eq!(name, "togle");
    assert_eq!(
        text.unwrap(),
        "#!/bin/sh\nexec '/home/o'\\''neil/host' '/run/togle/host.sock' togle \"$@\"\n"
    );
}
