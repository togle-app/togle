use super::*;
use AgentStatus::*;
use togle_session::Cell;

/// Run only inside a private test folder. No real CLI or credentials needed.
#[test]
fn pty_fixture() {
    use std::io::{self, Write};
    let Ok(mode) = std::fs::read_to_string("togle-status-pty-fixture") else {
        return;
    };
    for (state, editor) in [
        ("blocked", "Enter to confirm"),
        ("working", "Esc to cancel"),
        ("done", "> Ask anything"),
        ("error", "API Error: unavailable"),
    ] {
        print!("\x1b[2J\x1b[H");
        if mode == "report" {
            print!("\x1b]7501;state={state}:app=agy\x07");
        }
        print!("{editor}");
        io::stdout().flush().unwrap();
        let mut line = String::new();
        io::stdin().read_line(&mut line).unwrap();
    }
}

#[test]
fn terminal_agent_turns_are_independent_of_process_lifetime() {
    // ConPTY versions which strip OSC need the visible screen adapter.
    if cfg!(windows) && std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
        return;
    }
    run_fixture("report");
    if std::env::var_os("TOGLE_GHOSTTY_VT").is_some() {
        run_fixture("screen");
    }
}

fn run_fixture(mode: &str) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("togle-status-pty-fixture"), mode).unwrap();
    let process = Process::spawn_program(
        1,
        std::env::current_exe().unwrap(),
        [
            "--exact",
            "process::status::tests::pty_fixture",
            "--nocapture",
        ]
        .map(String::from)
        .into(),
        folder.path().into(),
        "agy",
        false,
    )
    .unwrap();
    for expected in [Waiting, Working, Ready, Failed, Stopped] {
        let start = Instant::now();
        loop {
            let actual = process.program_status();
            if actual == expected {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "{mode} expected {expected:?}, got {actual:?}"
            );
            std::thread::sleep(Duration::from_millis(15));
        }
        if expected != Stopped {
            process.send(b"\r".to_vec()).unwrap();
        }
    }
    let reported = process
        .transcript
        .lock()
        .unwrap()
        .monitor
        .as_ref()
        .unwrap()
        .structured;
    if cfg!(unix) || mode == "screen" {
        assert_eq!(reported, mode == "report");
    }
    println!("PTY fixture {mode} delivered structured agent reports: {reported}");
}

fn frame(rows: &[&str], cursor_row: Option<u16>) -> Frame {
    let cells = |line: &&str| {
        line.chars()
            .map(|c| Cell {
                text: c.into(),
                style: Default::default(),
                foreground: Default::default(),
                background: Default::default(),
                selected: false,
            })
            .collect()
    };
    Frame {
        rows: rows.iter().map(cells).collect(),
        cursor: cursor_row.map(|row| (2, row)),
        background: Default::default(),
    }
}

fn sent(agent: &mut Monitor, bytes: &[u8]) {
    if let Some(turn) = agent.after_keys(bytes) {
        agent.turn = turn;
    }
}

fn screen(monitor: &mut Monitor, rows: &[&str], cursor: Option<u16>) -> AgentStatus {
    monitor.apply(monitor.adapter.inspect(&frame(rows, cursor)));
    monitor.turn.status
}

#[test]
fn update_close_requires_the_same_prompt_and_no_pending_terminal_input() {
    let mut output = Transcript::default();
    output.append(b"prompt");
    let prompt = Some(output.revision);
    assert!(output.idle_for_update(prompt, true));
    output.append(b"new output");
    assert!(!output.idle_for_update(prompt, true));
    assert!(output.idle_for_update(None, false));
    output.pending_input = true;
    assert!(!output.idle_for_update(None, false));
    output.pending_input = false;
    output.manual_edit = true;
    assert!(!output.idle_for_update(None, false));
}

#[test]
fn update_close_protects_terminal_only_agents_and_partial_pastes() {
    let mut output = Transcript {
        monitor: Some(Monitor::new("custom", false)),
        ..Transcript::default()
    };
    for status in [
        Idle, Ready, Working, Waiting, Watching, Failed, Stopped, Offline,
    ] {
        output.monitor.as_mut().unwrap().turn.status = status;
        assert_eq!(
            output.idle_for_update(None, true),
            matches!(status, Idle | Ready)
        );
    }
    output.monitor.as_mut().unwrap().turn.status = Idle;
    for keys in [b"\x1b[200~".as_slice(), b"unfinished", b"\x1b[201~"] {
        sent(output.monitor.as_mut().unwrap(), keys);
        assert!(!output.idle_for_update(None, true));
    }
    sent(output.monitor.as_mut().unwrap(), b"\x15");
    assert!(output.idle_for_update(None, true));
    assert!(output.idle_for_update(None, false));
    sent(output.monitor.as_mut().unwrap(), b"Run a task\r");
    assert!(!output.idle_for_update(None, true));
}

