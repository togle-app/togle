//! Recreate the styled grid on the viewer. Keep defaults and palette
//! indices symbolic so a light phone can read a dark desktop's session.
use anyhow::{Result, ensure};
use std::fmt::Write as _;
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

pub fn ansi(frame: Frame) -> Result<String> {
    let mut text = String::from("\x1b[0m\x1b[?25l\x1b[2J");
    let mut previous = None;
    for (row, cells) in frame.rows.into_iter().enumerate() {
        write!(text, "\x1b[{};1H", row + 1)?;
        let mut skip = 0usize;
        for cell in cells {
            if skip > 0 && cell.text.is_empty() {
                skip -= 1;
                continue;
            }
            let color = (cell.foreground, cell.background, cell.style);
            if previous != Some(color) {
                attributes(&mut text, &cell)?;
                previous = Some(color);
            }
            let glyph: String = cell.text.chars().filter(|ch| !ch.is_control()).collect();
            if glyph.is_empty() {
                text.push(' ');
                skip = 0;
            } else {
                text.push_str(&glyph);
                skip = glyph.width().saturating_sub(1);
            }
            ensure!(
                text.len() <= 384 * 1024,
                "This terminal screen is too large"
            );
        }
    }
    text.push_str("\x1b[0m");
    if let Some((x, y)) = frame.cursor {
        write!(
            text,
            "\x1b[{};{}H\x1b[?25h",
            u32::from(y) + 1,
            u32::from(x) + 1
        )?;
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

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
        let text = ansi(frame.clone())?;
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
