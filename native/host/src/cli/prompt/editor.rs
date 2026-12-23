//! The program's own input box at the foot of its screen. Earlier messages,
//! lists and questions start with the same mark. Only the box itself, between
//! the lines the program draws around it, says what is typed now.
//! The shapes follow the original's claude-editor.ts and codex-editor.ts.
use super::{Provider, hermes, rows};
use std::ops::Range;
use togle_session::{Cell, CellStyle, Frame};

/// What is typed in the box, without white space. None if no box can be told
/// from other text, for example while a question takes its place.
pub(in crate::cli) fn draft(frame: &Frame, provider: Provider) -> Option<String> {
    let lines = rows(frame);
    let (col, row) = frame
        .cursor
        .map(|(col, row)| (usize::from(col), usize::from(row)))?;
    let place = match provider {
        Provider::Claude => claude(&lines),
        Provider::Codex => codex(frame, &lines, (col, row)),
        Provider::Hermes => hermes::place(&lines),
    }
    .filter(|place| place.contains(&row))?;
    let first = frame.rows.get(place.start)?;
    let mark = first
        .iter()
        .position(|cell| matches!(cell.text.as_str(), "❯" | "›"))?;
    let typed = &first[mark + 1..];
    if place.len() == 1 && suggestion(typed) {
        return Some(String::new());
    }
    let mut text: String = typed.iter().map(|cell| cell.text.as_str()).collect();
    text.extend(lines[place.start + 1..place.end].iter().map(String::as_str));
    Some(compact(&text))
}

/// Whether this is the message. The programs shorten a long paste to a label.
pub(in crate::cli) fn holds(draft: &str, message: &str, provider: Provider) -> bool {
    let label = |start| {
        draft
            .strip_prefix(start)
            .and_then(|rest| rest.strip_suffix(']'))
            .is_some_and(|rest| !rest.contains('['))
    };
    !draft.is_empty()
        && (draft == compact(message)
            || match provider {
                Provider::Claude => label("[Pastedtext#"),
                Provider::Codex => label("[PastedContent"),
                Provider::Hermes => hermes::shortened(draft, message),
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
    faint(first) || first.style.has(CellStyle::INVERSE) && letters.next().is_some_and(faint)
}

fn divider(line: &str, least: usize) -> bool {
    let line = line.trim();
    line.chars().count() >= least && line.chars().all(|c| c == '─')
}

/// ────────────
/// ❯ words
/// ────────────
///   ⏵⏵ accept edits on (shift+tab to cycle) · esc to interrupt
fn claude(lines: &[String]) -> Option<Range<usize>> {
    let last = last_row(lines)?;
    // A status line of the person's own can add a row or two at the foot.
    let bottom = (last.saturating_sub(3)..last)
        .rev()
        .find(|&row| divider(&lines[row], 8))?;
    let foot = lines[bottom + 1..=last].join("\n").to_lowercase();
    if ["enter to ", "esc to cancel"]
        .iter()
        .any(|s| foot.contains(s))
        || !foot.lines().map(str::trim).any(|line| {
            line.starts_with(['⏵', '⏸'])
                || line.starts_with("? for shortcuts")
                || line.starts_with("esc to interrupt")
        })
    {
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
