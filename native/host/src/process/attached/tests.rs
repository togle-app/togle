use super::*;
use Provider::*;
use togle_session::Frame;
use togle_session::{Cell, Rgb};

fn frame(rows: &[&str]) -> Frame {
    Frame {
        rows: rows
            .iter()
            .map(|row| {
                row.chars()
                    .map(|ch| Cell {
                        text: ch.to_string(),
                        foreground: Rgb::default(),
                        background: Rgb::default(),
                        selected: false,
                        style: Default::default(),
                    })
                    .collect()
            })
            .collect(),
        background: Rgb::default(),
        cursor: None,
    }
}

impl Keys {
    /// The same right after the packet before.
    fn filter(
        &mut self,
        provider: Provider,
        bytes: &[u8],
        read: impl FnOnce() -> Option<Frame>,
    ) -> Filtered {
        let now = self.escaped.unwrap_or_else(Instant::now);
        self.filter_at(now, provider, bytes, || {
            read().map(|frame| Editor::read(&frame, provider))
        })
    }
}

fn enter(provider: Provider, rows: &[&str]) -> Filtered {
    Keys::default().filter(provider, b"\r", || Some(frame(rows)))
}

#[test]
fn claude_menu_escape_dismisses_without_claiming_a_stop_or_a_user_turn() {
    let run = |lines: &[&str]| Keys::default().filter(Claude, b"\x1b", || Some(frame(lines)));
    let closed = run(&[
        "Select model",
        "❯ 1. Default",
        "Enter to confirm · Esc to cancel",
    ]);
    assert!(closed.dismissal);
    assert_eq!(closed.bytes, b"\x1b");
    assert!(!closed.message);
    assert!(!run(&["Select model", "Working · Esc to interrupt"]).dismissal);
    assert!(!run(&["Approve command?", "Enter to confirm · Esc to cancel"]).dismissal);
    assert!(!run(&["Waiting"]).dismissal);
    assert!(
        !run(&[
            "Select model",
            "Esc to interrupt",
            "Enter to confirm · Esc to cancel"
        ])
        .dismissal
    );
}

#[test]
fn only_submitting_a_real_cli_message_can_end_a_stop() {
    for (provider, mark) in [(Claude, "❯"), (Codex, "›")] {
        let editor = |words: &str| {
            let mut screen = frame(&["────────────", &format!("{mark} {words}"), "────────────"]);
            screen.cursor = Some((2 + words.len() as u16, 1));
            screen
        };
        let submitted = |bytes: &[u8], screen| {
            Keys::default()
                .filter(provider, bytes, || Some(screen))
                .message
        };
        for key in ["\r", "\x1b[13u", "\x1b[27;1;13~"] {
            assert!(
                submitted(key.as_bytes(), editor("My request")),
                "{provider:?} {key:?}"
            );
        }
        for key in [
            "\n",
            "\x1b[13;2u",
            "\x1b[13;1:3u",
            "\x1b[A",
            "\x7f",
            "\x1b[200~first\rsecond\x1b[201~",
            "\x1b[H",
            "\x15\r",
        ] {
            assert!(!submitted(key.as_bytes(), editor("draft")), "{key:?}");
        }
        assert!(!submitted(b"\r", editor("")));
        assert!(!submitted(b"\r", editor("/model")));
        let mut keys = Keys::default();
        keys.filter(provider, b"x\x7f", || None);
        assert!(!keys.filter(provider, b"\r", || Some(editor("x"))).message);
        let mut hidden = editor("draft");
        hidden.cursor = None;
        assert!(!submitted(b"\r", hidden));
        let mut faint = editor("Try this");
        for cell in &mut faint.rows[1][2..] {
            cell.style.flags = togle_session::CellStyle::FAINT;
        }
        assert!(!submitted(b"\r", faint));
        for label in ["Password:", "Enter to confirm", "Enter to submit answer"] {
            let mut screen = frame(&[label, &format!("{mark} Yes")]);
            screen.cursor = Some((5, 1));
            assert!(!submitted(b"\r", screen), "{label}");
        }
        let old = Editor::read(&editor("words"), provider).outdated();
        let input = Keys::default().filter_at(Instant::now(), provider, b"\r", || Some(old));
        assert!(!input.message);
    }
}

