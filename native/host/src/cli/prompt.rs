//! Only send an intentional message to an empty, visible CLI input.
//! Setup, choices, commands and partially typed lines stay in Terminal.
mod editor;
mod hermes;
mod interactive;
use super::Provider;
use anyhow::{Context, Result, ensure};
use editor::works;
pub(super) use editor::{draft, holds};
use togle_session::{Frame, TerminalNeed};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Prompt {
    #[default]
    Unknown,
    /// At its prompt, with nothing typed.
    Ready,
    /// At its prompt, with words that nobody has sent yet.
    Typed,
    Waiting,
    Working,
}

impl Prompt {
    /// Whether the program has nothing to do.
    pub(super) const fn rests(self) -> bool {
        matches!(self, Self::Ready | Self::Typed)
    }
}

/// What a person's Enter at this editor means. A command, suggestion, choice
/// or a password field must never count as a new message after Stop.
pub(crate) fn keyboard_editor(frame: &Frame, provider: Provider) -> (bool, bool) {
    let prompt = inspect(frame, provider, false);
    let message = prompt == Prompt::Typed
        && frame.cursor.is_some()
        && matches!(provider, Provider::Claude | Provider::Codex)
        && draft(frame, provider).is_some_and(|text| !text.is_empty() && !text.starts_with('/'));
    (prompt == Prompt::Ready, message)
}

pub(super) fn inspect(frame: &Frame, provider: Provider, editing: bool) -> Prompt {
    let lines = rows(frame);
    if provider.interactive_only() {
        return interactive::inspect(frame, &lines, provider, editing);
    }
    let prompt = classify(
        &lines,
        frame
            .cursor
            .map(|(col, row)| (usize::from(col), usize::from(row))),
        provider,
        editing,
    );
    let typed = draft(frame, provider);
    // Claude Code and Codex say next to their input box that a turn runs. The
    // same words further up are a part of the conversation.
    let elsewhere = typed.is_some() && provider != Provider::Hermes;
    if works(frame, provider) || prompt == Prompt::Working && !elsewhere {
        return Prompt::Working;
    }
    // An agent often ends with a question of its own ("Do you want to…").
    // A question of the program takes the place of its input box.
    let misread = matches!(prompt, Prompt::Waiting | Prompt::Working);
    match typed {
        // The cursor can be on the blank first row of a wrapped draft.
        // The rest of the editor takes precedence over that one row.
        Some(words) if !words.is_empty() => Prompt::Typed,
        // An arbitrary dimmed follow-up has no reliable placeholder text.
        // A parked or hidden cursor alone cannot distinguish a recalled draft.
        Some(_)
            if provider == Provider::Claude
                && editor::claude_line(&lines).is_some_and(|row| {
                    let line = lines[row].trim_start_matches('❯').trim();
                    !line.is_empty() && !placeholder(line)
                }) =>
        {
            prompt
        }
        // Claude can park its hardware cursor at column zero while drawing
        // the real caret itself. Require the complete, empty input box.
        Some(_)
            if prompt == Prompt::Unknown
                && provider == Provider::Claude
                && !editing
                && frame.cursor.is_some_and(|(col, _)| col == 0) =>
        {
            Prompt::Ready
        }
        Some(_) if misread || frame.cursor.is_none() => Prompt::Ready,
        _ => prompt,
    }
}

/// Whether the program's own input box is on the screen with nothing in it.
/// It stays there while the agent works.
pub(super) fn open(frame: &Frame, provider: Provider) -> bool {
    draft(frame, provider).is_some_and(|text| text.is_empty())
}

/// Only for an already recognized empty Claude box. The caret is at the
/// very first character of a fully dimmed, single-line suggestion.
pub(super) fn claude_suggestion(frame: &Frame) -> bool {
    let Some((2, row)) = frame.cursor else {
        return false;
    };
    let Some([mark, space, hint @ ..]) = frame.rows.get(usize::from(row)).map(Vec::as_slice) else {
        return false;
    };
    mark.text == "❯"
        && space.text.trim().is_empty()
        && hint
            .first()
            .is_some_and(|cell| !cell.text.trim().is_empty())
        && hint.iter().all(|cell| {
            cell.text.trim().is_empty() || cell.style.has(togle_session::CellStyle::FAINT)
        })
}

