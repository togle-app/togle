//! A terminal's screen as runs of cells that look the same. A screen that
//! fills a large window stays small enough to send many times a second.
use crate::{Cell, CellStyle, CursorShape, Frame, Rgb, Screen, TERMINAL_CELLS, Wheel};
use serde::{Deserialize, Serialize};
use std::{io, iter};

/// The most columns and rows of a terminal.
pub const TERMINAL_SIDE: u16 = 500;
/// The most cells of a terminal whose viewer takes packed screens.
pub const LARGE_TERMINAL_CELLS: u32 = 80_000;

/// Stands for a cell without words, such as the second half of a wide letter.
const GAP: char = '\u{ffff}';
/// Above this a screen loses its colors instead of its connection.
const MOST: usize = 3 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackedFrame {
    cols: u16,
    background: Rgb,
    cursor: Option<(u16, u16)>,
    rows: Vec<Vec<Run>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Run {
    /// One character for each cell.
    #[serde(rename = "t")]
    text: String,
    /// One cell holds all of `text`: a letter with marks, or an emoji.
    #[serde(rename = "w", default, skip_serializing_if = "std::ops::Not::not")]
    whole: bool,
    #[serde(rename = "f")]
    foreground: Rgb,
    #[serde(rename = "b")]
    background: Rgb,
    #[serde(rename = "s", default, skip_serializing_if = "CellStyle::is_default")]
    style: CellStyle,
    #[serde(rename = "m", default, skip_serializing_if = "std::ops::Not::not")]
    selected: bool,
}

/// Links that a program set on its own words, and rows that go on below.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalMarks {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<TerminalLink>,
    /// The next row belongs to the same line.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wrapped: Vec<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalLink {
    pub row: u16,
    pub from: u16,
    /// The first column after it.
    pub to: u16,
    pub url: String,
}

/// What a window needs to know besides the picture.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenView {
    /// The program takes a paste as one piece, line breaks and all.
    #[serde(default)]
    pub pastes: bool,
    /// How many rows ever scrolled out above the live screen. It goes on when
    /// the host forgets the oldest ones, so each row keeps its number.
    #[serde(default)]
    pub scrolled: u64,
    /// Who takes the wheel over this screen.
    #[serde(default, skip_serializing_if = "Wheel::is_history")]
    pub wheel: Wheel,
    /// Where the rows above this picture come from. Whoever goes up says it
    /// again with each step, and so stays in the same drawing. Without it they
    /// are the lines that left the screen, as in any terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing: Option<u64>,
    /// The program takes clicks, although the wheel stays with whoever looks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clicks: Option<Wheel>,
    /// The program fills the screen and puts each cell in its place itself. In
    /// a narrower view its rows are cut and never broken.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fills: bool,
    #[serde(default, skip_serializing_if = "CursorShape::is_block")]
    pub cursor: CursorShape,
    #[serde(flatten)]
    pub marks: TerminalMarks,
    /// The picture itself, when the viewer asked for it in this form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packed: Option<PackedFrame>,
}

/// The program went on since its last drawing. It makes a new one for whoever
/// goes up now.
pub const NEW_DRAWING: u64 = 0;
/// This picture and the lines above it are those of a larger screen.
pub const SHARED_LINES: u64 = u64::MAX;

/// The rows above stay as they are, and keep their distance from the end,
/// whatever the program does. So nobody has to count new lines.
pub fn stands_still(drawing: Option<u64>) -> bool {
    drawing.is_some_and(|drawing| drawing != SHARED_LINES)
}

impl PackedFrame {
    pub fn pack(frame: &Frame) -> Self {
        let packed = Self::runs(frame, true);
        if packed.size() <= MOST {
            packed
        } else {
            Self::runs(frame, false)
        }
    }