#[test]
fn update_close_requires_positive_evidence_even_when_the_status_stays_idle() {
    let mut output = Transcript {
        monitor: Some(Monitor::new("gemini", false)),
        ..Transcript::default()
    };
    let now = Instant::now();
    output.append(b"editor");
    assert!(!output.idle_for_update(None, false));
    let (first, _) = output.probe(now).unwrap();
    output.sample(first, Some(Evidence::Prompt(None)));
    assert!(output.idle_for_update(None, true));

    output.append(b"unrecognized dialog");
    let (next, _) = output.probe(now + Duration::from_millis(200)).unwrap();
    // A foreground inspection releases the transcript lock before sampling.
    assert!(!output.idle_for_update(None, true));
    output.sample(next, Some(Evidence::Unknown));
    let turn = output.monitor.as_ref().unwrap().turn;
    assert_eq!(turn.status, Idle);
    assert_eq!(turn.last, Evidence::Prompt(None));
    assert!(!output.idle_for_update(None, true));

    output.append(b"editor again");
    let (last, _) = output.probe(now + Duration::from_millis(400)).unwrap();
    output.sample(last, None);
    assert!(!output.idle_for_update(None, true));
    let (retry, _) = output.probe(now + Duration::from_millis(600)).unwrap();
    output.sample(retry, Some(Evidence::Prompt(None)));
    assert!(output.idle_for_update(None, true));
}

#[test]
fn update_close_waits_for_current_screen_evidence_or_an_idle_report() {
    let mut output = Transcript {
        monitor: Some(Monitor::new("agy", false)),
        ..Transcript::default()
    };
    output.append(b"editor");
    assert!(!output.idle_for_update(None, true));
    let (revision, _) = output.probe(Instant::now()).unwrap();
    output.sample(revision, Some(Evidence::Prompt(None)));
    assert!(output.idle_for_update(None, true));
    output.append(b"new screen");
    assert!(!output.idle_for_update(None, true));
    output.append(b"\x1b]7501;state=blocked\x07");
    assert!(!output.idle_for_update(None, true));
    output.append(b"\x1b]7501;state=done\x07");
    assert!(output.idle_for_update(None, true));
    output.manual_edit = true;
    assert!(!output.idle_for_update(None, true));
}

#[test]
fn update_close_waits_for_a_fresh_structured_report_after_submit() {
    for (keys, report, expected) in [
        (b"new task\r".as_slice(), "done", Ready),
        (b"\n".as_slice(), "idle", Idle),
    ] {
        let mut output = Transcript {
            monitor: Some(Monitor::new("agy", false)),
            ..Transcript::default()
        };
        output.append(b"\x1b]7501;state=done\x07");
        // A rejected write leaves the confirmed idle state intact.
        let _ = output.monitor.as_ref().unwrap().after_keys(keys);
        assert!(output.idle_for_update(None, true));
        sent(output.monitor.as_mut().unwrap(), keys);
        output.pending_input = true;
        output.append(b"echo and redraw");
        assert!(!output.idle_for_update(None, true));
        let turn = output.monitor.as_ref().unwrap().turn;
        assert_eq!(turn.display(Instant::now()), Ready);
        output.append(b"\x1b]7501;state=done:id=helper\x07");
        assert!(!output.idle_for_update(None, true));
        output.append(format!("\x1b]7501;state={report}\x07").as_bytes());
        assert!(output.idle_for_update(None, true));
        assert_eq!(output.monitor.as_ref().unwrap().turn.status, expected);
    }
}