/// A partial redraw may stop at the lower divider. Wait for the normal
/// footer before treating an arbitrary hint as a silent wake opportunity.
pub(super) fn claude_footer(frame: &Frame) -> bool {
    let Some((_, row)) = frame.cursor else {
        return false;
    };
    let lines = rows(frame);
    lines.iter().skip(usize::from(row) + 2).take(3).any(|line| {
        let line = line.trim();
        line.starts_with("? for shortcuts") || line.starts_with(['⏵', '⏸'])
    })
}

/// A plain CLI can show just the empty marker without any suggestion or
/// box. Never infer readiness from text like a password field or an option.
pub(super) fn plain(frame: &Frame, provider: Provider) -> bool {
    let Some((_, row)) = frame.cursor else {
        return false;
    };
    let lines = rows(frame);
    let row = usize::from(row);
    let Some(line) = lines.get(row) else {
        return false;
    };
    let line = line.trim();
    line.chars().count() == 1
        && line.starts_with(markers(provider))
        && lines[row + 1..].iter().all(|line| line.trim().is_empty())
}

/// Only the entire visible reminder authorizes Enter. A paste label or
/// other draft is insufficient. Whitespace includes terminal line wraps.
pub(super) fn echoes_reminder(frame: &Frame, provider: Provider, text: &str) -> bool {
    draft(frame, provider).is_some_and(|words| !words.is_empty() && words == editor::compact(text))
}

pub(crate) fn rows(frame: &Frame) -> Vec<String> {
    frame
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|cell| {
                    if cell.text.is_empty() {
                        " "
                    } else {
                        cell.text.as_str()
                    }
                })
                .collect()
        })
        .collect()
}

fn markers(provider: Provider) -> &'static [char] {
    match provider {
        Provider::Codex => &['›'][..],
        Provider::Grok => &['❯'][..],
        Provider::Antigravity => &['>'][..],
        Provider::Claude => &['❯', '>'][..],
        Provider::Hermes => &['❯', '›', 'λ', '>'][..],
    }
}

/// Only complete the exit keystroke when this CLI has echoed the exact
/// command at its cursor. A list entry or a line in the transcript cannot
/// authorize Enter on a new trust, approval or sign-in screen.
pub(super) fn exit_command(frame: &Frame, provider: Provider) -> bool {
    let lines = rows(frame);
    if provider.interactive_only() && draft(frame, provider).as_deref() != Some("/exit") {
        return false;
    }
    let (row, col) = match frame.cursor {
        Some((col, row)) => (Some(usize::from(row)), Some(usize::from(col))),
        None if provider == Provider::Claude => (editor::claude_line(&lines), None),
        None => (None, None),
    };
    let Some(line) = row.and_then(|row| lines.get(row)) else {
        return false;
    };
    let editor = line.trim_start_matches([' ', '│', '┃', '╎']);
    let column = line.chars().count() - editor.chars().count();
    if column > 4 || !editor.starts_with(markers(provider)) {
        return false;
    }
    let Some((_, tail)) = editor.split_once(markers(provider)) else {
        return false;
    };
    let command = tail.trim_end_matches([' ', '│', '┃', '╎']);
    let end = column + 1 + command.chars().count();
    command.trim_start() == "/exit"
        && command.chars().count() <= 7
        && col.is_none_or(|col| col == end)
        && !matches!(
            inspect(frame, provider, true),
            Prompt::Waiting | Prompt::Working
        )
}

/// The last words on the screen, where a program puts its questions.
fn foot(lines: &[String]) -> String {
    lines
        .iter()
        .rev()
        .skip_while(|line| line.trim().is_empty())
        .take(8)
        .map(|line| line.to_lowercase())
        .collect::<Vec<_>>()
        .join("\n")
}

fn sign_in(foot: &str, lines: &[String]) -> bool {
    // Grok pins its Quit shortcut to the bottom of a full-screen login.
    // The instructions can be many blank rows above that shortcut.
    if foot.contains("quit")
        && lines
            .iter()
            .rev()
            .filter(|line| !line.trim().is_empty())
            .take(8)
            .any(|line| line.to_ascii_lowercase().contains("copy sign-in url"))
    {
        return true;
    }
    [
        "choose a login",
        "sign in with",
        "enter the code",
        "log in to",
        "sign in to",
        "select login method",
        "continue with google",
        "approve in your browser",
        "finish signing in",
        "copy sign-in url",
    ]
    .iter()
    .any(|phrase| foot.contains(phrase))
}

