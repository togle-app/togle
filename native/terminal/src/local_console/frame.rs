//! Decode the visible Windows console without changing its palette. Convert
//! Windows BGR indices to the ANSI indices used by the terminal renderer.
use anyhow::{Result, ensure};
use togle_session::{Cell, CellStyle, ColorSource, Frame, Rgb};

pub(super) const HEADER: usize = 12 + 16 * 4;

pub(super) struct View {
    pub frame: Frame,
    pub offset: u16,
    pub history: u16,
}

fn word(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn color(index: u16, default: u16) -> ColorSource {
    if index == default {
        ColorSource::Default
    } else {
        let ansi = (index & 1) << 2 | index & 10 | (index & 4) >> 2;
        ColorSource::Palette(ansi as u8)
    }
}

fn line(bytes: &[u8], palette: &[Rgb; 16]) -> Vec<Cell> {
    let mut row = Vec::with_capacity(bytes.len() / 4);
    let mut continuation = false;
    for (column, bytes4) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let code = word(bytes4);
        let attrs = word(&bytes4[2..]);
        let text = if continuation || attrs & 0x200 != 0 {
            continuation = false;
            String::new()
        } else if (0xd800..=0xdbff).contains(&code) {
            let second = bytes
                .get((column + 1) * 4..)
                .filter(|rest| rest.len() >= 4)
                .map(word);
            if let Some(low @ 0xdc00..=0xdfff) = second {
                continuation = true;
                String::from_utf16_lossy(&[code, low])
            } else {
                char::REPLACEMENT_CHARACTER.to_string()
            }
        } else {
            char::from_u32(u32::from(code))
                .filter(|c| !c.is_control())
                .unwrap_or(' ')
                .to_string()
        };
        let mut flags = 0;
        if attrs & 0x4000 != 0 {
            flags |= CellStyle::INVERSE;
        }
        if attrs & 0x8000 != 0 {
            flags |= CellStyle::UNDERLINE;
        }
        row.push(Cell {
            text,
            style: CellStyle {
                foreground: color(attrs & 15, 7),
                background: color((attrs >> 4) & 15, 0),
                flags,
            },
            foreground: palette[usize::from(attrs & 15)],
            background: palette[usize::from((attrs >> 4) & 15)],
            selected: false,
        });
    }
    row
}

pub(super) fn decode(bytes: &[u8]) -> Result<View> {
    ensure!(bytes.len() >= HEADER);
    let (w, h) = (word(bytes), word(&bytes[2..]));
    ensure!((1..=1024).contains(&w) && (1..=512).contains(&h));
    ensure!(bytes.len() == HEADER + usize::from(w) * usize::from(h) * 4);
    let (x, y) = (word(&bytes[4..]), word(&bytes[6..]));
    let palette = std::array::from_fn(|index| {
        let at = 12 + index * 4;
        Rgb(bytes[at], bytes[at + 1], bytes[at + 2])
    });
    let rows = bytes[HEADER..]
        .chunks_exact(usize::from(w) * 4)
        .map(|bytes| line(bytes, &palette))
        .collect();
    Ok(View {
        frame: Frame {
            rows,
            cursor: (x < w && y < h).then_some((x, y)),
            background: Rgb(15, 17, 21),
        },
        offset: word(&bytes[8..]),
        history: word(&bytes[10..]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_cursor_and_unicode_are_from_the_original_window() {
        let words = [
            4u16, 1, 3, 0, 0, 42, 0x41, 4, 0xd83d, 7, 0xde80, 7, 0, 0x8017,
        ];
        let mut bytes: Vec<_> = words.into_iter().flat_map(u16::to_le_bytes).collect();
        let mut colors = [0u8; 64];
        colors[16..19].copy_from_slice(&[196, 31, 12]);
        bytes.splice(12..12, colors);
        let view = decode(&bytes).unwrap();
        assert_eq!(view.history, 42);
        assert_eq!(view.frame.cursor, Some((3, 0)));
        let row = &view.frame.rows[0];
        assert_eq!(row[0].style.foreground, ColorSource::Palette(1));
        assert_eq!(row[0].foreground, Rgb(196, 31, 12));
        assert_eq!(row[1].text, "🚀");
        assert!(row[2].text.is_empty());
        assert_eq!(row[3].style.background, ColorSource::Palette(4));
        assert!(row[3].style.has(CellStyle::UNDERLINE));
        for cut in 0..bytes.len() {
            assert!(decode(&bytes[..cut]).is_err());
        }
    }
}
