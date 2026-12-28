//! The program's own input box at the foot of its screen. Earlier messages,
//! lists and questions start with the same mark. Only the box itself, between
//! the lines the program draws around it, says what is typed now.
use super::{Provider, hermes, rows};
use std::ops::Range;
use togle_session::{Cell, CellStyle, Frame};

/// The rows of the box.
fn place(frame: &Frame, lines: &[String], provider: Provider) -> Option<Range<usize>> {
    match provider {
        Provider::Claude => claude(lines),
        Provider::Codex => {
            let (col, row) = frame.cursor?;
            codex(frame, lines, (usize::from(col), usize::from(row)))
        }
        Provider::Hermes => hermes::place(lines),
        Provider::Grok | Provider::Antigravity => None,
    }
}

/// What is typed in the box, with whitespace removed except where it
/// separates numbers in a paste label. None if a question replaces the box.
pub(in crate::cli) fn draft(frame: &Frame, provider: Provider) -> Option<String> {
    let lines = rows(frame);
    if provider.interactive_only() {
        return super::interactive::draft(frame, &lines, provider);
    }
    let place = place(frame, &lines, provider)?;
    // Claude Code can hide the cursor and draw one of its own.
    match frame.cursor {
        Some((_, row)) if place.contains(&usize::from(row)) => {}
        None if provider == Provider::Claude => {}
        _ => return None,
    }
    let first = frame.rows.get(place.start)?;
    let mark = first
        .iter()
        .position(|cell| matches!(cell.text.as_str(), "❯" | "›"))?;
    let typed = &first[mark + 1..];
    if place.len() == 1 && suggestion(typed) {
        return Some(String::new());
    }
    // Codex adds a dim scroll indicator at the far right of the first
    // visible row when the editor clips the beginning of a paste. An arrow
    // in the person's words, or a down arrow after the cursor, is significant.
    let typed = match typed.split_last() {
        Some((cell, rest))
            if provider == Provider::Codex
                && place.len() > 1
                && cell.text == "↑"
                && cell.style.has(CellStyle::FAINT) =>
        {
            rest
        }
        _ => typed,
    };
    let mut text: String = typed.iter().map(|cell| cell.text.as_str()).collect();
    text.extend(lines[place.start + 1..place.end].iter().map(String::as_str));
    Some(compact(&text))
}