#[test]
fn exact_names_match_the_attached_cli() {
    for (provider, names) in [
        (Codex, "agent agents new clear worktree subagents side btw"),
        (Claude, "continue clear branch"),
        (Hermes, "sessions new reset"),
    ] {
        for name in names
            .split_whitespace()
            .chain(["exit", "quit", "resume", "fork"])
        {
            let keys = format!(" /{} --delete\r\n", name.to_uppercase());
            let result = Keys::default().filter(provider, keys.as_bytes(), || None);
            assert!(result.notice.unwrap().contains(&format!("/{name}")));
            assert!(result.bytes.is_empty());
        }
        for line in [
            "please /resume",
            "exit",
            "/exit-codes",
            "/model sonnet",
            "/compact",
            "/exit?",
            "//quit",
            "/resume-notes",
        ] {
            let input = format!("{line}\r");
            let result = Keys::default().filter(provider, input.as_bytes(), || None);
            assert_eq!(result.bytes, input.as_bytes());
            assert!(result.notice.is_none());
        }
    }
    assert!(blocked(Codex, "/continue").is_none());
    assert!(blocked(Claude, "/sessions").is_none());
    assert!(blocked(Hermes, "/agent").is_none());
}

#[test]
fn live_editor_and_highlight_override_stale_keys_and_ignore_history() {
    for (provider, rows, name) in [
        (
            Claude,
            &[
                "  ❯ /exit (quit)       Detach from this session",
                "  /model",
                "─────",
                "❯ /qu",
            ][..],
            "/exit",
        ),
        (
            Codex,
            &["› /resume    resume a saved chat", "", "› /re"],
            "/resume",
        ),
        (
            Hermes,
            &[
                "  ║  /export    Export this chat",
                "  │ ❯ /Exit --delete  │",
            ],
            "/exit",
        ),
    ] {
        let result = enter(provider, rows);
        assert_eq!(result.bytes, CLEAR_LINE);
        assert!(result.notice.unwrap().contains(name));
    }
    assert_eq!(
        enter(
            Claude,
            &["❯ /exit", "  ⎿ Resume cancelled", "❯ Try \"explain this\""]
        )
        .bytes,
        b"\r"
    );
    assert_eq!(
        enter(
            Claude,
            &[
                "❯ /resume  another conversation",
                "❯ /rename [name]    Rename",
                "❯ /re"
            ]
        )
        .bytes,
        b"\r"
    );
    assert_eq!(
        enter(Codex, &["› /resume yesterday", "› /model"]).bytes,
        b"\r"
    );
    assert_eq!(
        enter(Hermes, &["  ║  /exit    Exit", "  ❯ /ex"]).bytes,
        b"\r"
    );
}

#[test]
fn a_split_command_survives_mouse_reports_focus_cursor_replies_and_backspace() {
    let mut keys = Keys::default();
    for piece in [
        &b"/re"[..],
        b"sx\x7f",
        b"\x1b[<64;12;",
        b"9M\x1b[I\x1b[1;2R",
        b"um",
    ] {
        let sent = keys.filter(Codex, piece, || {
            panic!("typing should not need a screenshot")
        });
        assert!(sent.notice.is_none());
    }
    let result = keys.filter(Codex, b"e\r\nmore\r", || Some(frame(&["› /re"])));
    assert_eq!(result.bytes, b"e\x05\x15");
    assert!(result.notice.unwrap().contains("/resume"));
    let sent = keys.filter(Codex, b"/help\r", || None);
    assert_eq!(sent.bytes, b"/help\r");
    assert_eq!(
        keys.filter(Codex, b"/new\x15ordinary\r", || None).bytes,
        b"/new\x15ordinary\r"
    );
}