/// Names what a waiting program asks for. The words only point a person to
/// its terminal. Nothing answers from here.
pub(super) fn need(frame: &Frame) -> TerminalNeed {
    let lines = rows(frame);
    let foot = foot(&lines);
    let shows = |tokens: &[&str]| tokens.iter().any(|token| foot.contains(token));
    if shows(&[
        "enter to submit answer",
        "enter to select",
        "select an option",
    ]) {
        TerminalNeed::Answer
    } else if sign_in(&foot, &lines) {
        TerminalNeed::SignIn
    } else if shows(&[
        "do you want to",
        "do you trust",
        "i trust this folder",
        "yes, proceed",
        "allow once",
        "allow this",
        "approve this",
        "esc to deny",
        "esc to reject",
    ]) {
        TerminalNeed::Approval
    } else {
        TerminalNeed::Input
    }
}

fn classify(
    lines: &[String],
    cursor: Option<(usize, usize)>,
    provider: Provider,
    editing: bool,
) -> Prompt {
    let lower = foot(lines);
    // Codex keeps its interrupt shortcut on screen while waiting for an
    // answer. The input choice takes priority over the progress footer.
    if lower.contains("enter to submit answer") || lower.contains("enter to select") {
        return Prompt::Waiting;
    }
    if [
        "esc to interrupt",
        "esc to cancel generation",
        "ctrl+c to interrupt",
        "working (",
        "thinking…",
    ]
    .iter()
    .any(|token| lower.contains(token))
    {
        return Prompt::Working;
    }
    if [
        "do you trust",
        "i trust this folder",
        "yes, proceed",
        "do you want to",
        "allow once",
        "confirm to continue",
        "select an option",
        "enter to confirm",
        "choose a login",
        "sign in with",
        "enter the code",
        "password:",
        "enter your password",
        "passphrase:",
        "verification code:",
        "allow this",
        "approve this",
    ]
    .iter()
    .any(|token| lower.contains(token))
    {
        return Prompt::Waiting;
    }
    let Some((col, row)) = cursor else {
        // Hermes hides the cursor on its first frame until the first key.
        // The suggestion rotates between launches. The adjacent ready
        // footer and an untouched editor must both be present.
        if provider == Provider::Hermes
            && !editing
            && let [.., footer, editor] = lines
            && hermes::ready(footer)
            && let Some(hint) = editor.trim().strip_prefix('❯').map(str::trim_start)
            && (matches!(hint, "Ask me anything…" | "Ask me anything...")
                || hint
                    .strip_prefix("Try \"")
                    .is_some_and(|tip| tip.ends_with('"') || tip == "/help\" for commands"))
        {
            return Prompt::Ready;
        }
        return Prompt::Unknown;
    };
    let Some(line) = lines.get(row) else {
        return Prompt::Unknown;
    };
    let prompt = line.trim_start_matches([' ', '│', '┃', '╎']);
    let indent = line.chars().count() - prompt.chars().count();
    let marker = markers(provider);
    if !prompt.starts_with(marker) || col <= indent || col > indent + 3 || col > 6 {
        return Prompt::Unknown;
    }
    // Codex paints its editor before loading the model. During that first
    // frame a pasted image path is interpreted as literal message text.
    if provider == Provider::Codex
        && lines[row + 1..]
            .iter()
            .map(|line| line.trim().trim_matches('─').trim())
            .filter(|line| !line.is_empty())
            .eq(["? for shortcuts"])
    {
        return Prompt::Unknown;
    }
    let rest = prompt.chars().skip(1).collect::<String>();
    let rest = rest.trim().trim_end_matches(['│', '┃']).trim();
    if rest.is_empty() || !editing && placeholder(rest) {
        Prompt::Ready
    } else {
        Prompt::Unknown
    }
}

pub(crate) fn placeholder(rest: &str) -> bool {
    [
        "Try \"",
        "Try “",
        "Ask ",
        "Type a message",
        "Message ",
        "What would you like",
        "Implement ",
        "Write tests for ",
        "Explain this codebase",
        "Find and fix ",
        "Use /",
    ]
    .iter()
    .any(|suggestion| rest.starts_with(suggestion))
}

pub(super) fn echoed(frame: &Frame, provider: Provider, text: &str) -> bool {
    if provider == Provider::Hermes {
        return hermes::echoed(frame, text);
    }
    provider.interactive_only()
        && draft(frame, provider).is_some_and(|words| holds(&words, text, provider, false))
}

pub(super) struct Paste {
    pub images: Vec<Vec<u8>>,
    pub confirm: Option<(Provider, String)>,
    pub submit: Vec<u8>,
}

