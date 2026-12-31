use super::*;

const BLACK: Rgb = Rgb(0, 0, 0);
const BLUE: Rgb = Rgb(20, 40, 90);

fn cell(text: impl Into<String>) -> Cell {
    Cell {
        text: text.into(),
        foreground: Rgb(255, 255, 255),
        background: BLACK,
        selected: false,
        style: Default::default(),
    }
}

fn line(words: &str, columns: usize) -> Vec<Cell> {
    let mut line = Vec::new();
    for letter in words.chars() {
        line.push(cell(letter));
        if letter.width() == Some(2) {
            line.push(cell(""));
        }
    }
    line.resize(columns, cell(""));
    line
}

fn frame(rows: &[&str], columns: usize) -> Frame {
    Frame {
        rows: rows.iter().map(|row| line(row, columns)).collect(),
        cursor: None,
        background: BLACK,
    }
}

fn shown(view: &Reflow) -> Vec<String> {
    let rows = view.frame.rows.iter();
    rows.map(|row| row_text(row, |_| true).trim_end().to_owned())
        .collect()
}

fn fitted(words: &str, columns: usize) -> Vec<String> {
    shown(&Reflow::fit(&frame(&[words], 120), columns))
}

#[test]
fn every_line_breaks_at_the_edge_whatever_it_shows() {
    let words = "The cart total is wrong when a coupon is used twice.";
    assert_eq!(fitted(words, 39), [&words[..39], &words[39..]]);
    let rule = "─".repeat(100);
    let part = "─".repeat(40);
    assert_eq!(fitted(&rule, 40), [part.clone(), part, "─".repeat(20)]);
    let table = "│ Name          │ State      │ Folder";
    let rows: Vec<char> = table.chars().collect();
    let rows = [
        rows[..20].iter().collect(),
        rows[20..].iter().collect::<String>(),
    ];
    assert_eq!(fitted(table, 20), rows.map(|row| row.trim_end().to_owned()));
    // Letters of two cells do not break in half.
    let rows = ["面条和", "米饭都", "很好吃"];
    assert_eq!(fitted("面条和米饭都很好吃", 7), rows);
    assert_eq!(fitted("", 7), [""]);
    assert_eq!(fitted("full", 4), ["full"]);
}

#[test]
fn blank_rows_at_the_end_do_not_push_the_prompt_away() {
    let mut grid = frame(&["T", "❯"], 80);
    grid.rows.resize(24, line("", 80));
    grid.cursor = Some((2, 1));
    let view = Reflow::fit(&grid, 39);
    assert_eq!(shown(&view), ["T", "❯"]);
    assert_eq!(view.frame.cursor, Some((2, 1)));
    // The cursor shows wherever it is, and so does a color.
    grid.cursor = Some((62, 2));
    let view = Reflow::fit(&grid, 30);
    assert_eq!(view.frame.cursor, Some((2, 4)));
    assert_eq!(view.frame.rows.len(), 5);
    grid.cursor = None;
    grid.rows[9][52].background = BLUE;
    let view = Reflow::fit(&grid, 40);
    assert_eq!(view.frame.rows.len(), 11);
    assert_eq!(view.frame.rows[10][12].background, BLUE);
}

#[test]
fn a_line_goes_on_in_the_next_row_when_its_cursor_leaves_the_edge() {
    let mut grid = frame(&["> hello"], 80);
    for (cursor, at) in [(6, (6, 0)), (7, (7, 0)), (8, (0, 1))] {
        grid.cursor = Some((cursor, 0));
        assert_eq!(Reflow::fit(&grid, 8).frame.cursor, Some(at));
    }
}

/// The terminal has broken a long line itself. Here it breaks at other places,
/// and not at both.
#[test]
fn a_line_of_several_rows_breaks_only_at_the_edge_of_the_view() {
    let long: String = ('a'..='z').cycle().take(75).collect();
    let rows = [&long[..30], &long[30..60], &long[60..], "next"];
    let marks = TerminalMarks {
        wrapped: vec![0, 1],
        links: vec![TerminalLink {
            row: 1,
            from: 5,
            to: 15,
            url: "https://example.org".into(),
        }],
    };
    let grid = frame(&rows, 30);
    let view = Reflow::fit_marked(&grid, &marks, 20);
    let parts = [
        &long[..20],
        &long[20..40],
        &long[40..60],
        &long[60..],
        "next",
    ];
    assert_eq!(shown(&view), parts);
    let own = view.marks(&marks);
    assert_eq!(own.wrapped, [0, 1, 2]);
    let links = own.links.iter().map(|link| (link.row, link.from, link.to));
    assert_eq!(links.collect::<Vec<_>>(), [(1, 15, 20), (2, 0, 5)]);
    assert_eq!(view.source_cell(15, 1), Some((5, 1)));
    assert_eq!(view.cell_of(5, 1), Some((15, 1)));
    assert_eq!(view.source_cell(15, 3), None);
    assert_eq!(
        (view.row_of_source(1), view.row_of_source(3)),
        (Some(1), Some(4))
    );
    let mut selection = Selection::default();
    selection.start(0, 4 * 20 + 3);
    assert_eq!(view.selected_text(&selection), format!("{long}\nnext"));
    // In a wider view it has fewer rows.
    assert_eq!(
        shown(&Reflow::fit_marked(&grid, &marks, 80)),
        [&*long, "next"]
    );
}