#[test]
fn paste_markers_and_text_can_split_anywhere() {
    for (paste, blocked) in [
        (&b"\x1b[200~explain\r/resume\x1b[201~"[..], false),
        (b"\x1b[200~/quit --delete\x1b[201~", true),
    ] {
        let mut keys = Keys::default();
        let mut output = Vec::new();
        for byte in paste {
            output.extend(keys.filter(Hermes, &[*byte], || None).bytes);
        }
        assert_eq!(output, paste);
        let result = keys.filter(Hermes, b"\r", || None);
        assert_eq!(result.notice.is_some(), blocked);
        assert_eq!(result.bytes, if blocked { CLEAR_LINE } else { b"\r" });
    }
}

#[test]
fn a_letter_long_after_escape_is_no_part_of_a_cursor_key() {
    let start = Instant::now();
    let late = start + ESCAPE + Duration::from_millis(1);
    for provider in [Claude, Codex, Hermes] {
        for words in ["Ok", "[x] done"] {
            let mut keys = Keys::default();
            let escape = keys.filter_at(start, provider, b"\x1b", || None);
            assert_eq!(escape.bytes, b"\x1b");
            // Each letter goes out at once, and not with the next one.
            for letter in words.bytes() {
                let sent = keys.filter_at(late, provider, &[letter], || None);
                assert_eq!(sent.bytes, [letter]);
            }
            assert!(!keys.line.empty());
            // Fast letters can come together.
            let mut keys = Keys::default();
            keys.filter_at(start, provider, b"\x1b", || None);
            keys.filter_at(late, provider, words.as_bytes(), || None);
            assert!(!keys.line.empty());
        }
        // The two halves of a cursor key, also when the second one is late.
        for (when, rest) in [
            (start + ESCAPE, &b"[D"[..]),
            (late, b"[D"),
            (late, b"OA"),
            (late, b"[1;5C"),
        ] {
            let mut keys = Keys::default();
            keys.filter_at(start, provider, b"\x1b", || None);
            keys.filter_at(when, provider, rest, || None);
            assert!(keys.line.empty());
        }
        // The end of a paste can be late.
        let mut keys = Keys::default();
        keys.filter_at(start, provider, b"\x1b[200~a\x1b", || None);
        let end = keys.filter_at(late, provider, b"[201~", || None);
        assert_eq!(end.bytes, b"[201~");
        assert!(!keys.paste);
    }
}

#[test]
fn normal_cursor_editing_is_kept_and_empty_navigation_is_held() {
    for provider in [Claude, Codex] {
        let mut keys = Keys::default();
        for arrow in [
            &b"\x1b[D"[..],
            b"\x1bOD",
            b"\x1b[1;1D",
            b"\x1b[1;1:2D",
            b"\x04",
        ] {
            let held = keys.filter(provider, arrow, || {
                Some(frame(&["› Ask Codex to do anything"]))
            });
            assert!(held.bytes.is_empty());
            assert!(held.notice.is_some());
            assert_eq!(
                keys.filter(provider, arrow, || Some(frame(&["› ab"])))
                    .bytes,
                arrow
            );
        }
        let edit = b"ab\x1b[D\x1b[1;5D";
        assert_eq!(keys.filter(provider, edit, || None).bytes, edit);
        assert_eq!(keys.filter(provider, b"\x1bOD", || None).bytes, b"\x1bOD");
        let protected = keys.filter(provider, b"\x18\x1f", || None);
        assert_eq!(protected.bytes.is_empty(), provider == Codex);
    }
    assert_eq!(
        Keys::default().filter(Hermes, b"\x1b[D\x04", || None).bytes,
        b"\x1b[D"
    );
}