#[test]
fn only_antigravity_requests_brief_structured_reporting() {
    let name = "AGY_CLI_OSC7501";
    let detail = "AGY_CLI_OSC7501_MESSAGES";
    for (program, mode, expected) in [
        ("agy", None, Some("on")),
        ("agy", Some("auto"), Some("on")),
        ("agy", Some("off"), Some("off")),
        ("opencode", None, None),
        ("other", Some("auto"), Some("auto")),
    ] {
        let mut command = CommandBuilder::new(program);
        command.env_clear();
        if let Some(mode) = mode {
            command.env(name, mode);
        }
        Monitor::new(program, false).environment(&mut command);
        assert_eq!(command.get_env(name).and_then(|v| v.to_str()), expected);
        assert_eq!(
            command.get_env(detail).and_then(|v| v.to_str()),
            (program == "agy").then_some("brief")
        );
    }
}

#[test]
fn reports_beat_text_echoes_and_partial_reports() {
    let mut agent = Monitor::new("agy", false);
    agent.observe(b"\x1b]7501;state=working:app=agy\x07");
    assert_eq!(agent.turn.status, Working);
    agent.observe(b"\x1b]7501;state=blocked:kind=permission\x1b");
    assert_eq!(agent.turn.status, Working);
    agent.observe(b"\\");
    assert_eq!(agent.turn.status, Waiting);
    sent(&mut agent, b"\r");
    agent.observe(b"working\x1b]7501;state=done:id=helper\x07");
    assert_eq!(screen(&mut agent, &[">"], Some(0)), Waiting);
    agent.observe(b"\x1b]7501;state=working\x07\x1b]7501;state=done\x07");
    assert_eq!(screen(&mut agent, &["esc to interrupt"], None), Ready);
    agent.observe(b"\x1b]7501;state=error\x07");
    assert_eq!(screen(&mut agent, &["enter to confirm"], None), Failed);
    agent.observe(b"\x1b]7501;state=clear\x07");
    assert_eq!(agent.turn.status, Idle);
}

#[test]
fn each_terminal_editor_returns_from_an_active_turn() {
    for (exe, line) in [
        ("gemini", "│ > Type your message or @path/to/file │"),
        ("qwen", "│ > Type your message │"),
        ("agy", "❯ Ask anything"),
        ("opencode", "┃ Ask anything..."),
        ("copilot", "❯ Ask Copilot"),
        ("cursor-agent", "Add a follow-up"),
        ("goose", ">"),
        ("aider", "architect>"),
        ("grok", "›"),
    ] {
        let mut agent = Monitor::new(exe, false);
        assert_eq!(screen(&mut agent, &[line], Some(0)), Idle, "{exe}");
        assert_eq!(
            screen(
                &mut agent,
                &["⠇ Looking up files (esc to cancel, 15s)", "╭──╮", line, ""],
                Some(2)
            ),
            Working,
            "{exe}"
        );
        assert_eq!(
            screen(
                &mut agent,
                &["Allow execution?", "Enter to confirm · Esc to cancel"],
                None
            ),
            Waiting,
            "{exe}"
        );
        sent(&mut agent, b"\r");
        assert_eq!(agent.turn.status, Working, "{exe}");
        assert_eq!(
            screen(&mut agent, &["Finished.", line, ""], Some(1)),
            Ready,
            "{exe}"
        );
        assert_eq!(screen(&mut agent, &[line], Some(0)), Ready, "{exe}");
    }
}

#[test]
fn gemini_and_qwen_permissions_are_classified_from_active_options() {
    for exe in ["gemini", "qwen"] {
        let mut agent = Monitor::new(exe, true);
        let menu = [
            "│ Allow execution of: 'git'?",
            "│ ○ 1. Yes, allow once",
            "│ ● 2. Yes, allow always",
            "│ ○ 3. No, suggest changes",
            "╰────────╯",
            "workspace · model",
        ];
        assert_eq!(screen(&mut agent, &menu, None), Waiting);
        sent(&mut agent, b"\r");
        assert_eq!(screen(&mut agent, &["Yes, allow once"], None), Working);
        assert_eq!(
            screen(&mut agent, &["> explain the options (y/n)"], Some(0)),
            Working
        );
    }
}

