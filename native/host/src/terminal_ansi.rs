//! Recreate the styled grid on the viewer. Keep defaults and palette
//! indices symbolic so a light phone can read a dark desktop's session.
use anyhow::Result;
use std::{borrow::Borrow, fmt::Write as _};
use togle_session::{Cell, CellStyle, ColorSource, Frame, Rgb};
use unicode_width::UnicodeWidthStr;

fn channel(
    text: &mut String,
    base: u8,
    source: ColorSource,
    Rgb(r, g, b): Rgb,
) -> std::fmt::Result {
    match source {
        ColorSource::Default => Ok(()),
        ColorSource::Palette(n) => write!(text, ";{base};5;{n}"),
        ColorSource::Direct => write!(text, ";{base};2;{r};{g};{b}"),
    }
}

fn attributes(text: &mut String, cell: &Cell) -> std::fmt::Result {
    let style = cell.style;
    text.push_str("\x1b[0");
    for (mask, sequence) in [
        (CellStyle::BOLD, ";1"),
        (CellStyle::FAINT, ";2"),
        (CellStyle::ITALIC, ";3"),
        (CellStyle::UNDERLINE, ";4"),
        (CellStyle::INVERSE, ";7"),
        (CellStyle::HIDDEN, ";8"),
        (CellStyle::STRIKE, ";9"),
        (CellStyle::OVERLINE, ";53"),
    ] {
        if style.has(mask) {
            text.push_str(sequence);
        }
    }
    channel(text, 38, style.foreground, cell.foreground)?;
    channel(text, 48, style.background, cell.background)?;
    text.push('m');
    Ok(())
}

/// The text of each row. It begins and ends without a style. So it looks the
/// same after any other row, and a new one never colors the row below it.
#[cfg(feature = "reach-setup")]
pub(crate) fn rows(frame: &Frame) -> Result<Vec<String>> {
    frame.rows.iter().map(|cells| row(cells)).collect()
}

fn row(cells: &[Cell]) -> Result<String> {
    let mut text = String::new();
    // The screen is erased before, so every default blank is painted. Keep
    // styled padding, including underlines and non-default backgrounds.
    let Some(last) = cells.iter().rposition(|cell| {
        !matches!(cell.text.as_str(), "" | " ") || cell.style != CellStyle::default()
    }) else {
        return Ok(text);
    };
    let mut previous = None;
    let mut styled = false;
    let mut skip = 0usize;
    for cell in &cells[..=last] {
        if skip > 0 && cell.text.is_empty() {
            skip -= 1;
            continue;
        }
        let color = (cell.foreground, cell.background, cell.style);
        if previous != Some(color) {
            let plain = cell.style == CellStyle::default();
            if styled || !plain {
                attributes(&mut text, cell)?;
            }
            styled = !plain;
            previous = Some(color);
        }
        // Most cells are a printable ASCII byte. Write directly into
        // the output so a large viewport never allocates per glyph.
        skip = 0;
        if cell.style.has(CellStyle::HIDDEN) {
            // Cover exactly this source column. The second half of a
            // wide character has a cell of its own. Never encode the
            // length of concealed text or swallow a styled neighbor.
            text.push(' ');
            continue;
        }
        match cell.text.as_bytes() {
            [] => text.push(' '),
            [byte @ b' '..=b'~'] => text.push(char::from(*byte)),
            _ => {
                let start = text.len();
                text.extend(cell.text.chars().filter(|ch| !ch.is_control()));
                if start == text.len() {
                    text.push(' ');
                } else {
                    skip = text[start..].width().saturating_sub(1);
                }
            }
        }
    }
    if styled {
        text.push_str("\x1b[0m");
    }
    Ok(text)
}

/// Shows the cursor at its place. Without one it stays hidden.
pub(crate) fn cursor(frame: &Frame) -> String {
    frame.cursor.map_or_else(String::new, |(x, y)| {
        let (row, column) = (u32::from(y) + 1, u32::from(x) + 1);
        format!("\x1b[{row};{column}H\x1b[?25h")
    })
}