#[test]
fn interrupt_still_works_while_running_and_cannot_quit_an_idle_cli() {
    for (footer, held) in [
        ("gpt · Project", true),
        ("Esc to interrupt", false),
        ("Enter to select", false),
    ] {
        let mut prompt = frame(&["› ", footer]);
        prompt.cursor = Some((2, 0));
        let filtered = Keys::default().filter(Codex, b"\x03", || Some(prompt));
        assert_eq!(filtered.notice.is_some(), held);
        assert_eq!(filtered.bytes.is_empty(), held);
    }
}

#[test]
fn edited_commands_stay_blocked_before_a_slow_cli_can_redraw() {
    for (bytes, command) in [
        (&b"/reume\x1b[D\x1b[D\x1b[Ds\r"[..], "/resume"),
        (b"/rexume\x1bOD\x1bOD\x1bOD\x7fs\r", "/resume"),
        (b"/quitx\x1b[D\x1b[3~\r", "/quit"),
        (b"/fok\x02r\x05\r", "/fork"),
        (b"ReSuMe project\x01/\r", "/resume"),
        (b"x/exit\x1b[H\x1b[3~\r", "/exit"),
        (b"fork\x1b[97;5u\x1b[47u\r", "/fork"),
        (b"/quit\x01\x04/\r", "/quit"),
        (
            b"/quit-other\x1b[H\x1b[C\x1b[C\x1b[C\x1b[C\x1b[C\x0b\r",
            "/quit",
        ),
        (b"/rresume\x01\x06\x04\x1b[F\r", "/resume"),
        (b"/exi\x1b[200~t --delete\x1b[201~\r", "/exit"),
    ] {
        let mut keys = Keys::default();
        let whole = keys.filter(Claude, bytes, || None);
        assert!(
            whole
                .notice
                .as_deref()
                .is_some_and(|note| note.contains(command)),
            "{bytes:?}"
        );
        assert!(whole.bytes.is_empty());
        assert_eq!(whole.editing, Some(false));
        for cut in 1..bytes.len() {
            let mut keys = Keys::default();
            let before = keys.filter(Claude, &bytes[..cut], || None);
            let after = keys.filter(Claude, &bytes[cut..], || None);
            assert!(!before.bytes.contains(&b'\r') && !after.bytes.contains(&b'\r'));
            assert!(
                after
                    .notice
                    .as_deref()
                    .is_some_and(|note| note.contains(command)),
                "missing {command} split at {cut}"
            );
            assert!(after.bytes.ends_with(CLEAR_LINE));
        }
    }
}

#[test]
fn normal_edits_remain_byte_exact_and_line_state_does_not_store_arguments() {
    for bytes in [
        &b"/exit\x1b[DZ\x1b[C\r"[..],
        b"/resume-notes\x1b[D\x1b[3~\r",
        b"/clear-me\x01\x05\x7f\r",
        b"user message\x1b[D\x1b[D/quit\r",
        b"resumed\x01/\r",
        b"x/resume_notes\x01\x04\r",
        b"somebody /exit\x01/\r",
        b"explain \x1b[200~/exit\x1b[201~\r",
        "/quit👋\r".as_bytes(),
    ] {
        let sent = Keys::default().filter(Claude, bytes, || None);
        assert_eq!(sent.bytes, bytes);
        assert!(sent.notice.is_none());
    }
    let mut keys = Keys::default();
    keys.filter(Codex, b"/model private argument", || None);
    assert_eq!(keys.line.text(), "/model");
    keys.filter(Codex, b"\x15ordinary input", || None);
    assert!(keys.line.text().is_empty());
}

#[test]
fn delete_then_empty_navigation_cannot_leave_the_editor() {
    for key in [&b"\x1b[3~"[..], b"\x04", b"\x0b"] {
        let mut keys = Keys::default();
        keys.filter(Codex, b"x\x1b[D", || None);
        assert_eq!(keys.filter(Codex, key, || None).bytes, key);
        let held = keys.filter(Codex, b"\x04\x1b[D", || None);
        assert!(held.bytes.is_empty());
        assert_eq!(held.notice.as_deref(), Some(NAVIGATION));
    }
}