/// Whether this is the message. The programs shorten a long paste to a label.
pub(in crate::cli) fn holds(
    draft: &str,
    message: &str,
    provider: Provider,
    question: bool,
) -> bool {
    let label = |start| {
        draft
            .strip_prefix(start)
            .and_then(|rest| rest.strip_suffix(']'))
            .is_some_and(|rest| !rest.contains('['))
    };
    let expected = compact(message);
    !draft.is_empty()
        && (draft == expected
            || provider == Provider::Antigravity && draft == message.trim()
            || match provider {
                Provider::Claude => label("[Pastedtext#"),
                Provider::Codex => {
                    // Codex scrolls the beginning of a wrapped reply out of
                    // its editor. Only a structured answer to a live card can
                    // use this path. Every visible character must match, with
                    // both the complete item id and the answer still in view.
                    label("[PastedContent")
                        || question
                            && draft.contains(r#""questionItemId":"#)
                            && draft.contains(r#""answer":"#)
                            && expected.ends_with(draft)
                }
                Provider::Hermes => hermes::shortened(draft, message),
                Provider::Grok | Provider::Antigravity => {
                    super::interactive::shortened(draft, message, provider)
                }
            })
}

pub(super) fn compact(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The programs draw a suggestion faintly, as they never draw typed text. The
/// cursor can cover its first letter.
fn suggestion(cells: &[Cell]) -> bool {
    let mut letters = cells.iter().filter(|cell| !cell.text.trim().is_empty());
    let faint = |cell: &Cell| cell.style.has(CellStyle::FAINT);
    let Some(first) = letters.next() else {
        return true;
    };
    (faint(first) || first.style.has(CellStyle::INVERSE) && letters.next().is_some_and(faint))
        && letters.all(faint)
}

fn divider(line: &str, least: usize) -> bool {
    let line = line.trim();
    line.chars().count() >= least && line.chars().all(|c| c == '─')
}

/// Whether the program says next to its box that a turn runs. "Esc to
/// interrupt" leaves the foot of the screen while someone types, and long words
/// or a list of helpers can push it away. The line over the box stays.
pub(in crate::cli) fn works(frame: &Frame, provider: Provider) -> bool {
    let lines = rows(frame);
    let Some(place) = place(frame, &lines, provider) else {
        return false;
    };
    // Between that line and the upper edge of the box are a tip, the plan and
    // what waits.
    let mut above = lines[..place.start.saturating_sub(1)]
        .iter()
        .rev()
        .filter(|line| !blank(line) && !line.starts_with(' '));
    // No conversation is under the box.
    let under = lines.iter().skip(place.end + 1).take(FOOT);
    let under = under
        .map(|line| line.to_lowercase())
        .any(|line| line.contains("esc to interrupt"));
    match provider {
        Provider::Claude => {
            under
                || above
                    .find(|line| !line.starts_with(['❯', '>']))
                    .is_some_and(|line| turns(line))
        }
        // • Working (1m 12s • esc to interrupt)
        Provider::Codex => {
            under
                || above.take(3).any(|line| {
                    line.starts_with(['•', '◦'])
                        && line.to_lowercase().contains("esc to interrupt)")
                })
        }
        Provider::Hermes | Provider::Grok | Provider::Antigravity => false,
    }
}

/// ✢ Churning… (32m 48s · ↓ 64.3k tokens · thought for 4s)
/// The line of a finished turn has the same mark: ✻ Churned for 32m 48s
fn turns(line: &str) -> bool {
    let mut letters = line.chars();
    let (Some(mark), Some(' ')) = (letters.next(), letters.next()) else {
        return false;
    };
    let Some((doing, rest)) = letters.as_str().split_once('…') else {
        return false;
    };
    match mark {
        '·' | '✢' | '✳' | '✶' | '✻' | '✽' | '*' => doing
            .split_once(" for ")
            .is_none_or(|(_, time)| !duration(time)),
        // Without motion it is the mark that also starts every answer.
        '●' | '⏺' => rest.strip_prefix(" (").is_some_and(duration),
        _ => false,
    }
}

/// 32m 48s
fn duration(text: &str) -> bool {
    let unit = text.trim_start_matches(|letter: char| letter.is_ascii_digit());
    let mut letters = unit.chars();
    unit.len() < text.len()
        && matches!(letters.next(), Some('s' | 'm' | 'h' | 'd'))
        && !letters.next().is_some_and(char::is_alphanumeric)
}

/// A status line of the person's own can add a row or two under the box.
const FOOT: usize = 3;
/// Claude Code lists its helper agents under that.
const HELPERS: usize = 24;

/// ────────────
/// ❯ words
/// ────────────
///   ⏵⏵ accept edits on (shift+tab to cycle) · esc to interrupt
///
///   ● main
///   ○ fork  Reading the manual                    29s · ↓ 4.1k tokens
fn claude(lines: &[String]) -> Option<Range<usize>> {
    let last = last_row(lines)?;
    let bottom = (last.saturating_sub(FOOT + HELPERS)..=last)
        .rev()
        .find(|&row| divider(&lines[row], 8))?;
    let foot = lines[bottom + 1..=last]
        .iter()
        .take(FOOT)
        .map(|line| line.to_lowercase())
        .collect::<Vec<_>>();
    let asks = |line: &String| line.contains("enter to ") || line.contains("esc to cancel");
    let names_mode = |line: &String| {
        let line = line.trim();
        line.starts_with(['⏵', '⏸'])
            || line.starts_with("? for shortcuts")
            || line.starts_with("esc to interrupt")
    };
    // In the plain mode that row goes away while someone types.
    if foot.iter().any(asks) || bottom < last && !foot.iter().any(names_mode) {
        return None;
    }
    let width = lines[bottom].trim().chars().count();
    // The upper line can carry the session's title.
    let titled = |line: &str| {
        let line = line.trim();
        line.starts_with('─') && line.ends_with('─') && line.contains(' ')
    };
    let top = (0..bottom)
        .rev()
        .find(|&row| divider(&lines[row], 8) || titled(&lines[row]))?;
    (lines[top].trim().chars().count() == width
        && top + 1 < bottom
        && lines[top + 1].trim_start().starts_with('❯'))
    .then_some(top + 1..bottom)
}

/// The only row of that box, also while a list of commands is under it.
pub(super) fn claude_line(lines: &[String]) -> Option<usize> {
    let edge = |row: usize| lines.get(row).is_some_and(|line| divider(line, 8));
    (1..lines.len())
        .rev()
        .find(|&row| lines[row].trim_start().starts_with('❯') && edge(row - 1) && edge(row + 1))
}

/// The box between two lines, or a bold mark between blank rows.
fn codex(frame: &Frame, lines: &[String], (col, row): (usize, usize)) -> Option<Range<usize>> {
    let last = last_row(lines)?;
    let foot = format!("{} {}", lines[last.saturating_sub(1)], lines[last]).to_lowercase();
    if ["enter submit", "enter to ", "esc to cancel", "f fork"]
        .iter()
        .any(|choice| foot.contains(choice))
    {
        return None;
    }
    let marked = |row: usize| {
        lines
            .get(row)
            .is_some_and(|line| line.trim_start().starts_with('›'))
    };
    if let Some(bottom) = (row + 1..=last)
        .rev()
        .take(7)
        .find(|&at| divider(&lines[at], 4))
    {
        let top = (0..row).rev().find(|&at| divider(&lines[at], 4))?;
        return marked(top + 1).then_some(top + 1..bottom);
    }
    let indented = |line: &str| line.starts_with("  ");
    let mut bottom = lines.len().checked_sub(3)?;
    while bottom > row
        && bottom + 5 > lines.len()
        && indented(&lines[bottom])
        && !blank(&lines[bottom])
    {
        bottom -= 1;
    }
    if row >= bottom || col < 2 || !blank(&lines[bottom]) {
        return None;
    }
    let status = &lines[bottom + 1];
    if !(indented(status) && status.contains(" · "))
        && !lines[lines.len() - 1]
            .trim_end()
            .ends_with("? for shortcuts")
    {
        return None;
    }
    let first = (0..=row)
        .rev()
        .take_while(|&at| blank(&lines[at]) || indented(&lines[at]) || lines[at].starts_with('›'))
        .find(|&at| lines[at].starts_with('›'))?;
    (first > 0
        && blank(&lines[first - 1])
        && frame.rows[first]
            .first()
            .is_some_and(|cell| cell.style.has(CellStyle::BOLD)))
    .then_some(first..bottom)
}

fn blank(line: &str) -> bool {
    line.trim().is_empty()
}

fn last_row(lines: &[String]) -> Option<usize> {
    lines.iter().rposition(|line| !blank(line))
}

#[cfg(test)]
mod tests {
    use super::super::{Prompt, exit_command, inspect, open};
    use super::*;
    use crate::cli::scripted::screen;

    const RULE: &str = "────────────────────────────────────────";
    const AUTO: &str = "  ⏵⏵ auto mode on (shift+tab to cycle)";

    #[test]
    fn a_blank_first_row_does_not_hide_a_wrapped_draft() {
        for (marker, provider) in [('❯', Provider::Claude), ('›', Provider::Codex)] {
            let first = format!("{marker} ");
            let mut text = frame(&[RULE, &first, "  unfinished", RULE, AUTO], marker);
            text.cursor = Some((2, 1));
            assert_eq!(inspect(&text, provider, false), Prompt::Typed);
            assert!(!open(&text, provider));
        }
    }

    #[test]
    #[cfg(feature = "geni-api")]
    fn a_wrapped_wake_is_checked_against_the_entire_editor() {
        use crate::cli::{partner::WAKE, prompt::echoes_reminder};
        for (marker, provider) in [('❯', Provider::Claude), ('›', Provider::Codex)] {
            let first = format!("{marker} Togle: new agent messages.");
            let second = "  Read them with check_messages.";
            let mut text = frame(&[RULE, &first, second, RULE, AUTO], marker);
            text.cursor = Some((second.len() as u16, 2));
            assert_eq!(inspect(&text, provider, false), Prompt::Typed);
            assert!(echoes_reminder(&text, provider, WAKE));
            for changed in [
                "  Read them",
                "  Read them with check_messages. And mine.",
                "  Send it",
            ] {
                let mut text = frame(&[RULE, &first, changed, RULE, AUTO], marker);
                text.cursor = Some((changed.len() as u16, 2));
                assert!(!echoes_reminder(&text, provider, WAKE));
            }
            for short in ["[Pasted text #1]", "[Pasted Content 1]"] {
                let row = format!("{marker} {short}");
                let text = frame(&[RULE, &row, RULE, AUTO], marker);
                assert!(!echoes_reminder(&text, provider, WAKE));
            }
        }
    }

    #[test]
    fn a_parked_claude_cursor_requires_a_recognized_empty_box() {
        let mut text = frame(&[RULE, "❯ ", RULE, AUTO], '❯');
        text.cursor = Some((0, 1));
        assert_eq!(inspect(&text, Provider::Claude, false), Prompt::Ready);
        assert_ne!(inspect(&text, Provider::Claude, true), Prompt::Ready);
        for words in [
            "❯ ",
            "Password:\n❯ ",
            "Enter your password\n❯ ",
            "Enter to confirm\n❯ ",
            "Enter your passphrase:\n❯ ",
        ] {
            let mut text = screen(words);
            let row = text.rows.len() as u16 - 1;
            text.cursor = Some((if row == 0 { 0 } else { 2 }, row));
            assert_ne!(
                inspect(&text, Provider::Claude, false),
                Prompt::Ready,
                "{words}"
            );
        }
    }

    #[test]
    fn partially_dimmed_text_is_not_a_suggestion() {
        let mut text = frame(&[RULE, "❯ Try more", RULE, AUTO], '❯');
        text.rows[1][2].style.flags = CellStyle::FAINT;
        assert!(!open(&text, Provider::Claude));
        assert_eq!(inspect(&text, Provider::Claude, false), Prompt::Typed);
    }

    /// These rows, with the cursor after what is typed in the box.
    fn frame(rows: &[&str], marker: char) -> Frame {
        let mut frame = screen(&rows.join("\n"));
        let row = rows.iter().rposition(|row| row.starts_with(marker));
        let row = row.expect("a box");
        let col = rows[row].chars().count().max(2);
        frame.cursor = Some((col as u16, row as u16));
        frame
    }

    fn claude_shows(rows: &[&str]) -> Prompt {
        inspect(&frame(rows, '❯'), Provider::Claude, false)
    }

    #[test]
    fn claude_works_on_while_someone_types_and_helpers_run() {
        let line = "✢ Churning… (32m 48s · ↓ 64.3k tokens)";
        let tip = "  ⎿  Tip: Use /btw to ask a side question";
        let helpers = |count: usize| {
            let mut rows = vec!["", "  ● main"];
            rows.extend(vec![
                "  ○ fork  Do you want to read it?     29m 40s · ↓ 1k tokens";
                count
            ]);
            rows
        };
        let shown = |above: &[&'static str], typed: &'static str, below: &[&'static str]| {
            let rows = [above, &["", RULE, typed, RULE], below].concat();
            (
                claude_shows(&rows),
                open(&frame(&rows, '❯'), Provider::Claude),
            )
        };
        let below = [&[AUTO][..], &helpers(4)].concat();
        assert_eq!(
            shown(&[line, tip], "❯ half a th", &below),
            (Prompt::Working, false)
        );
        // Its list can be longer than what is read as the foot of the screen.
        let below = [&[AUTO][..], &helpers(12)].concat();
        assert_eq!(shown(&[line, tip], "❯ ", &below), (Prompt::Working, true));
        assert_eq!(shown(&["● Done."], "❯ ", &below), (Prompt::Ready, true));
        // In the plain mode the row under the box is gone.
        assert_eq!(shown(&[line], "❯ half a th", &[]), (Prompt::Working, false));
        for line in [
            "· Waiting for 3 agents…",
            "* Germinating… (1m 3s · ↓ 2.2k tokens · thought for 5s)",
            "● Churning… (48s · ↓ 1k tokens)",
        ] {
            let plan = "  ⎿  ☐ Check the numbers";
            let now = shown(&[line, plan, "", "❯ And then this"], "❯ half", &[AUTO]);
            assert_eq!(now.0, Prompt::Working, "{line}");
        }
        for line in [
            "✻ Churned for 32m 48s",
            "✻ Worked for 3s · 2 commands still running…",
            "● Running 1 command…",
            "● Reading… (3 of 5 pages)",
            "● Do you want to keep it?",
            "● Press esc to interrupt it, or keep working (slowly).",
        ] {
            assert_eq!(shown(&[line], "❯ ", &[AUTO]).0, Prompt::Ready, "{line}");
            let typed = shown(&[line], "❯ half a th", &[AUTO]);
            assert_eq!(typed, (Prompt::Typed, false), "{line}");
        }
    }

    #[test]
    fn claude_can_draw_a_cursor_of_its_own() {
        let shown = |rows: &[&str]| {
            let mut frame = frame(rows, '❯');
            frame.cursor = None;
            let state = inspect(&frame, Provider::Claude, false);
            (state, open(&frame, Provider::Claude))
        };
        let box_with = |typed| ["● Done.", "", RULE, typed, RULE, AUTO];
        assert_eq!(shown(&box_with("❯ ")), (Prompt::Ready, true));
        assert_eq!(shown(&box_with("❯ half a th")), (Prompt::Typed, false));
        let line = "✢ Churning… (32m 48s · ↓ 64.3k tokens)";
        let works = [line, "", RULE, "❯ ", RULE, AUTO];
        assert_eq!(shown(&works), (Prompt::Working, true));
        // A list of commands takes the place of the row under the box.
        let exit = |typed, below| {
            let rows = ["● Done.", "", RULE, typed, RULE, below];
            exit_command(&screen(&rows.join("\n")), Provider::Claude)
        };
        assert!(exit("❯ /exit", "  /exit       Exit the CLI"));
        assert!(!exit("❯ /export", "  /export     Save the conversation"));
        assert!(!exit("❯ ", "❯ /exit"));
        // A page of its own has the same mark, and no box.
        let page = [
            RULE,
            "  Make this the default?",
            "",
            "  ❯ Yes",
            "    No",
            "",
            "  enter to confirm · esc to decline",
        ];
        let mut frame = screen(&page.join("\n"));
        assert_eq!(inspect(&frame, Provider::Claude, false), Prompt::Waiting);
        assert!(!open(&frame, Provider::Claude));
        // The other programs always show theirs in the box.
        frame = screen(&box_with("❯ ").join("\n"));
        assert!(!open(&frame, Provider::Hermes));
    }

    #[test]
    fn a_title_in_the_upper_edge_hides_nothing() {
        let title = "──────────────────────── Weekly plan ───";
        assert_eq!(title.chars().count(), RULE.chars().count());
        let line = "✳ Sorting… (3s)";
        assert_eq!(
            claude_shows(&[line, "", title, "❯ half", RULE, AUTO]),
            Prompt::Working
        );
    }

    #[test]
    fn a_question_in_place_of_the_box_still_waits() {
        for rows in [
            &[
                "Do you want to proceed?",
                "❯ 1. Yes",
                "  2. No",
                "Esc to cancel",
            ][..],
            &[
                RULE,
                " Color",
                "Which one?",
                "❯ 1. Blue",
                RULE,
                "Enter to select",
            ],
            &[
                "✢ Churning… (3s)",
                RULE,
                "❯ 1. Yes, proceed",
                RULE,
                "Esc to cancel",
            ],
        ] {
            assert_eq!(claude_shows(rows), Prompt::Waiting, "{rows:?}");
        }
    }

    #[test]
    fn codex_scroll_marks_and_typed_arrows_are_distinct() {
        let mut editor = screen("──────────\n› last ↑\n  line\n──────────");
        editor.cursor = Some((6, 2));
        let text = |frame: &Frame| draft(frame, Provider::Codex).unwrap();
        assert_eq!(text(&editor), "last↑line");
        let row = &mut editor.rows[1];
        let marker = row.last_mut().unwrap();
        marker.text = "↑".into();
        assert_eq!(text(&editor), "last↑↑line");
        editor.rows[1].last_mut().unwrap().style.flags = CellStyle::FAINT;
        assert_eq!(text(&editor), "last↑line");
        editor.rows[1].last_mut().unwrap().text = "↓".into();
        assert_eq!(text(&editor), "last↑↓line");
    }

    #[test]
    fn a_clipped_reply_must_show_the_right_question_and_answer() {
        let end = r#""questionItemId":"[\"request_user_input_async\",\"call_one\",0]","answer":"Yes"}]</send_user_message_question_reply>"#;
        let message =
            format!(r#"<send_user_message_question_reply>[{{"question":"Continue?",{end}"#);
        let matches = |draft: &str| holds(draft, &message, Provider::Codex, true);
        assert!(matches(end));
        assert!(matches(&message));
        assert!(!matches(&end.replace("Yes", "No")));
        assert!(!matches(&end.replace("call_one", "call_two")));
        assert!(!matches(&end.replace(",0]", ",1]")));
        assert!(!matches(&end[end.find("\"answer\"").unwrap()..]));
        assert!(!matches(&format!("extra{end}")));
        assert!(!holds(end, &message, Provider::Codex, false));
        assert!(!holds(end, &message, Provider::Claude, true));
    }

    #[test]
    fn codex_works_on_over_long_words_in_its_box() {
        let long = ["› One", "  two", "  three", "  four", "  five", "  six"];
        let shows = |above: &[&'static str], typed: &[&'static str]| {
            let below = ["", "  gpt-5.1-codex · D:\\plan", " "];
            let rows = [above, &[""], typed, &below[..]].concat();
            let mut frame = frame(&rows, '›');
            let first = usize::from(frame.cursor.unwrap().1);
            frame.rows[first][0].style.flags = CellStyle::BOLD;
            inspect(&frame, Provider::Codex, true)
        };
        let line = "• Working (1m 12s • esc to interrupt) · 1 terminal running";
        assert_eq!(
            shows(&[line, "", "  ↳ And then this"], &long),
            Prompt::Working
        );
        assert_eq!(shows(&["• Finished."], &long), Prompt::Typed);
        assert_eq!(shows(&["• Finished."], &["› "]), Prompt::Ready);
        let answer = "• Press esc to interrupt it, or keep working (slowly).";
        assert_eq!(shows(&[answer], &["› "]), Prompt::Ready);
        assert_eq!(shows(&[answer], &["› half a th"]), Prompt::Typed);
    }
}
