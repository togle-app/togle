//! Web addresses on the screen: the ones a program set on its own words, and
//! the ones that are written out, also over rows that go on below.
use crate::Frame;
use std::ops::Range;
use togle_session::{CellStyle, TerminalMarks};
use url::Url;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Link {
    pub url: Url,
    /// The cells it covers, counted from the first one of the screen.
    pub cells: Range<usize>,
}

fn web(address: &str) -> Option<Url> {
    let url = Url::parse(address).ok()?;
    let known = matches!(url.scheme(), "https" | "http") && url.has_host();
    (known && url.username().is_empty() && url.password().is_none()).then_some(url)
}

/// The address at one cell.
pub(super) fn at(frame: &Frame, marks: &TerminalMarks, cell: usize) -> Option<Link> {
    let cols = frame.rows.first().map_or(0, Vec::len);
    if cols == 0 || cell >= cols * frame.rows.len() {
        return None;
    }
    let (row, col) = (cell / cols, cell % cols);
    // Older hosts can send both the link and the text of a concealed cell.
    let cells = &frame.rows[row];
    let hidden = |part: &crate::Cell| part.style.has(CellStyle::HIDDEN);
    if hidden(cells.get(col)?) {
        return None;
    }
    let set = marks
        .links
        .iter()
        .find(|link| usize::from(link.row) == row && (link.from..link.to).contains(&(col as u16)));
    if let Some(link) = set {
        let start = row * cols;
        // Underline only the visible part of an explicit link under the pointer.
        let mut from = col;
        let mut to = col + 1;
        while from > usize::from(link.from) && !hidden(&cells[from - 1]) {
            from -= 1;
        }
        while to < usize::from(link.to).min(cells.len()) && !hidden(&cells[to]) {
            to += 1;
        }
        return web(&link.url).map(|url| Link {
            url,
            cells: start + from..start + to,
        });
    }
    let goes_on = |row: usize| marks.wrapped.contains(&(row as u16));
    let (mut first, mut last) = (row, row);
    while first > 0 && goes_on(first - 1) {
        first -= 1;
    }
    while last + 1 < frame.rows.len() && goes_on(last) {
        last += 1;
    }
    // Each letter with its cell.
    let mut letters = Vec::new();
    for (y, cells) in frame.rows.iter().enumerate().take(last + 1).skip(first) {
        for (x, part) in cells.iter().enumerate() {
            let place = y * cols + x;
            if hidden(part) || part.text.is_empty() {
                letters.push((' ', place));
                continue;
            }
            letters.extend(part.text.chars().map(|letter| (letter, place)));
        }
    }
    written(&letters, cell)
}