#[test]
fn a_stale_prompt_cannot_override_an_edit_that_just_emptied_the_line() {
    for provider in [Codex, Claude, Hermes] {
        for edit in [
            &b"\x7f"[..],
            b"\x15",
            b"\x17",
            b"\x01\x04",
            b"\x01\x1b[3~",
            b"\x01\x0b",
        ] {
            let mut keys = Keys::default();
            keys.filter(provider, b"x", || None);
            let input = [edit, b"\x04\x1b[100;5u"].concat();
            let stale = || Some(frame(&["› x"]));
            let result = keys.filter(provider, &input, stale);
            assert_eq!(result.bytes, edit);
            assert_eq!(result.notice.as_deref(), Some(NAVIGATION));
            let arrow = keys.filter(provider, b"\x1b[D", stale);
            assert_eq!(arrow.bytes.is_empty(), provider != Hermes);
            assert!(keys.filter(provider, b"\x04", stale).bytes.is_empty());
            let next = b"x\x1b[D\x04";
            assert_eq!(keys.filter(provider, next, || None).bytes, next);
            // Loading an earlier prompt explicitly returns control to the editor.
            keys.filter(provider, b"\x1b[A", || None);
            let left = keys.filter(provider, b"\x1b[D", || Some(frame(&["› earlier"])));
            assert_eq!(left.bytes, b"\x1b[D");
        }
    }
}

#[test]
fn encoded_terminal_keys_keep_the_original_session_across_packets() {
    for input in [
        &b"/resume\x1b[13;1:2u"[..],
        b"/fork\x1b[13;65:1u",
        b"\x1b[47u\x1b[114;1:1u\x1b[101;1:2u\x1b[115;;115uume\x1b[27;1;13~",
        b"\x1b[27;1;47~new\x1b[109;5u",
        b"/end\x1b[127u\x1b[8u\x1b[120;1u\x1b[105;1ut\x1b[13u",
    ] {
        for cut in 0..input.len() {
            let mut keys = Keys::default();
            let start = keys.filter(Codex, &input[..cut], || None);
            let end = keys.filter(Codex, &input[cut..], || None);
            assert!(start.notice.is_none());
            assert!(end.notice.is_some(), "input {input:?} at {cut}");
            assert!(end.bytes.is_empty() || end.bytes.ends_with(CLEAR_LINE));
        }
    }
    for input in [
        &b"\x1b[120;5:2u"[..],
        b"\x1b[27;5;95~",
        b"\x1b[100;69:1u",
        b"\x1b[99;5:1u",
    ] {
        let mut prompt = frame(&["› ", "gpt · Project"]);
        prompt.cursor = Some((2, 0));
        let blocked = Keys::default().filter(Codex, input, || Some(prompt));
        assert!(blocked.bytes.is_empty() && blocked.notice.is_some());
    }
}

#[test]
fn repeated_typing_releases_and_pasted_reports_remain_byte_exact() {
    for input in [
        &b"/exit\x1b[13;1:3u"[..],
        b"/exit\x1b[13;2u",
        b"/model\x1b[13;1:2u",
        b"\x1b[120;5:3u\x1b[95;5:3u\x1b[99;5:3u",
        b"abc\x1b[97:65;2:1;65u\x1b[99;2u\x1b[13;1u",
        b"\x1b[200~\x1b[120;5u\x1b[201~\r",
        b"/explain\x1b[27;1;13~",
        b"\x1b[27;0;13~\x1b[99999999999999999u\x1b[13;1:4u",
    ] {
        for cut in 0..=input.len() {
            let mut keys = Keys::default();
            let first = keys.filter(Codex, &input[..cut], || None);
            let second = keys.filter(Codex, &input[cut..], || None);
            assert!(first.notice.is_none() && second.notice.is_none());
            assert_eq!([first.bytes, second.bytes].concat(), input);
        }
    }
}
