//! Web addresses on the screen: the ones a program set on its own words, and
//! the ones that are written out, also over rows that go on below.
use crate::{Cell, Frame};
use egui::{Event, PointerButton, Pos2, Response};
use std::{borrow::Cow, ops::Range};
use togle_session::{CellStyle, TerminalLink, TerminalMarks};
use url::Url;

const MAX_ADDRESS: usize = 8192;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Link {
    pub url: Url,
    /// The cells it covers, counted from the first one of the screen.
    pub cells: Range<usize>,
}

/// A press on an address belongs to the window even if a redraw removes
/// that address before release. Never forward either half to the program.
#[derive(Default)]
pub struct LinkAction {
    pub claimed: bool,
    pub opened: Option<String>,
}

#[derive(Clone, Default)]
struct Click {
    pressed: Option<Link>,
    last: Option<Range<usize>>,
}

impl LinkAction {
    pub(super) fn desktop(
        &mut self,
        response: &Response,
        hit: impl Fn(Pos2) -> Option<Link>,
        allow: bool,
    ) -> Option<Link> {
        let clicked = response.clicked_by(PointerButton::Primary);
        let (press, cancel) = response.ctx.input(|input| {
            let press = input.events.iter().rev().find_map(|event| match event {
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers,
                } => Some((*pos, modifiers.shift)),
                _ => None,
            });
            let cancel = !input.focused
                || input.multi_touch().is_some()
                || input.pointer.is_decidedly_dragging()
                || input.events.iter().any(|event| {
                    matches!(
                        event,
                        Event::Touch {
                            phase: egui::TouchPhase::Cancel,
                            ..
                        }
                    )
                });
            (press, cancel)
        });
        let key = response.id.with("terminal-link");
        if cancel || !response.enabled() || response.dragged() {
            response.ctx.data_mut(|data| data.remove::<Click>(key));
            return None;
        }
        let point = if clicked {
            response.interact_pointer_pos()
        } else {
            response.hover_pos()
        };
        let link = point.and_then(&hit);
        if press.is_some() || clicked {
            let anchor = press.and_then(|(at, shift)| {
                if shift || (!clicked && !response.is_pointer_button_down_on()) {
                    None
                } else if point == Some(at) {
                    link.clone()
                } else {
                    hit(at)
                }
            });
            let repeated = response.double_clicked() || response.triple_clicked();
            response.ctx.data_mut(|data| {
                let state = data.get_temp_mut_or_default::<Click>(key);
                if press.is_some() {
                    self.claimed = anchor.is_some();
                    state.pressed = anchor;
                }
                if clicked {
                    self.claimed |= state.pressed.is_some() || link.is_some();
                    if state.pressed.take() == link
                        && allow
                        && let Some(link) = &link
                    {
                        if !repeated || state.last.as_ref() != Some(&link.cells) {
                            self.opened = Some(link.url.to_string());
                        }
                        state.last = Some(link.cells.clone());
                    } else {
                        state.last = None;
                    }
                }
            });
        }
        if link.is_some() {
            response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        link
    }
}

fn web(address: &str) -> Option<Url> {
    let (scheme, rest) = address.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if address.len() > MAX_ADDRESS
        || !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || authority.is_empty()
        || authority.contains('@')
        || address.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '\\' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return None;
    }
    let url = Url::parse(address).ok()?;
    let known = matches!(url.scheme(), "https" | "http") && url.has_host();
    (known && url.username().is_empty() && url.password().is_none()).then_some(url)
}

/// An unconfirmed edit in one of the `typed` rows can't supply any part of an address, including the
/// whitespace that would terminate it in the middle of a soft wrap.
pub(super) fn at(
    frame: &Frame,
    marks: &TerminalMarks,
    cell: usize,
    typed: &[usize],
) -> Option<Link> {
    let cols = frame.rows.first().map_or(0, Vec::len);
    if cols == 0 || cell >= cols * frame.rows.len() {
        return None;
    }
    let (row, col) = (cell / cols, cell % cols);
    let set = marks
        .links
        .iter()
        .find(|link| usize::from(link.row) == row && (link.from..link.to).contains(&(col as u16)));
    locate(
        row as u64,
        col,
        cols,
        set,
        |y| {
            if typed.contains(&(y as usize)) {
                return None;
            }
            frame
                .rows
                .get(y as usize)
                .map(|cells| Cow::Borrowed(cells.as_slice()))
        },
        |y| marks.wrapped.contains(&(y as u16)),
    )
}