// A raw path in the editor must never be submitted as a substitute for a
// picture. Only accept the complete sequence of native attachment chips.
pub(super) fn codex_images(frame: &Frame, count: usize) -> bool {
    let Some((_, row)) = frame.cursor else {
        return false;
    };
    let Some(cells) = frame.rows.get(usize::from(row)) else {
        return false;
    };
    let line: String = cells.iter().map(|cell| cell.text.as_str()).collect();
    only_images(&line, count)
}

fn only_images(line: &str, count: usize) -> bool {
    let Some(mut rest) = line.trim().strip_prefix('›') else {
        return false;
    };
    if !(1..=4).contains(&count) {
        return false;
    }
    for i in 1..=count {
        let Some(next) = rest.trim_start().strip_prefix(&format!("[Image #{i}]")) else {
            return false;
        };
        rest = next;
    }
    rest.trim().is_empty()
}

pub(crate) fn validate_reply(text: &str) -> Result<()> {
    ensure!(
        !text.trim_start().starts_with(['/', '!', '#', '$', ':'])
            && text.chars().all(|ch| ch == '\n' || !ch.is_control()),
        "Use Terminal for commands and control keys"
    );
    Ok(())
}

/// Claude Code reads a backslash before Enter as a line break.
pub(super) fn literal_end(text: &str) -> std::borrow::Cow<'_, str> {
    if text.ends_with('\\') {
        format!("{text} ").into()
    } else {
        text.into()
    }
}

