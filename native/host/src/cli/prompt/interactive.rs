//! Grok Build and Antigravity CLI both leave a usable editor on screen while
//! generating. Only a cursor inside the provider's complete input box can
//! establish readiness. A prompt printed in an answer is never enough.
use super::{Prompt, Provider, editor::compact, foot};
use togle_session::{CellStyle, ColorSource, Frame};

struct Editor {
    text: String,
    busy: bool,
}

pub(super) fn inspect(
    frame: &Frame,
    lines: &[String],
    provider: Provider,
    editing: bool,
) -> Prompt {
    if let Some(editor) = editor(frame, lines, provider) {
        return if editor.busy {
            Prompt::Working
        } else if editing || !editor.text.is_empty() {
            Prompt::Typed
        } else {
            Prompt::Ready
        };
    }
    let tail = foot(lines);
    if super::sign_in(&tail, lines)
        || [
            "enter to select",
            "enter to confirm",
            "do you trust",
            "trust this folder",
            "allow once",
            "approve once",
            "approve this",
            "yes, accept this change",
            "yes, allow creation",
            "esc to deny",
            "esc to reject",
            "select an option",
            "grant permission",
            "allow this time",
            "enter to submit answer",
        ]
        .iter()
        .any(|s| tail.contains(s))
    {
        Prompt::Waiting
    } else if tail.contains("ctrl+c:cancel")
        || tail.contains("esc to cancel") && tail.contains("generating...")
    {
        Prompt::Working
    } else {
        Prompt::Unknown
    }
}

pub(super) fn draft(frame: &Frame, lines: &[String], provider: Provider) -> Option<String> {
    Some(editor(frame, lines, provider)?.text)
}

