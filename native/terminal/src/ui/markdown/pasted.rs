//! Tables that lost their line breaks on the way into a saved message.

/// Some terminals save a pasted table on one line. Its divider and outer
/// pipes still mark every row. Anything less certain stays as it was typed.
pub(super) fn restore(text: &str) -> Option<String> {
    if text.contains(['\r', '\n', '`']) {
        return None;
    }
    let mut cells = vec![String::new()];
    let mut escaped = false;
    for ch in text.chars() {
        if ch == '|' && !escaped {
            cells.push(String::new());
        } else {
            cells.last_mut()?.push(ch);
        }
        escaped = ch == '\\';
    }
    let divider = |cell: &String| {
        let dashes = cell.trim();
        let dashes = dashes.strip_prefix(':').unwrap_or(dashes);
        let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
        dashes.len() >= 3 && dashes.bytes().all(|b| b == b'-')
    };
    let gap = |cell: &String| !cell.is_empty() && cell.chars().all(|ch| ch == ' ' || ch == '\t');
    let first = cells.iter().position(divider)?;
    let columns = cells[first..]
        .iter()
        .take_while(|cell| divider(cell))
        .count();
    // The words before, the header cells and one gap explain every pipe.
    if columns < 2 || first != columns + 2 || !gap(&cells[first - 1]) {
        return None;
    }
    let row = |start: usize| format!("|{}|", cells[start..start + columns].join("|"));
    let mut rows = vec![row(1), row(first)];
    let mut next = first + columns;
    while next + columns + 1 < cells.len() && gap(&cells[next]) {
        rows.push(row(next + 1));
        next += columns + 1;
    }
    if rows.len() < 3 || next != cells.len() - 1 {
        return None;
    }
    let parts = [cells[0].trim(), &rows.join("\n"), cells[next].trim()];
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    Some(parts.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_table_on_one_line_gets_its_rows_back() {
        let saved = "Compare these | A | B | |---|:---:| | 1 | 2 | | 3 | 4 | Which is right?";
        assert_eq!(
            restore(saved).as_deref(),
            Some(
                "Compare these\n\n| A | B |\n|---|:---:|\n| 1 | 2 |\n| 3 | 4 |\n\nWhich is right?"
            )
        );
        for other in [
            "a | b | c",
            "Run `x | --- | y`",
            "| A | B | |---|---| | 1 |",
            "| A | B |\n|---|---|\n| 1 | 2 |",
        ] {
            assert_eq!(restore(other), None, "{other}");
        }
    }
}