fn written(letters: &[(char, usize)], cell: usize) -> Option<Link> {
    let here = letters.iter().position(|(_, place)| *place == cell)?;
    let inside = |c: char| !c.is_whitespace() && !"\"'!*(){}|\\^<>`".contains(c);
    let closes = |c: char| !c.is_whitespace() && !"\"':,.!?{}|\\^~[]`()<>".contains(c);
    let starts = |at: usize, words: &str| {
        let mut rest = letters[at..].iter();
        words
            .chars()
            .all(|c| rest.next().is_some_and(|(l, _)| l.eq_ignore_ascii_case(&c)))
    };
    let mut at = 0;
    while at <= here {
        if !starts(at, "https://") && !starts(at, "http://") {
            at += 1;
            continue;
        }
        let run = letters[at..].iter().take_while(|(c, _)| inside(*c)).count();
        let word = &letters[at..at + run];
        let end = word.iter().rposition(|(c, _)| closes(*c))? + 1;
        if here < at + end {
            let address: String = word[..end].iter().map(|(c, _)| *c).collect();
            let cells = word[0].1..word[end - 1].1 + 1;
            return web(&address).map(|url| Link { url, cells });
        }
        at += run.max(1);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cell, Rgb};
    use togle_session::TerminalLink;

    fn screen(rows: &[&str]) -> Frame {
        let cell = |letter: char| Cell {
            text: letter.into(),
            foreground: Rgb(255, 255, 255),
            background: Rgb(0, 0, 0),
            selected: false,
            style: Default::default(),
        };
        let row = |text: &&str| format!("{text:<20}").chars().map(cell).collect();
        Frame {
            rows: rows.iter().map(row).collect(),
            cursor: None,
            background: Rgb(0, 0, 0),
        }
    }

    fn address(frame: &Frame, marks: &TerminalMarks, row: usize, col: usize) -> Option<String> {
        at(frame, marks, row * 20 + col).map(|link| link.url.to_string())
    }

    #[test]
    fn written_addresses_end_before_punctuation_and_go_on_over_wrapped_rows() {
        let frame = screen(&[
            "see http://a.test/x.",
            "(HTTPS://b.test/y) z",
            "go https://c.test/ab",
            "cd?e=1, then stop",
            "https://d.test/12345",
            "next words",
        ]);
        let marks = TerminalMarks {
            wrapped: vec![2],
            ..Default::default()
        };
        let read = |row, col| address(&frame, &marks, row, col);
        assert_eq!(read(0, 4).as_deref(), Some("http://a.test/x"));
        assert_eq!(read(0, 18).as_deref(), Some("http://a.test/x"));
        assert_eq!((read(0, 0), read(0, 19)), (None, None));
        assert_eq!(read(1, 1).as_deref(), Some("https://b.test/y"));
        assert_eq!((read(1, 0), read(1, 17)), (None, None));
        for (row, col) in [(2, 3), (2, 19), (3, 0), (3, 5)] {
            assert_eq!(read(row, col).as_deref(), Some("https://c.test/abcd?e=1"));
        }
        assert_eq!(read(3, 6), None);
        // This row ends at the edge, but nothing goes on below it.
        assert_eq!(read(4, 0).as_deref(), Some("https://d.test/12345"));
        assert_eq!(read(5, 0), None);
        let link = at(&frame, &marks, 45).unwrap();
        assert_eq!(link.cells, 43..66);
    }

    #[test]
    fn concealed_cells_break_written_links_and_explicit_link_spans() {
        let mut frame = screen(&["https://a.test/token", "open here"]);
        let hidden = CellStyle::HIDDEN;
        for cell in &mut frame.rows[0][14..] {
            cell.style.flags = hidden;
        }
        frame.rows[1][4].style.flags = hidden;
        let marks = TerminalMarks {
            links: vec![TerminalLink {
                row: 1,
                from: 0,
                to: 9,
                url: "https://b.test/".into(),
            }],
            ..Default::default()
        };
        let prefix = at(&frame, &marks, 0).unwrap();
        assert_eq!(prefix.url.as_str(), "https://a.test/");
        assert_eq!(prefix.cells, 0..14);
        assert!(at(&frame, &marks, 15).is_none());
        assert_eq!(at(&frame, &marks, 22).unwrap().cells, 20..24);
        assert!(at(&frame, &marks, 24).is_none());
        assert_eq!(at(&frame, &marks, 26).unwrap().cells, 25..29);
        for cell in &mut frame.rows[0] {
            cell.style.flags = hidden;
        }
        assert!(at(&frame, &marks, 2).is_none());
        assert!(at(&frame, &marks, 22).is_some());
    }

    #[test]
    fn a_program_can_put_an_address_behind_its_words() {
        let frame = screen(&["open the page now"]);
        let link = |url: &str| TerminalMarks {
            links: vec![TerminalLink {
                row: 0,
                from: 5,
                to: 13,
                url: url.into(),
            }],
            ..Default::default()
        };
        let marks = link("https://example.test/a?b=1");
        assert_eq!(
            address(&frame, &marks, 0, 12).as_deref(),
            Some("https://example.test/a?b=1")
        );
        assert_eq!(address(&frame, &marks, 0, 13), None);
        for refused in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://me@bank.test/",
        ] {
            assert_eq!(address(&frame, &link(refused), 0, 6), None);
        }
    }
}