#[test]
fn copied_words_keep_only_the_breaks_of_the_program() {
    let grid = frame(&["shell prompt", ">", "", "!"], 80);
    let view = Reflow::fit(&grid, 6);
    assert_eq!(shown(&view), ["shell", "prompt", ">", "", "!"]);
    let mut selection = Selection::default();
    selection.start(0, 24);
    assert_eq!(view.selected_text(&selection), "shell prompt\n>\n\n!");
}

/// A program that fills the screen puts each cell in its place.
#[test]
fn a_program_that_fills_the_screen_is_cut_around_its_cursor() {
    let long: String = ('a'..='z').cycle().take(75).collect();
    let mut grid = frame(&[&long, "short", &long], 80);
    let view = Reflow::cut(&grid, 20);
    assert_eq!(shown(&view), [&long[..20], "short", &long[..20]]);
    assert!(view.parts.iter().all(|part| !part.continued));
    grid.cursor = Some((49, 2));
    let view = Reflow::cut(&grid, 20);
    assert_eq!(shown(&view), [&long[30..50], "", &long[30..50]]);
    assert_eq!(view.frame.cursor, Some((19, 2)));
    assert_eq!(view.source_cell(0, 0), Some((30, 0)));
    assert_eq!(view.source_cell(0, 1), None);
}

/// The lines above the screen break like the ones on it.
#[test]
fn earlier_lines_break_at_the_same_places() {
    for words in [
        "",
        "one two three four",
        "面条和米饭都很好吃了",
        "界",
        &"─".repeat(90),
    ] {
        for columns in [1, 2, 7, 8, 40] {
            let cells = line(words, 90);
            let content = Content::of(&cells, BLACK);
            let view = Reflow::fit_row(&cells, BLACK, None, columns);
            assert_eq!(content.parts(columns), view.parts, "{words} {columns}");
            assert_eq!(content.rows(columns), view.parts.len());
            for (part, row) in view.parts.iter().zip(&view.frame.rows) {
                assert_eq!(&part.cells(&cells, columns, BLACK), row);
            }
        }
    }
}

/// The library of the terminal is the measure: a view does what the terminal
/// itself does when its window gets narrower.
#[test]
fn a_view_shows_the_same_as_a_terminal_that_gets_narrower() {
    let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
        return;
    };
    const WIDE: u16 = 60;
    let mut seed = 7u32;
    let mut next = move |most: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % most
    };
    let pieces = [
        "word",
        "a",
        "─────────",
        "界",
        "│",
        " ",
        "  ",
        "longer-word",
        "é",
        "\x1b[44m",
        "\x1b[0m",
        "\x1b[7m",
        "\x1b[1m",
    ];
    for round in 0..300 {
        let mut text = String::new();
        for _ in 0..1 + next(7) {
            for _ in 0..next(24) {
                text += pieces[next(pieces.len() as u32) as usize];
            }
            // A line can end in a color that goes on to the edge.
            text += ["\x1b[0m\r\n", "\x1b[44m\x1b[K\x1b[0m\r\n", ".\x1b[0m\r\n"][next(3) as usize];
        }
        text += "end";
        let fills = round % 3 == 0;
        let load = || unsafe { crate::Terminal::load(library.as_ref(), WIDE, 40) }.unwrap();
        let (mut terminal, narrow) = (load(), 2 + next(57) as u16);
        if fills {
            terminal.write(b"\x1b[?1049h");
        }
        terminal.write(text.as_bytes());
        let (before, view) = terminal.screen().unwrap();
        assert_eq!(view.fills, fills);
        terminal.resize(narrow, 200).unwrap();
        let (after, _) = terminal.screen().unwrap();
        let columns = usize::from(narrow);
        let own = match fills {
            true => {
                let cursor = None;
                Reflow::cut(&Frame { cursor, ..before }, columns)
            }
            false => Reflow::fit_marked(&before, &view.marks, columns),
        };
        let look = |frame: &Frame| -> Vec<String> {
            let color = |cell: &Cell| match cell.background == frame.background {
                true => ' ',
                false => '#',
            };
            let row = |row: &Vec<Cell>| {
                let colors: String = row.iter().map(color).collect();
                format!(
                    "{}|{}",
                    row_text(row, |_| true).trim_end(),
                    colors.trim_end()
                )
            };
            let mut rows: Vec<String> = frame.rows.iter().map(row).collect();
            // Nobody sees where a line has blanks at its end.
            rows.retain(|row| row != "|");
            rows
        };
        assert_eq!(look(&own.frame), look(&after), "{round} {narrow}\n{text}");
    }
}