#[test]
fn terminal_question_interrupts_and_failed_turns_do_not_announce_completion() {
    let mut agent = Monitor::new("aider", true);
    assert_eq!(
        screen(&mut agent, &["Add file? (Y)es/(N)o [Yes]:"], Some(0)),
        Waiting
    );
    assert_eq!(screen(&mut agent, &[">"], Some(0)), Idle);
    sent(&mut agent, b"hello\r");
    assert_eq!(agent.turn.status, Working);
    sent(&mut agent, b"\x03");
    assert_eq!(screen(&mut agent, &[">"], Some(0)), Idle);
    sent(&mut agent, b"another\r");
    assert_eq!(
        screen(&mut agent, &["API Error: unavailable", ">"], Some(1)),
        Failed
    );
    assert_eq!(screen(&mut agent, &[">"], Some(0)), Failed);
    sent(&mut agent, b"retry\r");
    assert_eq!(
        screen(&mut agent, &["Request cancelled", ">"], Some(1)),
        Idle
    );
    assert_eq!(screen(&mut agent, &["Enter to select"], None), Waiting);
    sent(&mut agent, b"\r");
    assert_eq!(screen(&mut agent, &[">"], Some(0)), Idle);
}

#[test]
fn typing_focus_and_mouse_do_not_start_a_turn() {
    let mut agent = Monitor::new("opencode", false);
    for bytes in [
        b"\r".as_slice(),
        b"\x1b[<0;3;5M",
        b"\x1b[<0;3;5m",
        b"\x1b[A",
        b"\x1b[I",
        b"draft",
        b"\x15",
        b"\r",
    ] {
        sent(&mut agent, bytes);
        assert_eq!(agent.turn.status, Idle);
    }
    sent(&mut agent, b"\x1b[200~two\nlines\x1b[201~");
    assert_eq!(agent.turn.status, Idle);
    sent(&mut agent, b"\r");
    assert_eq!(agent.turn.status, Working);
    sent(&mut agent, b"\x1b");
    assert_eq!(agent.turn.status, Idle);
}

#[test]
fn prompt_redraw_on_submission_cannot_flash_ready_before_the_spinner() {
    let mut agent = Monitor::new("opencode", false);
    sent(&mut agent, b"hello\r");
    let submitted = agent.turn.submitted.unwrap();
    screen(&mut agent, &["Ask anything"], None);
    assert_eq!(agent.turn.display(submitted), Working);
    assert_eq!(
        agent.turn.display(submitted + Duration::from_millis(300)),
        Working
    );
    assert_eq!(agent.turn.display(submitted + Duration::from_secs(2)), Idle);
    assert_eq!(
        screen(
            &mut agent,
            &["esc interrupt  tab agent  ctrl+p commands"],
            None
        ),
        Working
    );
    screen(&mut agent, &["Ask anything"], None);
    assert_eq!(agent.turn.display(submitted), Ready);
    sent(&mut agent, b"again\r");
    agent.observe(b"\x1b]7501;state=done\x07");
    assert_eq!(agent.turn.display(submitted), Ready);
}

#[test]
fn unchanged_editor_or_echo_cannot_finish_a_second_turn() {
    for (exe, editor) in [
        ("agy", "❯ Ask anything"),
        ("gemini", "│ > Type your message │"),
        ("qwen", "│ > Type your message │"),
        ("opencode", "┃ Ask anything"),
        ("copilot", "❯ Ask Copilot"),
        ("cursor-agent", "Add a follow-up"),
        ("goose", ">"),
        ("aider", "architect>"),
        ("grok", "›"),
    ] {
        let mut agent = Monitor::new(exe, false);
        let result = ["First answer.", editor];
        screen(&mut agent, &["⠹ Thinking…", editor], Some(1));
        assert_eq!(screen(&mut agent, &result, Some(1)), Ready, "{exe}");
        sent(&mut agent, b"another\r");
        let submitted = agent.turn.submitted.unwrap();
        assert_eq!(screen(&mut agent, &result, Some(1)), Working, "{exe}");
        assert_eq!(
            agent.turn.display(submitted + Duration::from_secs(10)),
            Idle
        );
        assert_eq!(screen(&mut agent, &["> another", editor], Some(1)), Working);
        assert_eq!(
            agent.turn.display(submitted + Duration::from_secs(10)),
            Idle
        );
        assert_eq!(screen(&mut agent, &result, Some(1)), Working);
        assert_eq!(
            screen(&mut agent, &["workspace · 91%", editor], Some(1)),
            Working
        );
        // A fast response can arrive entirely between two status reads.
        assert_eq!(
            screen(&mut agent, &["Second answer.", editor], Some(1)),
            Ready
        );
        sent(&mut agent, b"third\r");
        assert_eq!(
            screen(&mut agent, &["⠹ Thinking…", editor], Some(1)),
            Working
        );
        assert_eq!(
            agent.turn.display(submitted + Duration::from_secs(3600)),
            Working
        );
        assert_eq!(
            screen(
                &mut agent,
                &["✖ Request failed: unavailable", editor],
                Some(1)
            ),
            Failed
        );
        sent(&mut agent, b"retry\r");
        assert_eq!(screen(&mut agent, &[editor], Some(0)), Working);
        assert_eq!(
            screen(
                &mut agent,
                &["✖ Request failed: unavailable", editor],
                Some(1)
            ),
            Working
        );
        assert_eq!(
            screen(&mut agent, &["✖ Request failed: offline", editor], Some(1)),
            Failed
        );
    }
}