pub fn ansi(frame: impl Borrow<Frame>) -> Result<String> {
    let frame = frame.borrow();
    let mut text = String::from("\x1b[0m\x1b[?25l\x1b[2J");
    for (at, cells) in frame.rows.iter().enumerate() {
        let row = row(cells)?;
        if !row.is_empty() {
            write!(text, "\x1b[{};1H{row}", at + 1)?;
        }
    }
    text.push_str("\x1b[0m");
    text.push_str(&cursor(frame));
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_sparse_screen_only_sends_its_visible_content_and_styled_padding() -> Result<()> {
        let blank = Cell {
            text: String::new(),
            style: CellStyle::default(),
            foreground: Rgb::default(),
            background: Rgb::default(),
            selected: false,
        };
        let mut frame = Frame {
            rows: vec![vec![blank; 200]; 60],
            background: Rgb::default(),
            cursor: Some((100, 55)),
        };
        let line = &mut frame.rows[4];
        line[0].text = "a".into();
        line[1].text = "雪".into();
        line[3].text = "x\u{301}".into();
        line[4].text = "\x1b[2J".into();
        line[5].text = "private".into();
        line[5].style.flags = CellStyle::HIDDEN;
        line[6].style.background = ColorSource::Palette(2);
        let result = ansi(&frame)?;
        assert!(result.len() < 150);
        assert!(result.contains("a雪x\u{301}[2J"));
        assert_eq!(
            result.matches("\x1b[2J").count(),
            1,
            "controls are stripped"
        );
        assert!(!result.contains("private"));
        assert!(result.contains(";48;5;2m "));
        assert!(result.ends_with("\x1b[56;101H\x1b[?25h"));
        frame.rows[4][5].text = "x".into();
        assert_eq!(
            result,
            ansi(&frame)?,
            "hidden lengths cannot affect adjacent columns"
        );
        frame.rows[4][5].text = "private".into();
        frame.plain();
        assert!(!ansi(frame)?.contains("private"));
        Ok(())
    }

    #[test]
    fn a_row_never_colors_the_next_one_nor_depends_on_the_last() -> Result<()> {
        let cell = |text: &str, flags| Cell {
            text: text.into(),
            style: CellStyle {
                flags,
                ..CellStyle::default()
            },
            foreground: Rgb::default(),
            background: Rgb::default(),
            selected: false,
        };
        let (plain, bold) = (0, CellStyle::BOLD);
        let rows = vec![
            vec![cell("a", plain), cell("b", bold), cell("c", bold)],
            vec![cell("d", plain), cell("e", plain), cell(" ", plain)],
            vec![cell("雪", bold), cell("", bold), cell("f", plain)],
            vec![cell(" ", plain), cell("", plain), cell(" ", plain)],
            vec![cell("g\n\x1b", bold), cell(" ", bold), cell("", plain)],
        ];
        let words = rows.iter().map(|cells| row(cells));
        let words = words.collect::<Result<Vec<_>>>()?;
        assert_eq!(
            words,
            [
                "a\x1b[0;1mbc\x1b[0m",
                "de",
                "\x1b[0;1m雪\x1b[0mf",
                "",
                "\x1b[0;1mg \x1b[0m",
            ]
        );
        let frame = Frame {
            rows,
            background: Rgb::default(),
            cursor: None,
        };
        let text = ansi(&frame)?;
        assert!(text.contains("\x1b[1;1Ha\x1b[0;1mbc\x1b[0m\x1b[2;1Hde\x1b[3;1H"));
        assert!(!text.contains("\x1b[4;1H") && text.ends_with("g \x1b[0m\x1b[0m"));
        Ok(())
    }

    #[test]
    fn paired_screen_preserves_default_named_truecolor_and_inverse() -> Result<()> {
        let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return Ok(());
        };
        let mut host = unsafe { togle_native_ghostty::Terminal::load(Path::new(&library), 30, 4) }?;
        let mut phone =
            unsafe { togle_native_ghostty::Terminal::load(Path::new(&library), 30, 4) }?;
        host.write(b"D\x1b[31;1mR\x1b[0;2mF\x1b[0;7mI\x1b[0;38;2;255;255;255;48;2;0;0;0mT\x1b[0;8mH\x1b[0m!");
        let frame = host.frame()?;
        let row = &frame.rows[0];
        assert!(row[0].style.is_default());
        assert_eq!(row[1].style.foreground, ColorSource::Palette(1));
        assert!(row[1].style.has(CellStyle::BOLD));
        assert!(row[2].style.has(CellStyle::FAINT));
        assert!(row[3].style.has(CellStyle::INVERSE));
        assert_eq!(row[4].style.foreground, ColorSource::Direct);
        assert_eq!(row[4].style.background, ColorSource::Direct);
        assert!(row[5].text.is_empty());
        let text = ansi(&frame)?;
        assert!(!text.contains("mH"));
        phone.write(text.as_bytes());
        let shown = phone.frame()?;
        assert_eq!(shown.cursor, frame.cursor);
        for (original, remote) in row[..7].iter().zip(&shown.rows[0]) {
            assert_eq!(original.style, remote.style);
            assert_eq!(original.background, remote.background);
            assert_eq!(original.foreground, remote.foreground);
            assert_eq!(original.text.trim(), remote.text.trim());
        }
        Ok(())
    }
}