fn editor(frame: &Frame, lines: &[String], provider: Provider) -> Option<Editor> {
    let (x, y) = frame.cursor?;
    let (x, y) = (usize::from(x), usize::from(y));
    let grok = provider == Provider::Grok;
    let edge = |line: &str, top: bool| {
        let line = line.trim();
        if line.chars().count() < 8 {
            return false;
        }
        if grok {
            if top {
                line.strip_prefix('╭')
                    .and_then(|line| line.strip_suffix('╮'))
                    .is_some_and(|line| line.chars().all(|c| c == '─'))
            } else {
                line.starts_with("╰─") && line.ends_with("─╯")
            }
        } else {
            line.chars().all(|c| c == '─')
        }
    };
    let start = lines.get(..y)?.iter().rposition(|line| edge(line, true))? + 1;
    let end = y
        + 1
        + lines
            .get(y + 1..)?
            .iter()
            .position(|line| edge(line, false))?;
    let under = &lines[end + 1..];
    let mut text = String::new();
    let mut scrollbar = false;
    let first = lines.get(start)?;
    let left = if grok {
        first.strip_prefix("  │ ❯")?;
        6
    } else {
        first.strip_prefix('>')?;
        2
    };
    if x < left || x >= frame.rows.get(y)?.len() {
        return None;
    }
    for (i, line) in lines[start..end].iter().enumerate() {
        let line = if grok {
            let inner = line.strip_prefix("  │ ")?.trim_end().strip_suffix('│')?;
            let inner = if i == 0 {
                inner.strip_prefix('❯')?
            } else {
                inner.strip_prefix(' ')?
            };
            // An overflowing editor has a narrow scrollbar two cells before
            // its right edge. Never strip a block inside the actual message.
            if let Some(before) = inner.strip_suffix(' ')
                && let Some(last) = before.chars().next_back()
                && ('▁'..='█').contains(&last)
            {
                scrollbar = true;
                &before[..before.len() - last.len_utf8()]
            } else {
                inner
            }
        } else if i == 0 {
            line.strip_prefix('>')?
        } else {
            line.strip_prefix("  ")?
        };
        text.push_str(line);
    }
    // Grok draws a suggested follow-up inside an empty editor. A plain
    // draft can also have its cursor at the start, so require the shortcut
    // below the box and the italic style of every suggested word.
    let suggestion = grok
        && x == left
        && y == start
        && !scrollbar
        && !text.trim().is_empty()
        && under
            .iter()
            .any(|line| line.contains("Tab/→:accept suggestion"))
        && frame.rows[start..end].iter().all(|row| {
            let Some(last) = row.iter().rposition(|cell| cell.text == "│") else {
                return false;
            };
            row.get(left..last).is_some_and(|cells| {
                cells
                    .iter()
                    .all(|cell| cell.text.trim().is_empty() || cell.style.has(CellStyle::ITALIC))
            })
        });
    if !grok
        && x == left
        && start == y
        && end == y + 1
        && frame.rows[y]
            .get(left)
            .is_some_and(|cell| cell.style.foreground == ColorSource::Palette(8))
        && text.trim().contains("mode:")
        && text.trim().ends_with("(shift+tab to cycle)")
    {
        text.clear();
    }
    // Keep the separator between Antigravity's paste number and character
    // count. Removing it makes "#1 2413" indistinguishable from "#12 413".
    let mut text = if suggestion {
        String::new()
    } else if !grok && text.trim_start().starts_with("[Pasted text #") {
        text.trim().to_owned()
    } else {
        compact(&text)
    };
    if !suggestion && text.is_empty() && (x != left || end != start + 1) {
        // Spaces and empty lines are a real draft too.
        return None;
    }
    if scrollbar {
        // A control character cannot come from a Chat message.
        text.insert(0, '\0');
    }
    let busy = if grok {
        under
            .iter()
            .any(|line| line.to_ascii_lowercase().contains("ctrl+c:cancel"))
            || lines[..start - 1].iter().rev().take(10).any(|line| {
                let line = line.trim();
                line.ends_with("[stop]")
                    && matches!(line.chars().next(), Some('\u{2800}'..='\u{28ff}'))
            })
    } else {
        // AGY also shows "esc to cancel" for its slash-command picker.
        // Only the selected command immediately below the editor counts.
        let menu = text.starts_with('/')
            && under.first().is_some_and(|line| {
                line.trim_start()
                    .strip_prefix("> ")
                    .is_some_and(|item| item.split_whitespace().next() == Some(text.as_str()))
            })
            && under
                .iter()
                .any(|line| line.contains("enter Select") && line.contains("tab Complete"));
        !menu
            && under.iter().any(|line| {
                line.trim_start()
                    .to_ascii_lowercase()
                    .starts_with("esc to cancel")
            })
    };
    Some(Editor { text, busy })
}

/// Long pastes become labels. Check the whole label including its size.
pub(super) fn shortened(draft: &str, message: &str, provider: Provider) -> bool {
    let lines = message.split('\n').count();
    if provider == Provider::Grok {
        return draft == format!("[Pasted:{lines}lines]")
            || draft.strip_prefix('\0').is_some_and(|tail| {
                tail.chars().count() >= 128 && compact(message).ends_with(tail)
            });
    }
    let Some(label) = draft.strip_prefix("[Pasted text #") else {
        return false;
    };
    let n = label.bytes().take_while(u8::is_ascii_digit).count();
    if n == 0 {
        return false;
    }
    let size = compact(&label[n..]);
    size == format!("+{lines}lines]") || size == format!("{}chars]", message.chars().count())
}

#[cfg(test)]
mod tests {
    use crate::cli::{
        prompt::{self, Prompt::*},
        scripted::screen,
    };
    use togle_session::{
        ColorSource, Frame,
        Provider::{Antigravity, Grok},
        TerminalNeed,
    };

    fn at(text: &str, x: u16, y: u16) -> Frame {
        let mut frame = screen(text);
        frame.cursor = Some((x, y));
        frame
    }