#[test]
fn live_spinner_wins_over_a_draft_without_resurrecting_stale_controls() {
    let mut agent = Monitor::new("gemini", false);
    for old in [
        "Esc to cancel",
        "○ 1. Yes, allow once",
        "Enter to confirm",
        "⠏ Working…",
        "API Error: previously unavailable",
        "Interrupted",
    ] {
        assert_eq!(
            screen(&mut agent, &[old, "normal output"], None),
            Idle,
            "{old}"
        );
    }
    for quote in [
        "> Esc to cancel",
        "> Ask for permission (y/n)",
        "The shortcut (esc to cancel)",
    ] {
        assert_eq!(screen(&mut agent, &[quote], Some(0)), Idle);
    }
    assert_eq!(screen(&mut agent, &["> ⠇ Thinking…"], Some(0)), Working);
    sent(&mut agent, b"draft");
    assert_eq!(
        screen(
            &mut agent,
            &["⠏ Working…", "│ > draft │", "model name"],
            Some(1)
        ),
        Working
    );
    assert_eq!(
        screen(
            &mut agent,
            &["■ API Error: request failed", "│ > draft │", "model name"],
            Some(1)
        ),
        Failed
    );
    assert_eq!(screen(&mut agent, &["> draft"], Some(0)), Failed);
    sent(&mut agent, b"\r");
    assert_eq!(
        screen(
            &mut agent,
            &["⠏ Working…", "│ > Type your message │"],
            Some(1)
        ),
        Working
    );
    sent(&mut agent, b"\x03");
    assert_eq!(
        screen(
            &mut agent,
            &["⠏ Working…", "│ > Type your message │"],
            Some(1)
        ),
        Idle
    );
    assert_eq!(
        screen(
            &mut agent,
            &["Operation canceled", "│ > Type your message │"],
            Some(1)
        ),
        Idle
    );
}

#[test]
fn antigravity_pending_diffs_share_a_cancel_hint_with_live_work() {
    let mut agent = Monitor::new("agy", true);
    let footer = "esc to cancel       Gemini · medium";
    assert_eq!(screen(&mut agent, &[footer], None), Working);
    let diff = [
        "> 1. Yes, accept this change",
        "  2. No, reject this change",
        "↑/↓ Navigate · tab Amend · f full diff",
        footer,
    ];
    assert_eq!(screen(&mut agent, &diff, None), Waiting);
    sent(&mut agent, b"\x1b");
    assert_eq!(screen(&mut agent, &diff, None), Waiting);
    let create = ["  1. Yes, allow creation", "> 2. No, deny creation", footer];
    assert_eq!(screen(&mut agent, &create, None), Waiting);
    sent(&mut agent, b"1");
    assert_eq!(screen(&mut agent, &[footer], None), Working);
    let idle = [
        "File created.",
        "> Auto mode: … (shift+tab to cycle)",
        "? for shortcuts     auto",
    ];
    assert_eq!(screen(&mut agent, &idle, Some(1)), Ready);
    sent(&mut agent, b"\r");
    assert_eq!(agent.turn.status, Ready);
    sent(&mut agent, b"second\r");
    assert_eq!(screen(&mut agent, &[footer], None), Working);
    let hidden = ["Second answer", ">", "? for shortcuts    accept-edits"];
    assert_eq!(screen(&mut agent, &hidden, None), Ready);
}

#[test]
fn old_menu_rerenders_and_quiet_reports_do_not_complete_work() {
    let mut agent = Monitor::new("agy", true);
    let menu = ["Run this tool?", "Enter to confirm · Esc to cancel"];
    assert_eq!(screen(&mut agent, &menu, None), Waiting);
    sent(&mut agent, b"\r");
    let submitted = agent.turn.submitted.unwrap();
    assert_eq!(screen(&mut agent, &menu, None), Working);
    assert_eq!(
        agent.turn.display(submitted + Duration::from_secs(2)),
        Waiting
    );
    agent.observe(b"\x1b]7501;state=working\x07");
    assert_eq!(
        agent.turn.display(submitted + Duration::from_secs(3600)),
        Working
    );
    assert_eq!(
        screen(
            &mut agent,
            &["Previous response", "❯ Ask anything"],
            Some(1)
        ),
        Working
    );
}