/// Resolve the address in host coordinates. On a phone a row may come
/// from compressed scrollback, and only the touched line needs unpacking.
pub(super) fn locate<'a>(
    row: u64,
    col: usize,
    cols: usize,
    set: Option<&TerminalLink>,
    cells_at: impl Fn(u64) -> Option<Cow<'a, [Cell]>>,
    wraps: impl Fn(u64) -> bool,
) -> Option<Link> {
    let start = usize::try_from(row).ok()?.checked_mul(cols)?;
    let cells = cells_at(row)?;
    // An older host may send both the URL and the text of a concealed cell.
    let hidden = |part: &Cell| part.style.has(CellStyle::HIDDEN);
    if col >= cols || hidden(cells.get(col)?) {
        return None;
    }
    if let Some(link) = set {
        // Underline only the visible part of an explicit link under the pointer.
        let mut from = col;
        let mut to = col + 1;
        while from > usize::from(link.from) && !hidden(&cells[from - 1]) {
            from -= 1;
        }
        while to < usize::from(link.to).min(cells.len()) && !hidden(&cells[to]) {
            to += 1;
        }
        return Some(Link {
            url: web(&link.url)?,
            cells: start.checked_add(from)?..start.checked_add(to)?,
        });
    }
    let col = col - usize::from(super::wide_tail(&cells, col));
    if super::cell_text(&cells, col).trim().is_empty() {
        return None;
    }
    let cell = start.checked_add(col)?;
    // Hover is frequent. Follow only this word across soft wraps, even
    // when one log entry fills the screen. Each letter keeps its cell.
    let inside = |c: char| !c.is_whitespace() && !"\"'{}|\\^<>`“”‘’".contains(c);
    let mut letters = Vec::new();
    let mut y = row;
    'left: loop {
        let line = if y == row {
            Cow::Borrowed(cells.as_ref())
        } else {
            cells_at(y)?
        };
        let start = usize::try_from(y).ok()?.checked_mul(cols)?;
        let end = if y == row { col + 1 } else { cols };
        for x in (0..line.len().min(end)).rev() {
            let place = start.checked_add(x)?;
            for ch in super::cell_text(&line, x).chars().rev() {
                if !inside(ch) {
                    break 'left;
                }
                if letters.len() >= MAX_ADDRESS {
                    return None;
                }
                letters.push((ch, place));
            }
        }
        if y == 0 || !wraps(y - 1) {
            break;
        }
        y -= 1;
    }
    if !letters.iter().any(|(c, _)| c.eq_ignore_ascii_case(&'h')) {
        return None;
    }
    letters.reverse();
    y = row;
    'right: loop {
        let line = if y == row {
            Cow::Borrowed(cells.as_ref())
        } else {
            cells_at(y)?
        };
        let start = usize::try_from(y).ok()?.checked_mul(cols)?;
        let from = if y == row { col + 1 } else { 0 };
        for x in from..line.len().min(cols) {
            let place = start.checked_add(x)?;
            for ch in super::cell_text(&line, x).chars() {
                if !inside(ch) {
                    break 'right;
                }
                if letters.len() >= MAX_ADDRESS {
                    return None;
                }
                letters.push((ch, place));
            }
        }
        if !wraps(y) {
            break;
        }
        // The last row of a history page can wrap beyond the viewport.
        // If its continuation isn't available, never open just the prefix.
        y = y.checked_add(1)?;
    }
    written(&letters, cell)
}