    #[test]
    fn grok_build_distinguishes_an_empty_box_a_turn_and_a_draft() {
        let ready = at(
            "  Help improve Grok   [Opt out] [Opt in]\n  ╭──────────────────╮\n  │ ❯                │\n  ╰─ Grok · default ─╯\n  Shift+Tab:mode",
            6,
            2,
        );
        assert_eq!(prompt::inspect(&ready, Grok, false), Ready);
        assert_eq!(prompt::inspect(&ready, Grok, true), Typed);
        assert_ne!(prompt::inspect(&ready, Antigravity, false), Ready);
        let busy = at(
            "   ⠧ Waiting for response…  0.1s [stop]\n  ╭──────────────────╮\n  │ ❯                │\n  ╰─ Grok · default ─╯\n  Ctrl+c:cancel",
            6,
            2,
        );
        assert_eq!(prompt::inspect(&busy, Grok, false), Working);
        let typed = at(
            "  ╭──────────────────╮\n  │ ❯ Hi             │\n  │   again          │\n  ╰─ Grok · default ─╯",
            11,
            2,
        );
        assert_eq!(prompt::inspect(&typed, Grok, false), Typed);
        assert!(prompt::echoed(&typed, Grok, "Hi\nagain"));
        assert!(!prompt::echoed(&typed, Grok, "Hi"));
    }

    #[test]
    fn grok_suggestions_do_not_block_the_next_turn_or_confirm_a_paste() {
        let mut frame = at(
            "  ╭──────────────────╮\n  │ ❯ Next question  │\n  ╰─ Grok · default ─╯\n  Tab/→:accept suggestion  │  Shift+Tab:mode",
            6,
            1,
        );
        assert_eq!(prompt::inspect(&frame, Grok, false), Typed);
        for cell in &mut frame.rows[1][6..19] {
            cell.style.flags = togle_session::CellStyle::ITALIC;
        }
        assert!(prompt::open(&frame, Grok));
        assert_eq!(prompt::inspect(&frame, Grok, false), Ready);
        assert!(!prompt::echoed(&frame, Grok, "Next question"));
        frame.rows[1][6].style.flags = 0;
        assert!(!prompt::open(&frame, Grok));
        frame.rows[1][6].style.flags = togle_session::CellStyle::ITALIC;
        frame.rows.pop();
        assert!(!prompt::open(&frame, Grok));
    }

    #[test]
    fn agy_only_ignores_the_real_placeholder_and_handles_a_live_turn() {
        let mut hint = at(
            "─────────────────────\n> Auto mode: edits & safe commands auto-approved (shift+tab to cycle)\n─────────────────────\n? for shortcuts    auto · Gemini",
            2,
            1,
        );
        assert_eq!(prompt::inspect(&hint, Antigravity, false), Typed);
        hint.rows[1][2].style.foreground = ColorSource::Palette(8);
        assert_eq!(prompt::inspect(&hint, Antigravity, false), Ready);
        let ready = at(
            "  Do you want to proceed?\n─────────────────────\n>\n─────────────────────\n? for shortcuts    auto · Gemini",
            2,
            2,
        );
        assert_eq!(prompt::inspect(&ready, Antigravity, false), Ready);
        let busy = at(
            "⣷ Generating...\n─────────────────────\n>\n─────────────────────\nesc to cancel   auto · Gemini",
            2,
            2,
        );
        assert_eq!(prompt::inspect(&busy, Antigravity, false), Working);
        let typed = at(
            "─────────────────────\n> First\n  second\n─────────────────────\n        auto · Gemini",
            8,
            2,
        );
        assert_eq!(prompt::inspect(&typed, Antigravity, false), Typed);
        assert!(prompt::echoed(&typed, Antigravity, "First\nsecond"));
    }

