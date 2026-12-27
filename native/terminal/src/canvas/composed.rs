//! What an input method needs from a terminal: the place of the next letter,
//! and the word that someone is still composing. The system doesn't draw that
//! word, and the program doesn't know it yet.
use super::{Grid, Letters, paint};
use crate::{Cell, Rgb, terminal_look::TerminalLook, ui::Density};
use egui::{FontId, Rect, Ui, Vec2, emath::GuiRounding as _, output::IMEOutput};
use togle_session::CellStyle;
use unicode_width::UnicodeWidthChar as _;

/// A single line under the letters.
const LINE: u16 = 1 << 8;

/// Keeps the input method on, with its list of candidates at this cell. `rect`
/// is the drawn screen.
pub fn words_at(ui: &Ui, grid: &Grid<'_>, rect: Rect, (x, y): (u16, u16)) {
    let cell = grid.cell(ui);
    let at = rect.min + Vec2::new(f32::from(x), f32::from(y)) * cell;
    // The row can be out of sight in a low pane.
    let clip = ui.clip_rect();
    let place = Rect::from_min_size(at.min(clip.max - cell).max(clip.min), cell);
    ui.ctx().output_mut(|output| {
        // The window reads only `rect`. The whole terminal there would put the
        // list below the pane. Words that still wait for this terminal have
        // their own place.
        output.ime.get_or_insert(IMEOutput {
            rect: place,
            cursor_rect: place.with_max_x(place.left() + 1.),
        });
    });
}

/// Draws that word over the cells from this one on.
pub fn draw_composed(ui: &Ui, grid: &Grid<'_>, rect: Rect, (x, y): (u16, u16), word: &str) {
    let rows = &grid.frame.rows;
    let columns = rows.first().map_or(0, Vec::len);
    let mut cells = cells(word, grid.frame.background);
    // The end of a long one stays in sight.
    cells.drain(..cells.len().saturating_sub(columns));
    if cells.is_empty() {
        return;
    }
    let letters = Letters::of(ui, Density::Desktop);
    let (cell, scale) = letters.fitted(ui, grid.frame, grid.room);
    let left = usize::from(x).min(columns - cells.len());
    let top = usize::from(y).min(rows.len() - 1);
    let at = rect.min + Vec2::new(left as f32, top as f32) * cell;
    let size = Vec2::new(cells.len() as f32, 1.) * cell;
    let place = Rect::from_min_size(at, size).round_to_pixels(ui.pixels_per_point());
    let style = paint::Style {
        palette: TerminalLook::of(ui.ctx()).palette(ui.visuals()),
        font: FontId::monospace(letters.size * scale),
        cell,
        shape: grid.cursor,
        solid: false,
        show_cursor: false,
    };
    paint::row(ui, place, &cells, &style);
}

/// A wide letter takes two cells, as on the screen of the program.
fn cells(word: &str, background: Rgb) -> Vec<Cell> {
    let mut cells: Vec<Cell> = Vec::new();
    for letter in word.chars() {
        let mut cell = Cell {
            style: CellStyle {
                flags: LINE,
                ..CellStyle::default()
            },
            text: letter.into(),
            foreground: Rgb::default(),
            background,
            selected: false,
        };
        match letter.width() {
            None => {}
            Some(0) => {
                let last = cells.iter_mut().rfind(|cell| !cell.text.is_empty());
                last.into_iter().for_each(|cell| cell.text.push(letter));
            }
            Some(1) => cells.push(cell),
            Some(_) => {
                cells.push(cell.clone());
                cell.text.clear();
                cells.push(cell);
            }
        }
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_take_the_cells_that_they_will_have() {
        let texts = |word| {
            let cells = cells(word, Rgb::default()).into_iter();
            cells.map(|cell| cell.text).collect::<Vec<_>>().join("|")
        };
        assert_eq!(texts("ab"), "a|b");
        assert_eq!(texts("한a"), "한||a");
        assert_eq!(texts("e\u{301}\u{7}"), "e\u{301}");
        assert_eq!(texts("か\u{3099}"), "か\u{3099}|");
    }
}