fn written(letters: &[(char, usize)], cell: usize) -> Option<Link> {
    let here = letters.iter().position(|(_, place)| *place == cell)?;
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
        // Adjacent Markdown links have no whitespace between them. Stop at
        // the matching delimiter so clicking the second can't open the first.
        let enclosed = at
            .checked_sub(1)
            .and_then(|before| match letters[before].0 {
                '(' => Some(('(', ')')),
                '[' => Some(('[', ']')),
                _ => None,
            });
        let mut word = &letters[at..];
        if let Some((open, close)) = enclosed {
            let mut depth = 1usize;
            let boundary = word.iter().position(|&(ch, _)| {
                depth += usize::from(ch == open);
                depth -= usize::from(ch == close);
                depth == 0
            });
            if let Some(end) = boundary {
                if here >= at + end {
                    at += end + 1;
                    continue;
                }
                word = &word[..end];
            }
        }
        // Parentheses are common in paths and brackets delimit IPv6 hosts.
        // Trim only unmatched closing punctuation, including Markdown syntax.
        let excess = |open, close| {
            let count = |ch| word.iter().filter(|(c, _)| *c == ch).count();
            count(close).saturating_sub(count(open))
        };
        let mut parens = excess('(', ')');
        let mut brackets = excess('[', ']');
        let mut end = word.len();
        while end > 0 {
            match word[end - 1].0 {
                ')' if parens > 0 => parens -= 1,
                ']' if brackets > 0 => brackets -= 1,
                c if ":,.!?;*…。、，！？；".contains(c) => {}
                _ => break,
            }
            end -= 1;
        }
        if here < at + end {
            let address: String = word[..end].iter().map(|(c, _)| *c).collect();
            let cells = word[0].1..word[end - 1].1.checked_add(1)?;
            return web(&address).map(|url| Link { url, cells });
        }
        return None;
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
        at(frame, marks, row * 20 + col, &[]).map(|link| link.url.to_string())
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
        let link = at(&frame, &marks, 45, &[]).unwrap();
        assert_eq!(link.cells, 43..66);
    }

    #[test]
    fn a_wrapped_address_needs_its_actual_continuation() {
        let prefix = "https://a.test/12345";
        let mut marks = TerminalMarks {
            wrapped: vec![0],
            ..Default::default()
        };
        let page = screen(&[prefix]);
        for col in [0, 10, 19] {
            assert!(at(&page, &marks, col, &[]).is_none());
        }
        let complete = screen(&[prefix, "/end"]);
        assert_eq!(
            address(&complete, &marks, 0, 10).as_deref(),
            Some("https://a.test/12345/end")
        );
        // A guessed space in the next row must not shorten the address.
        let edited = screen(&[prefix, " /end"]);
        assert!(at(&edited, &marks, 10, &[1]).is_none());
        assert_eq!(address(&edited, &marks, 0, 10).as_deref(), Some(prefix));
        // A visible delimiter or a program-supplied URI already gives us
        // the complete address, independently of any rows below.
        let delimited = screen(&["https://a.test/ more"]);
        assert_eq!(
            address(&delimited, &marks, 0, 10).as_deref(),
            Some("https://a.test/")
        );
        marks.links.push(TerminalLink {
            row: 0,
            from: 0,
            to: 20,
            url: "https://b.test/docs".into(),
        });
        assert_eq!(
            address(&page, &marks, 0, 19).as_deref(),
            Some("https://b.test/docs")
        );
        assert!(at(&page, &marks, 19, &[0]).is_none());
    }

    #[test]
    fn adjacent_markdown_links_open_the_address_under_the_pointer() {
        let text = "[one](https://a.test/x(y))[two](https://b.test/docs)";
        let frame = screen(&[text]);
        let marks = TerminalMarks::default();
        let hit = |part| address(&frame, &marks, 0, text.find(part).unwrap());
        assert_eq!(hit("x(y)").as_deref(), Some("https://a.test/x(y)"));
        assert_eq!(hit("two"), None);
        assert_eq!(hit("docs").as_deref(), Some("https://b.test/docs"));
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
        let prefix = at(&frame, &marks, 0, &[]).unwrap();
        assert_eq!(prefix.url.as_str(), "https://a.test/");
        assert_eq!(prefix.cells, 0..14);
        assert!(at(&frame, &marks, 15, &[]).is_none());
        assert_eq!(at(&frame, &marks, 22, &[]).unwrap().cells, 20..24);
        assert!(at(&frame, &marks, 24, &[]).is_none());
        assert_eq!(at(&frame, &marks, 26, &[]).unwrap().cells, 25..29);
        for cell in &mut frame.rows[0] {
            cell.style.flags = hidden;
        }
        assert!(at(&frame, &marks, 2, &[]).is_none());
        assert!(at(&frame, &marks, 22, &[]).is_some());
    }

    #[test]
    fn hover_stops_at_word_boundaries_even_on_a_screen_of_soft_wraps() {
        let frame = screen(&["a https://a.test b"]);
        let cells = |row| {
            assert_eq!(row, 250, "unrelated rows must not be unpacked");
            Some(Cow::Borrowed(frame.rows[0].as_slice()))
        };
        let link = locate(250, 5, 20, None, cells, |_| true).unwrap();
        assert_eq!(link.url.as_str(), "https://a.test/");
    }

    #[test]
    fn prose_preserves_balanced_delimiters_ipv6_and_wide_characters() {
        let mut frame = screen(&[
            "(https://a.b/x(y)).",
            "http://[::1]:8080/!",
            "HTTP://a.b/a[1]。",
            "https://a.b/雪x",
        ]);
        let mut tail = frame.rows[3][0].clone();
        tail.text.clear();
        frame.rows[3].insert(13, tail);
        frame.rows[3].truncate(20);
        let read = |row, col| address(&frame, &TerminalMarks::default(), row, col);
        assert_eq!(read(0, 15).as_deref(), Some("https://a.b/x(y)"));
        assert_eq!(read(0, 17), None);
        assert_eq!(read(1, 8).as_deref(), Some("http://[::1]:8080/"));
        assert_eq!(read(2, 10).as_deref(), Some("http://a.b/a[1]"));
        for col in [12, 13, 14] {
            assert_eq!(read(3, col).as_deref(), Some("https://a.b/%E9%9B%AAx"));
        }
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
            "https://@example.test",
            "http:///missing-authority",
            "https://example.test\\@other.test",
            "https://example.test/\nmore",
            "https://example.test/\u{202e}more",
            "https://example.test/a b",
            "data:text/html,hello",
        ] {
            assert_eq!(address(&frame, &link(refused), 0, 6), None);
        }
    }
}