    #[test]
    fn agy_finish_requires_the_exact_exit_command_even_in_the_picker() {
        let picker = |typed, selected| {
            at(
                &format!(
                    "────────────\n> {typed}\n────────────\n> {selected}  Exit the CLI\n  ↑/↓ Navigate · enter Select · tab Complete\nesc to cancel   auto · Gemini"
                ),
                7,
                1,
            )
        };
        let exit = picker("/exit", "/exit");
        assert_eq!(prompt::inspect(&exit, Antigravity, true), Typed);
        assert!(prompt::exit_command(&exit, Antigravity));
        assert!(!prompt::exit_command(
            &picker("/exit", "/export"),
            Antigravity
        ));
        assert!(!prompt::exit_command(
            &picker("/exit now", "/exit"),
            Antigravity
        ));
        let busy = at("────────────\n> /exit\n────────────\nesc to cancel", 7, 1);
        assert!(!prompt::exit_command(&busy, Antigravity));
    }

    #[test]
    fn the_chat_submit_key_needs_a_confirmed_paste_on_both_programs() {
        for provider in [Grok, Antigravity] {
            let input = prompt::paste("one\ntwo", provider, &[]).unwrap();
            assert_eq!(input.confirm, Some((provider, "one\ntwo".into())));
            assert_eq!(input.submit, b"\r");
            assert!(prompt::paste("/resume", provider, &[]).is_err());
            for text in [
                "Do you trust this folder?\n> Yes, I trust this folder\n  No",
                "Approve this command?\n❯ Allow once\n  Deny\nEnter to select",
                "Sign in with Google\n> Continue",
            ] {
                let choice = at(text, 2, 1);
                assert_eq!(prompt::inspect(&choice, provider, false), Waiting);
                assert!(!prompt::open(&choice, provider));
                assert!(!prompt::echoed(&choice, provider, "Continue"));
            }
            assert_eq!(
                prompt::need(&screen("> Yes, I trust this folder")),
                TerminalNeed::Approval
            );
            assert_ne!(prompt::inspect(&at("> ", 2, 0), provider, false), Ready);
            assert_ne!(
                prompt::inspect(&at("  │ ❯    │", 6, 0), provider, false),
                Ready
            );
        }
    }

    #[test]
    fn the_native_login_screens_require_the_person_in_terminal() {
        for (agent, text) in [
            (
                Antigravity,
                "Select login method:\n> 1. Continue with Google\n  2. Use enterprise SSO\n↑/↓ Navigate · Enter Select",
            ),
            (
                Grok,
                "Approve in your browser to finish signing in.\nClick to copy sign-in URL\nShow full URL\nWaiting for approval…\n\n\n\n\n\n\n\nCtrl+Q Quit",
            ),
        ] {
            let frame = screen(text);
            assert_eq!(prompt::inspect(&frame, agent, false), Waiting);
            assert_eq!(prompt::need(&frame), TerminalNeed::SignIn);
            assert!(!prompt::open(&frame, agent));
        }
    }

    #[test]
    fn folded_pastes_must_have_the_right_size() {
        let words = "first\nsecond\nthird";
        assert!(prompt::holds("[Pasted:3lines]", words, Grok, false));
        assert!(prompt::holds(
            "[Pasted text #1 +3 lines]",
            words,
            Antigravity,
            false
        ));
        assert!(!prompt::holds("[Pasted:8lines]", words, Grok, false));
        assert!(!prompt::holds(
            "[Pasted text #1 +4 lines]",
            words,
            Antigravity,
            false
        ));
        let pasted = |label| at(&format!("────────────\n> {label}\n────────────"), 2, 1);
        let first = pasted("[Pasted text #1 2413 chars]");
        let later = pasted("[Pasted text #12 413 chars]");
        let literal = "[Pasted text #1] is a label";
        assert!(prompt::echoed(&pasted(literal), Antigravity, literal));
        let long = "a".repeat(2413);
        let short = "a".repeat(413);
        assert!(prompt::echoed(&first, Antigravity, &long));
        assert!(!prompt::echoed(&first, Antigravity, &short));
        assert!(prompt::echoed(&later, Antigravity, &short));
        assert!(!prompt::echoed(&later, Antigravity, &long));
        assert!(!prompt::echoed(
            &pasted("[Pasted text #12413 chars]"),
            Antigravity,
            &long
        ));
    }
}