    fn runs(frame: &Frame, colors: bool) -> Self {
        let blank = |cell: &Cell| {
            matches!(cell.text.as_str(), "" | " ")
                && cell.style.is_default()
                && cell.background == frame.background
                && !cell.selected
        };
        let rows = frame.rows.iter().map(|row| {
            let end = row.iter().rposition(|cell| !blank(cell));
            let mut runs = Vec::<Run>::new();
            for cell in &row[..end.map_or(0, |last| last + 1)] {
                let mut letters = cell.text.chars();
                let first = letters.next().unwrap_or(GAP);
                let whole = letters.next().is_some() && colors;
                let (style, foreground, background) = if colors {
                    (cell.style, cell.foreground, cell.background)
                } else {
                    (CellStyle::default(), Rgb::default(), frame.background)
                };
                let looks = |run: &&mut Run| {
                    !run.whole
                        && !whole
                        && run.style == style
                        && run.foreground == foreground
                        && run.background == background
                        && run.selected == cell.selected
                };
                if let Some(run) = runs.last_mut().filter(looks) {
                    run.text.push(first);
                    continue;
                }
                runs.push(Run {
                    text: if whole {
                        cell.text.clone()
                    } else {
                        first.into()
                    },
                    whole,
                    foreground,
                    background,
                    style,
                    selected: cell.selected,
                });
            }
            runs
        });
        Self {
            cols: frame.rows.first().map_or(0, Vec::len) as u16,
            background: frame.background,
            cursor: frame.cursor,
            rows: rows.collect(),
        }
    }

    /// About as many bytes as it takes to send.
    fn size(&self) -> usize {
        let runs = self.rows.iter().flatten();
        runs.map(|run| 72 + run.text.len()).sum()
    }

    pub fn unpack(self) -> io::Result<Frame> {
        let side = usize::from(TERMINAL_SIDE);
        let cols = usize::from(self.cols);
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid terminal screen");
        if cols > side || self.rows.len() > side {
            return Err(invalid());
        }
        let blank = Cell {
            style: CellStyle::default(),
            text: String::new(),
            foreground: Rgb::default(),
            background: self.background,
            selected: false,
        };
        let mut rows = Vec::with_capacity(self.rows.len());
        for runs in self.rows {
            let mut row = Vec::with_capacity(cols);
            for run in runs {
                let look = Cell {
                    style: run.style,
                    text: String::new(),
                    foreground: run.foreground,
                    background: run.background,
                    selected: run.selected,
                };
                if run.whole {
                    row.push(Cell {
                        text: run.text,
                        ..look
                    });
                    continue;
                }
                row.extend(run.text.chars().map(|letter| Cell {
                    text: if letter == GAP {
                        String::new()
                    } else {
                        letter.into()
                    },
                    ..look.clone()
                }));
            }
            if row.len() > cols {
                return Err(invalid());
            }
            let rest = cols - row.len();
            row.extend(iter::repeat_n(&blank, rest).cloned());
            rows.push(row);
        }
        Ok(Frame {
            rows,
            background: self.background,
            cursor: self.cursor,
        })
    }
}

impl Screen {
    /// The picture in the form that the viewer reads. A viewer from before
    /// packed screens gets the part that fits it.
    pub fn sent(mut self, packed: bool) -> Self {
        let Some(frame) = &mut self.frame else {
            return self;
        };
        if packed && let Some(view) = &mut self.view {
            view.packed = Some(PackedFrame::pack(frame));
            self.frame = None;
        } else if frame.rows.iter().map(Vec::len).sum::<usize>() > TERMINAL_CELLS as usize {
            frame.crop(150, 32);
        }
        self
    }

    /// The new picture, in either form. None while nothing changed.
    pub fn picture(&mut self) -> io::Result<Option<Frame>> {
        let packed = self.view.as_mut().and_then(|view| view.packed.take());
        match packed {
            Some(packed) => packed.unpack().map(Some),
            None => Ok(self.frame.take()),
        }
    }
}