#[test]
fn bracketed_paste_line_breaks_and_combined_keys_keep_the_turn_intact() {
    let mut agent = Monitor::new("agy", false);
    sent(&mut agent, "雪\x7f\r".as_bytes());
    assert_eq!(agent.turn.status, Idle);
    for bytes in [
        b"\x1b[200~x".as_slice(),
        b"line\n",
        b"new line\r",
        b"\x1b[201~",
    ] {
        sent(&mut agent, bytes);
        assert_eq!(agent.turn.status, Idle);
    }
    // Simulate a full queue. A rejected write cannot change the status.
    let _ = agent.after_keys(b"\r");
    assert_eq!(agent.turn.status, Idle);
    sent(&mut agent, b"\x1b[<0;8;2M\x1b[<0;8;2m\r");
    assert_eq!(agent.turn.status, Working);
    sent(&mut agent, b"\x03");
    sent(&mut agent, b"\x1b[200~task\x1b[201~\r");
    assert_eq!(agent.turn.status, Working);
}

#[test]
fn previous_questions_and_quoted_commands_are_not_current_actions() {
    let mut agent = Monitor::new("gemini", false);
    let rows = [
        "Enter to select",
        "ESC to cancel",
        "The work is done.",
        "│ > Type your message │",
    ];
    assert_eq!(screen(&mut agent, &rows, Some(3)), Idle);
    assert_eq!(screen(&mut agent, &["> esc to interrupt"], Some(0)), Idle);
    assert_eq!(
        screen(&mut agent, &["Use esc to cancel or continue."], None),
        Idle
    );
    assert_eq!(
        screen(
            &mut agent,
            &["Tell me about waiting, permission required and error."],
            None
        ),
        Idle
    );
    let mut custom = Monitor::new("unknown-agent", false);
    assert_eq!(screen(&mut custom, &["esc to cancel"], None), Idle);
    custom.observe(b"\x1b]7501;state=blocked\x07");
    assert_eq!(custom.turn.status, Waiting);
}

#[test]
fn only_current_live_frames_can_change_status_and_unchanged_frames_are_skipped() {
    let mut output = Transcript {
        monitor: Some(Monitor::new("agy", false)),
        ..Default::default()
    };
    let now = Instant::now();
    let time = |millis| now + Duration::from_millis(millis);
    assert!(output.probe(now).is_none());
    output.append(b"editor");
    let (first, _) = output.probe(now).unwrap();
    assert!(output.probe(time(1)).is_none());
    output.append(b"new");
    output.sample(first, Some(Evidence::Working));
    assert_eq!(output.monitor.as_ref().unwrap().turn.status, Idle);
    assert!(output.probe(time(199)).is_none());
    let (second, _) = output.probe(time(200)).unwrap();
    output.pending_input = true;
    assert!(output.probe(time(400)).is_none());
    output.sample(second, Some(Evidence::Question(1)));
    assert_eq!(output.monitor.as_ref().unwrap().turn.status, Idle);
    output.append(b"query");
    let (last, _) = output.probe(time(400)).unwrap();
    output.sample(last, None);
    assert!(output.probe(time(599)).is_none());
    assert_eq!(output.probe(time(600)).unwrap().0, last);
    output.sample(last, Some(Evidence::Question(1)));
    assert_eq!(output.monitor.as_ref().unwrap().turn.status, Waiting);
    assert!(output.probe(time(1200)).is_none());
    output.append(b"\x1b]7501;state=done\x07");
    assert!(output.probe(time(1201)).is_none());
    assert_eq!(output.monitor.as_ref().unwrap().turn.status, Ready);
}