pub(super) fn paste(text: &str, provider: Provider, paths: &[std::path::PathBuf]) -> Result<Paste> {
    ensure!(
        (!text.trim().is_empty() || !paths.is_empty()) && text.len() <= 16_000,
        "Enter a message up to 16,000 bytes"
    );
    validate_reply(text)?;
    let mut images = Vec::new();
    let mut input = String::new();
    for path in paths {
        let path = path.to_str().context("Choose a Unicode attachment path")?;
        ensure!(
            !path.contains('"') && !path.chars().any(char::is_control),
            "Invalid attachment path"
        );
        if provider == Provider::Codex {
            images.push(format!("\x1b[200~{path}\x1b[201~").into_bytes());
        } else {
            input.push_str(&format!("Use this attached image: \"{path}\". "));
        }
    }
    let mut confirm = None;
    if provider == Provider::Codex {
        if !text.trim().is_empty() {
            input.push_str(&format!("\x1b[200~{text}\x1b[201~"));
        }
    } else if provider == Provider::Hermes || provider.interactive_only() {
        input.push_str(text);
        confirm = Some((provider, std::mem::take(&mut input)));
    } else {
        input = format!("\x1b[200~{input}{}\x1b[201~", literal_end(text));
    }
    ensure!(
        input.len()
            + images.iter().map(Vec::len).sum::<usize>()
            + confirm.as_ref().map_or(0, |(_, s)| s.len() + 12)
            < 16_384,
        "The attachment paths and message are too long"
    );
    input.push('\r');
    Ok(Paste {
        images,
        confirm,
        submit: input.into_bytes(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_waiting_program_says_what_it_needs() {
        use super::super::scripted::screen;
        use TerminalNeed::{Answer, Approval, Input, SignIn};
        for (needed, words) in [
            (
                Approval,
                "Bash command\n  rm old.csv\nDo you want to proceed?\n❯ 1. Yes\n  2. No\nEsc to cancel",
            ),
            (Approval, "Do you trust this folder? Enter to confirm"),
            (
                Approval,
                "Would you like to run the following command?\n› 1. Yes, proceed (y)\n  2. No\n  Press enter to confirm or esc to cancel",
            ),
            (Approval, "Dangerous command\n❯ Allow once\n  Deny"),
            (Approval, "Press y to run it or Esc to reject"),
            (
                Answer,
                "Which color?\n❯ 1. Blue\n  2. Green\nEnter to select · ↑/↓ to navigate · Esc to cancel",
            ),
            // One of its answers can sound like an approval.
            (
                Answer,
                "May I change it?\n❯ 1. Yes, proceed\nENTER TO SELECT",
            ),
            (
                Answer,
                "Question 1/1 (1 unanswered)\nenter to submit answer | esc to interrupt",
            ),
            (SignIn, "Choose a login method\n❯ 1. Subscription"),
            (SignIn, "Welcome\n  Sign in with ChatGPT"),
            (Input, "Overwrite the file? (y/n)"),
        ] {
            assert_eq!(need(&screen(words)), needed, "{words}");
        }
        // Only the foot of the screen counts. An agent can say the same words.
        let said = "Do you want to keep the old names?";
        let below = "\nLine".repeat(8);
        assert_eq!(need(&screen(&format!("{said}{below}"))), Input);
        let blank = "\n".repeat(20);
        assert_eq!(need(&screen(&format!("{said}{blank}"))), Approval);
    }

    #[test]
    fn hermes_startup_requires_both_ready_and_the_exact_idle_tip() {
        let prompt = |status: &str, hint: &str, editing| {
            classify(
                &[
                    format!(" ─ {status} │ model │ voice off"),
                    format!(" ❯ {hint}"),
                ],
                None,
                Provider::Hermes,
                editing,
            )
        };
        let tip = r#"Try "/help" for commands"#;
        assert_eq!(prompt("ready", tip, false), Prompt::Ready);
        assert_eq!(
            prompt("ready", r#"Try "write a test for…""#, false),
            Prompt::Ready
        );
        for hint in ["Ask me anything…", "Ask me anything..."] {
            assert_eq!(prompt("ready", hint, false), Prompt::Ready);
            assert_ne!(prompt("ready", hint, true), Prompt::Ready);
            assert_ne!(prompt("loading", hint, false), Prompt::Ready);
        }
        assert_ne!(
            prompt("ready", "Ask me anything about the invoice", false),
            Prompt::Ready
        );
        assert_ne!(prompt("ready", tip, true), Prompt::Ready);
        assert_ne!(prompt("ready", "Try these edits", false), Prompt::Ready);
        assert_ne!(prompt("loading", tip, false), Prompt::Ready);
    }

    #[test]
    fn codex_startup_is_not_a_usable_editor() {
        let editor = |footer: &str| {
            classify(
                &[
                    "› Ask Codex to do anything".into(),
                    "────".into(),
                    footer.into(),
                ],
                Some((2, 0)),
                Provider::Codex,
                false,
            )
        };
        assert_eq!(editor("  ? for shortcuts"), Prompt::Unknown);
        assert_eq!(editor("  gpt-5.1-codex default · Project"), Prompt::Ready);
    }

    #[test]
    fn only_an_empty_editor_accepts_paste() {
        let screen = |s: &str, col| {
            classify(
                &s.lines().map(str::to_owned).collect::<Vec<_>>(),
                Some((col, 0)),
                Provider::Claude,
                false,
            )
        };
        assert_eq!(screen("❯ ", 2), Prompt::Ready);
        assert_eq!(screen("❯ Yes, proceed", 2), Prompt::Waiting);
        assert_eq!(
            screen("❯ \nDo you trust this folder?\n\n\n\n\n\n\n\n\n\n", 2),
            Prompt::Waiting
        );
        assert_eq!(screen("❯ existing answer", 2), Prompt::Unknown);
        assert_eq!(screen("❯ ", 0), Prompt::Unknown);
        assert_eq!(
            classify(
                &["❯ Ask a question".into()],
                Some((2, 0)),
                Provider::Claude,
                true
            ),
            Prompt::Unknown
        );
        assert_eq!(
            classify(
                &["❯ Ask a question".into()],
                Some((2, 0)),
                Provider::Claude,
                false
            ),
            Prompt::Ready
        );
        assert_eq!(screen("❯ Try \"test\"", 10), Prompt::Unknown);
        assert_eq!(screen("❯ \nEsc to interrupt", 2), Prompt::Working);
        assert_eq!(
            screen(
                "Question 1/1 (1 unanswered)\nenter to submit answer | esc to interrupt",
                2
            ),
            Prompt::Waiting
        );
        assert_eq!(screen("PS C:\\> ", 2), Prompt::Unknown);
        let image = std::path::PathBuf::from("/review images/test.png");
        let input = paste("Test\nsecond line", Provider::Codex, &[image]).unwrap();
        assert_eq!(
            input.images,
            [b"\x1b[200~/review images/test.png\x1b[201~".to_vec()]
        );
        assert_eq!(input.submit, b"\x1b[200~Test\nsecond line\x1b[201~\r");
        assert!(only_images("› [Image #1][Image #2] ", 2));
        for other in [
            "› /tmp/asset.png",
            "› [Image #1] other",
            "› [Image #1]",
            "› [Image #2][Image #1]",
        ] {
            assert!(!only_images(other, 2));
        }
        assert!(paste("", Provider::Codex, &["/tmp/bad\x1b".into()]).is_err());
        for command in ["!ls", " /clear", "help\r", "ok\x1b[201~\r", "\u{9b}", "  "] {
            assert!(paste(command, Provider::Claude, &[]).is_err());
        }
    }
}