impl Frame {
    /// Only the letters, in the colors of whoever looks at them.
    pub fn plain(&mut self) {
        for cell in self.rows.iter_mut().flatten() {
            // Keep program-drawn cursors and concealed text even on a host
            // that falls back to a monochrome screen to fit a message.
            let flags = cell.style.flags & (CellStyle::INVERSE | CellStyle::HIDDEN);
            cell.style = CellStyle {
                flags,
                ..CellStyle::default()
            };
            cell.foreground = Rgb::default();
            cell.background = self.background;
        }
    }

    /// The part that an earlier viewer can take: the last rows, from the left.
    pub fn crop(&mut self, cols: usize, rows: usize) {
        let above = self.rows.len().saturating_sub(rows);
        self.rows.drain(..above);
        for row in &mut self.rows {
            row.truncate(cols);
        }
        self.cursor = self.cursor.and_then(|(x, y)| {
            let y = usize::from(y).checked_sub(above)?;
            (usize::from(x) < cols).then_some((x, y as u16))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ColorSource;

    fn cell(text: &str) -> Cell {
        Cell {
            style: CellStyle::default(),
            text: text.into(),
            foreground: Rgb(200, 200, 200),
            background: Rgb(0, 0, 0),
            selected: false,
        }
    }

    fn there_and_back(frame: &Frame) -> Frame {
        let sent = serde_json::to_vec(&PackedFrame::pack(frame)).unwrap();
        let read: PackedFrame = serde_json::from_slice(&sent).unwrap();
        read.unpack().unwrap()
    }

    fn words(frame: &Frame) -> Vec<Vec<&str>> {
        let row = |row: &'_ Vec<Cell>| row.len();
        assert!(frame.rows.iter().all(|r| row(r) == frame.rows[0].len()));
        let rows = frame.rows.iter();
        rows.map(|row| row.iter().map(|cell| cell.text.as_str()).collect())
            .collect()
    }

    #[test]
    fn a_screen_arrives_as_it_was_with_wide_letters_marks_and_colors() {
        let mut red = cell("r");
        red.style.foreground = ColorSource::Palette(1);
        red.style.flags = CellStyle::BOLD;
        red.foreground = Rgb(240, 0, 0);
        let mut paper = cell("");
        paper.background = Rgb(40, 40, 40);
        paper.style.background = ColorSource::Direct;
        let frame = Frame {
            rows: vec![
                vec![
                    cell("中"),
                    cell(""),
                    cell("e\u{301}"),
                    red,
                    cell("x"),
                    cell(""),
                ],
                vec![cell(""), cell(" "), cell(""), cell(""), cell(""), paper],
                (0..6).map(|_| cell("")).collect(),
            ],
            background: Rgb(0, 0, 0),
            cursor: Some((4, 1)),
        };
        let back = there_and_back(&frame);
        assert_eq!(back.cursor, frame.cursor);
        assert_eq!(words(&back)[0], ["中", "", "e\u{301}", "r", "x", ""]);
        assert_eq!(words(&back)[1], ["", " ", "", "", "", ""]);
        for (a, b) in frame.rows.iter().flatten().zip(back.rows.iter().flatten()) {
            assert_eq!((a.style, a.background), (b.style, b.background));
            assert!(a.text.is_empty() || a.foreground == b.foreground);
        }
    }

    #[test]
    fn a_large_screen_fits_and_a_garish_one_gives_up_its_colors() {
        let line = "let total = rows.iter().map(|row| row.len()).sum::<usize>();";
        let row = |y: usize| {
            let mut row: Vec<_> = line.chars().map(|c| cell(&c.to_string())).collect();
            row[y % 60].foreground = Rgb(9, 9, 9);
            row.resize(426, cell(""));
            row
        };
        let mut frame = Frame {
            rows: (0..110).map(row).collect(),
            background: Rgb(0, 0, 0),
            cursor: None,
        };
        let sent = serde_json::to_vec(&PackedFrame::pack(&frame)).unwrap();
        assert!(sent.len() < 64 * 1024, "{} bytes", sent.len());

        frame.rows = (0..160)
            .map(|y| {
                (0..500u32)
                    .map(|x| {
                        let mut cell = cell("e\u{301}");
                        cell.foreground = Rgb(x as u8, y as u8, 7);
                        cell.background = Rgb(y as u8, x as u8, 9);
                        cell
                    })
                    .collect()
            })
            .collect();
        let packed = PackedFrame::pack(&frame);
        let sent = serde_json::to_vec(&packed).unwrap();
        assert!(sent.len() < MOST, "{} bytes", sent.len());
        assert_eq!(words(&packed.unpack().unwrap())[159][499], "e");
    }

    #[test]
    fn a_screen_outside_the_limits_is_refused() {
        let run = Run {
            text: "x".repeat(8),
            whole: false,
            foreground: Rgb::default(),
            background: Rgb::default(),
            style: CellStyle::default(),
            selected: false,
        };
        let packed = |cols, rows: Vec<Vec<Run>>| PackedFrame {
            cols,
            background: Rgb::default(),
            cursor: None,
            rows,
        };
        assert!(packed(8, vec![vec![run.clone()]]).unpack().is_ok());
        assert!(packed(7, vec![vec![run]]).unpack().is_err());
        assert!(packed(501, vec![]).unpack().is_err());
        assert!(packed(1, vec![vec![]; 501]).unpack().is_err());
    }

    #[test]
    fn each_viewer_gets_the_form_it_reads() {
        let large = Frame {
            rows: vec![vec![cell("x"); 200]; 40],
            background: Rgb::default(),
            cursor: None,
        };
        let screen = || Screen {
            revision: 7,
            frame: Some(large.clone()),
            exit_code: None,
            history_rows: 0,
            kept: Some(0),
            view: Some(ScreenView {
                pastes: true,
                wheel: Wheel::Mouse,
                ..Default::default()
            }),
        };
        let sent = |packed| {
            let bytes = serde_json::to_vec(&screen().sent(packed)).unwrap();
            serde_json::from_slice::<Screen>(&bytes).unwrap()
        };
        let mut now = sent(true);
        assert!(now.frame.is_none() && now.view.as_ref().unwrap().pastes);
        // Nothing above is not the same as a host that does not say it.
        assert_eq!(now.kept, Some(0));
        let earlier = r#"{"revision":1,"frame":null,"exit_code":null,"history_rows":0}"#;
        assert_eq!(serde_json::from_str::<Screen>(earlier).unwrap().kept, None);
        assert_eq!(now.view.as_ref().unwrap().wheel, Wheel::Mouse);
        let picture = now.picture().unwrap().unwrap();
        assert_eq!((picture.rows.len(), picture.rows[0].len()), (40, 200));
        assert!(now.picture().unwrap().is_none());

        let mut before = sent(false);
        let picture = before.picture().unwrap().unwrap();
        assert_eq!((picture.rows.len(), picture.rows[0].len()), (32, 150));

        // What a host from before this sends.
        let old = r#"{"revision":1,"frame":null,"exit_code":null,"history_rows":0}"#;
        assert!(serde_json::from_str::<Screen>(old).unwrap().view.is_none());
    }

    #[test]
    fn an_earlier_viewer_gets_the_last_rows() {
        let mut frame = Frame {
            rows: (0..5)
                .map(|y| (0..4).map(|x| cell(&format!("{y}{x}"))).collect())
                .collect(),
            background: Rgb::default(),
            cursor: Some((1, 4)),
        };
        frame.crop(2, 3);
        assert_eq!(words(&frame), [["20", "21"], ["30", "31"], ["40", "41"]]);
        assert_eq!(frame.cursor, Some((1, 2)));
        frame.cursor = Some((3, 1));
        frame.crop(2, 2);
        assert_eq!(frame.cursor, None);
    }
}