#[test]
fn a_status_request_returns_before_the_renderer_and_publishes_without_another_poll() {
    let screen = Arc::new(Mutex::new(frame(&["Enter to confirm"], None)));
    let renderer = Renderer::drawn(screen.clone());
    let transcript = Arc::new(Mutex::new(Transcript {
        monitor: Some(Monitor::new("agy", false)),
        ..Transcript::default()
    }));
    let held = screen.lock().unwrap();
    let now = Instant::now();
    {
        let mut output = transcript.lock().unwrap();
        output.append(b"menu");
        output.inspect_later(&transcript, &renderer, now);
        let monitor = output.monitor.as_ref().unwrap();
        assert!(monitor.pending.is_some());
        assert_eq!(monitor.turn.status, Idle);
        assert!(output.probe(now + Duration::from_secs(1)).is_none());
    }
    drop(held);
    // The next snapshot is a barrier on this renderer's FIFO.
    renderer.snapshot(None, 0).unwrap();
    let output = transcript.lock().unwrap();
    let monitor = output.monitor.as_ref().unwrap();
    assert!(monitor.pending.is_none());
    assert_eq!(monitor.turn.status, Waiting);
}

/// The program draws for another device, and just then its work ends.
#[test]
fn an_agent_that_is_done_during_a_turn_is_heard() {
    let transcript = Mutex::new(Transcript {
        monitor: Some(Monitor::new("agy", false)),
        ..Transcript::default()
    });
    let input = Mutex::new(crate::renderer::TurnInput::new());
    let says = |words: &str| Transcript::output(&transcript, Some(&input), words.as_bytes(), None);
    let state = || {
        let output = transcript.lock().unwrap();
        let reported = output.osc_signal.unwrap().0.status;
        (output.monitor.as_ref().unwrap().turn.status, reported)
    };
    says("\x1b]7501;state=working\x07");
    assert_eq!(state(), (Working, Working));
    let revision = transcript.lock().unwrap().revision;
    (input
        .lock()
        .unwrap()
        .try_begin_turn(Instant::now(), Duration::ZERO))
    .unwrap();
    // The words can come in two parts.
    says("for the phone\x1b]7501;st");
    says("ate=done\x07");
    assert_eq!(state(), (Ready, Ready));
    let output = transcript.lock().unwrap();
    assert_eq!(output.revision, revision);
    assert!(!output.bytes.iter().any(|byte| *byte == b'p'));
}

#[test]
fn a_busy_transcript_never_blocks_the_renderer_or_accepts_stale_evidence() {
    for change in ["none", "redraw", "typing", "exit", "report"] {
        let screen = Arc::new(Mutex::new(frame(&["Enter to confirm"], None)));
        let renderer = Renderer::drawn(screen.clone());
        let transcript = Arc::new(Mutex::new(Transcript {
            monitor: Some(Monitor::new("agy", false)),
            ..Transcript::default()
        }));
        let held = screen.lock().unwrap();
        let mut output = transcript.lock().unwrap();
        output.append(b"menu");
        let now = Instant::now();
        output.inspect_later(&transcript, &renderer, now);
        match change {
            "redraw" => output.append(b"another frame"),
            "typing" => output.pending_input = true,
            "exit" => output.exit_code = Some(0),
            "report" => output.append(b"\x1b]7501;state=done\x07"),
            _ => {}
        }
        drop(held);
        // Keep the transcript locked until the renderer has handled both
        // requests. A blocking callback would deadlock with a full queue.
        renderer.snapshot(None, 0).unwrap();
        output.inspect_later(&transcript, &renderer, now);
        let monitor = output.monitor.as_ref().unwrap();
        assert!(monitor.pending.is_none());
        let expected = match change {
            "none" => Waiting,
            "report" => Ready,
            _ => Idle,
        };
        assert_eq!(monitor.turn.status, expected, "{change}");
    }
}

