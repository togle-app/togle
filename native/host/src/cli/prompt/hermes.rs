//! Hermes processes a bracketed paste and an immediately following Enter
//! as one paste. Wait until its ready editor echoes this message. For large
//! pastes the TUI replaces the text with a line count and both ends.
use super::{editor::compact, rows};
use std::ops::Range;
use togle_session::Frame;

pub(super) fn echoed(frame: &Frame, expected: &str) -> bool {
    let Some((col, row)) = frame.cursor else {
        return false;
    };
    let row = usize::from(row);
    let Some(last) = frame.rows.get(row) else {
        return false;
    };
    if usize::from(col) > last.len()
        || last[usize::from(col)..]
            .iter()
            .any(|cell| !cell.text.trim().is_empty())
    {
        return false;
    }
    let lines = rows(frame);
    if lines[row + 1..].iter().any(|s| !s.trim().is_empty()) {
        return false;
    }
    editor(&lines[..=row], expected)
}

pub(super) fn ready(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with('─') && line.trim_start_matches(['─', ' ']).starts_with("ready │")
}

/// The editor is the last thing on the screen, under a line with the state
/// and the model. That line says more than "ready" while a turn runs.
pub(super) fn place(lines: &[String]) -> Option<Range<usize>> {
    let last = lines.iter().rposition(|line| !line.trim().is_empty())?;
    let state = lines[..last]
        .iter()
        .rposition(|line| line.trim_start().starts_with('─') && line.contains('│'))?;
    lines[state + 1]
        .trim_start()
        .starts_with('❯')
        .then_some(state + 1..last + 1)
}

fn editor(lines: &[String], expected: &str) -> bool {
    let Some(footer) = lines.iter().rposition(|line| ready(line)) else {
        return false;
    };
    let [first, rest @ ..] = &lines[footer + 1..] else {
        return false;
    };
    let Some(body) = first.trim_start().strip_prefix('❯') else {
        return false;
    };
    // Rendering inserts indentation, wide-cell spacers and soft wraps.
    let shown = compact(&format!("{body}{}", rest.concat()));
    let wanted = compact(expected);
    if wanted.is_empty() {
        return false;
    }
    wanted == shown || shortened(&shown, expected)
}

pub(super) fn shortened(shown: &str, expected: &str) -> bool {
    let wanted = compact(expected);
    let Some(preview) = shown.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) else {
        return false;
    };
    let separator = format!(
        "..[{}lines]..",
        expected.trim_end_matches('\n').split('\n').count()
    );
    let Some((head, tail)) = preview.split_once(&separator) else {
        return false;
    };
    !head.is_empty()
        && !tail.is_empty()
        && wanted.starts_with(head)
        && wanted.ends_with(tail)
        && head.len() + tail.len() <= wanted.len()
}

#[cfg(test)]
mod tests {
    use super::editor;

    fn matches(lines: &[&str], expected: &str) -> bool {
        let mut editor = vec![" ─ ready │ model │ voice off".to_owned()];
        editor.extend(lines.iter().map(|s| s.to_string()));
        super::editor(&editor, expected)
    }

    #[test]
    fn submit_waits_for_the_whole_multiline_editor() {
        assert!(matches(&[" ❯ one", "   two"], "one\ntwo"));
        assert!(!matches(&[" ❯ one", "   two"], "two"));
        assert!(!matches(&[" ❯ one"], "one\ntwo"));
        assert!(!matches(
            &[" ❯ one", "   two", "Enter to confirm"],
            "one\ntwo"
        ));
        assert!(!matches(&[" ❯ one", "   two"], "one\ntwox"));
        assert!(!editor(&[" ❯ two".to_string()], "two"));
    }

    #[test]
    fn compact_paste_requires_both_ends_and_the_right_line_count() {
        let text = "abc\n".repeat(15);
        let tip = " ❯ [[ abc abc abc abc.. [15 lines] .. abc abc abc abc abc abc abc ]]";
        assert!(matches(&[tip], &text));
        assert!(!matches(&[tip], &"abc\n".repeat(14)));
        assert!(!matches(&[tip], &text.replacen("abc", "def", 1)));
        assert!(!matches(&[tip], &(text.trim_end().to_owned() + "z")));
        assert!(matches(
            &[" ❯ [[ aaaaaaaaaaaaaaaa.. [1 lines] .. aaaaaaaaaaaaaaaaaaaaaaaaaaaa ]]"],
            &"a".repeat(4000)
        ));
    }
}