#[test]
fn waiting_for_renderer_space_does_not_hold_keyboard_admission() {
    let (_stage, port, typed) = super::super::Stage::new(frame(&[">"], Some(0)));
    let renderer = port.renderer.as_ref().unwrap();
    let (started, running) = mpsc::channel();
    let (release, held) = mpsc::channel();
    renderer.inspect(move |_| {
        started.send(()).unwrap();
        let _ = held.recv_timeout(Duration::from_secs(5));
    });
    running.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!((0..200).any(|_| renderer.try_fill_queue_for_test()));
    let owner = port.transcript.clone();
    let blocked = renderer.clone();
    let writer = std::thread::spawn(move || {
        Transcript::output(&owner, None, b"before", Some(&blocked));
    });
    let start = Instant::now();
    while !port
        .transcript
        .try_lock()
        .is_ok_and(|output| output.feeding)
    {
        assert!(start.elapsed() < Duration::from_secs(2));
        std::thread::yield_now();
    }
    assert!(port.frame(0).is_none());
    let process = Process {
        session: serde_json::from_value(serde_json::json!({
            "id": 1, "pid": 21, "folder": "."
        }))
        .unwrap(),
        profile_home: None,
        line: Arc::new(super::super::Line {
            attached: Mutex::default(),
            transcript: port.transcript.clone(),
            live: Arc::default(),
            input: Mutex::new(Some(port.input.clone())),
            renderer: Some(renderer.clone()),
            turn_input: Arc::new(Mutex::new(crate::renderer::TurnInput::new())),
            other_sizes: Mutex::new(Vec::new()),
            size: Mutex::new(super::super::SIZE),
            seen: Mutex::new(Instant::now()),
            watch: Arc::default(),
        }),
    };
    let lease = port.reserve_chat().unwrap();
    assert!(process.enqueue(b"x".to_vec(), Some(true)).is_err());
    assert!(typed.try_recv().is_err());
    drop(lease);
    process.enqueue(b"x".to_vec(), Some(true)).unwrap();
    assert_eq!(typed.try_recv().unwrap(), b"x");
    release.send(()).unwrap();
    writer.join().unwrap();
    assert_eq!(process.read(0).unwrap().bytes, b"before");
    // The delayed output was already in flight when the key was pressed.
    assert!(port.transcript.lock().unwrap().pending_input);
    Transcript::output(&port.transcript, None, b"x", Some(renderer));
    assert!(!port.transcript.lock().unwrap().pending_input);
    assert_eq!(process.read(0).unwrap().bytes, b"beforex");
}

#[test]
fn a_full_renderer_queue_allows_retry_on_the_same_quiet_frame() {
    let renderer = Renderer::drawn(Arc::new(Mutex::new(frame(&[">"], Some(0)))));
    let (started, running) = mpsc::channel();
    let (release, held) = mpsc::channel();
    renderer.inspect(move |_| {
        started.send(()).unwrap();
        let _ = held.recv_timeout(Duration::from_secs(5));
    });
    running.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!((0..200).any(|_| renderer.try_fill_queue_for_test()));
    let transcript = Arc::new(Mutex::new(Transcript {
        monitor: Some(Monitor::new("agy", false)),
        ..Transcript::default()
    }));
    let mut output = transcript.lock().unwrap();
    output.append(b"quiet");
    let now = Instant::now();
    output.inspect_later(&transcript, &renderer, now);
    let monitor = output.monitor.as_ref().unwrap();
    assert!(monitor.pending.is_none() && monitor.sampled.is_none());
    assert!(output.probe(now + Duration::from_millis(199)).is_none());
    assert!(output.probe(now + Duration::from_millis(200)).is_some());
    release.send(()).unwrap();
}

#[test]
fn the_journal_sees_the_same_exit_as_the_terminal_even_after_a_deliberate_stop() {
    for (code, stopped, expected) in [
        (0, false, ProgramExit::Done),
        (1, true, ProgramExit::Stopped),
        (12, false, ProgramExit::Failed(12)),
    ] {
        let (stage, port, _) = crate::process::Stage::new(frame(&[">"], Some(0)));
        assert_eq!(port.exit(), None);
        port.transcript.lock().unwrap().stopped = stopped;
        if code == 0 {
            stage.end();
        } else {
            stage.fail(code);
        }
        assert_eq!(port.exit(), Some(expected));
    }
}

#[test]
fn all_readers_share_five_screen_checks_per_second_and_osc_bypasses_them() {
    let mut output = Transcript {
        monitor: Some(Monitor::new("agy", false)),
        ..Default::default()
    };
    let now = Instant::now();
    let mut reads = 0;
    for ms in 0..1000 {
        let at = now + Duration::from_millis(ms);
        output.append(b"spinner");
        for _ in 0..3 {
            if let Some((revision, _)) = output.probe(at) {
                reads += 1;
                output.sample(revision, Some(Evidence::Working));
            }
        }
    }
    assert_eq!(reads, 5);
    for (word, state) in [("blocked", Waiting), ("working", Working), ("done", Ready)] {
        output.append(format!("\x1b]7501;state={word}\x07").as_bytes());
        assert_eq!(output.monitor.as_ref().unwrap().turn.status, state);
        assert!(output.probe(now + Duration::from_secs(2)).is_none());
    }
}
