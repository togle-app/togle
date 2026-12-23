//! Terminals with made-up words in every palette, and the controls for their
//! look.
use super::super::{Shot, Studio, theme};
use eframe::egui::{CentralPanel, Context, Frame as Page, Rect, Ui, UiBuilder, pos2, vec2};
use togle_native_terminal::{
    Cell, Frame, Rgb,
    canvas::{Grid, Selection, draw_selectable_terminal, draw_touch_terminal},
    terminal_look::{Scheme, TerminalLook, controls},
    ui::Density,
};
use togle_session::{CellStyle, ColorSource, CursorShape, TerminalMarks};
use unicode_width::UnicodeWidthChar;

const COLS: usize = 46;
const NAMES: [&str; 8] = [
    "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
];

pub fn draw(studio: &Studio) {
    let frame = sample();
    for (name, size, scale) in [
        ("terminals-10", 10., 1.),
        ("terminals-13", 13., 1.),
        ("terminals-20", 20., 1.),
        ("terminals-13-wide", 13., 1.5),
    ] {
        let cell = vec2(size * 0.62, size * 1.18);
        let pane = vec2(COLS as f32, frame.rows.len() as f32 + 1.) * cell + vec2(16., 0.);
        let shot = Shot {
            name,
            size: [pane.x * 3., pane.y * 2.],
            scale,
            phone: false,
        };
        studio.shot(shot, |ctx| {
            page(ctx, |ui| {
                for (index, scheme) in Scheme::ALL.into_iter().enumerate() {
                    let look = TerminalLook {
                        scheme,
                        size: Some(size),
                        ..Default::default()
                    };
                    let place = vec2((index % 3) as f32, (index / 3) as f32) * pane;
                    let place = Rect::from_min_size(place.to_pos2(), pane);
                    terminal(ui, &frame, place, look, CursorShape::Block);
                }
                // The other two ways that a cursor can look.
                let place = Rect::from_min_size(pos2(pane.x * 2., pane.y), pane);
                let look = TerminalLook {
                    size: Some(size),
                    ..Default::default()
                };
                let (above, below) = place.split_top_bottom_at_fraction(0.5);
                let last = Frame {
                    rows: frame.rows[frame.rows.len() - 3..].to_vec(),
                    cursor: frame.cursor.map(|(x, _)| (x, 2)),
                    background: frame.background,
                };
                terminal(ui, &last, above, look, CursorShape::Bar);
                terminal(ui, &last, below, look, CursorShape::Underline);
            });
        });
    }
    for (name, width, height, density) in [
        ("terminal-look-settings", 600., 220., Density::Desktop),
        ("terminal-look-menu", 326., 230., Density::Desktop),
        ("terminal-look-phone", 360., 360., Density::Touch),
    ] {
        let phone = density == Density::Touch;
        let shot = Shot {
            name,
            size: [width, height],
            scale: 2.,
            phone,
        };
        studio.press(shot, &["Solarized", "Larger text"], |ctx| {
            page(ctx, |ui| {
                Page::NONE
                    .inner_margin(14)
                    .show(ui, |ui| controls(ui, density));
            });
        });
    }
    let shot = Shot {
        name: "terminal-phone",
        size: [360., 400.],
        scale: 2.,
        phone: true,
    };
    studio.shot(shot, |ctx| {
        page(ctx, |ui| {
            draw_touch_terminal(ui, &frame, None, 400.);
        });
    });
}

fn page(ctx: &Context, add: impl FnOnce(&mut Ui)) {
    let colors = theme::palette(&ctx.style().visuals);
    let page = CentralPanel::default().frame(Page::NONE.fill(colors.surface));
    page.show(ctx, add);
}

/// A pane that has the keyboard, with some marked words.
fn terminal(ui: &mut Ui, frame: &Frame, place: Rect, look: TerminalLook, cursor: CursorShape) {
    look.set(ui.ctx());
    let background = look.palette(ui.visuals()).background;
    ui.painter().rect_filled(place, 0, background);
    let room = place.shrink2(vec2(8., 4.));
    let mut ui = ui.new_child(
        UiBuilder::new()
            .id_salt(place.min.to_vec2().to_string())
            .max_rect(room),
    );
    let grid = ui.make_persistent_id("terminal-grid");
    ui.memory_mut(|memory| memory.request_focus(grid));
    let grid = Grid {
        frame,
        marks: &TerminalMarks::default(),
        room: Some(room.size()),
        title: "Sample",
        typing: true,
        cursor,
    };
    draw_selectable_terminal(&mut ui, &grid, &mut Selection::default(), |_| {});
}

fn style(color: Option<u8>, flags: u16) -> CellStyle {
    CellStyle {
        foreground: color.map_or(ColorSource::Default, ColorSource::Palette),
        background: ColorSource::Default,
        flags,
    }
}

fn add(row: &mut Vec<Cell>, text: &str, style: CellStyle) {
    for letter in text.chars() {
        let cell = Cell {
            text: letter.to_string(),
            foreground: Rgb(230, 232, 238),
            background: Rgb(15, 18, 23),
            style,
            selected: false,
        };
        let wide = letter.width() == Some(2);
        row.push(cell.clone());
        if wide {
            let text = String::new();
            row.push(Cell { text, ..cell });
        }
    }
}

fn sample() -> Frame {
    let plain = style(None, 0);
    let color = |color| style(Some(color), 0);
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let mut line = |parts: &[(&str, CellStyle)]| {
        let mut row = Vec::new();
        for (text, style) in parts {
            add(&mut row, text, *style);
        }
        rows.push(row);
    };
    // A prompt with the marks that fill their cells.
    let on = |ink, paper| CellStyle {
        background: ColorSource::Palette(paper),
        ..style(Some(ink), 0)
    };
    line(&[
        (" storefront ", on(0, 4)),
        ("\u{e0b0}", on(4, 2)),
        (" main ", on(0, 2)),
        ("\u{e0b0}", color(2)),
        (" make test", plain),
    ]);
    for (mark, ink, name, time) in [
        ("✓", 2, " Dates                ", "3 ms"),
        ("✓", 2, " CSV export          ", "12 ms"),
        ("✗", 1, " Refunds            ", "failed"),
    ] {
        line(&[(mark, color(ink)), (name, plain), (time, color(8))]);
    }
    line(&[
        ("bold", style(None, CellStyle::BOLD)),
        (" ", plain),
        ("faint", style(None, CellStyle::FAINT)),
        (" ", plain),
        ("italic", style(None, CellStyle::ITALIC)),
        (" ", plain),
        ("under", style(None, 1 << 8)),
        (" ", plain),
        ("strike", style(None, CellStyle::STRIKE)),
        (" ", plain),
        ("inverse", style(None, CellStyle::INVERSE)),
        (" 🚀 😀", plain),
    ]);
    line(&[
        ("These words are marked, ", plain),
        ("and the rest is not.", color(4)),
    ]);
    for text in [
        "┌─────────┬──────┐ ╔═══╦═══╗ ╭───╮ ┏━━┳━━┓",
        "│ Passed  │   17 │ ║ a ║ b ║ │ r │ ┃  ┃  ┃",
        "├─────────┼──────┤ ╠═══╬═══╣ ╰───╯ ┣━━╋━━┫",
        "│ Failed  │    1 │ ║ c ║ d ║ ╱╲╳┄┈ ┃  ┃  ┃",
        "└─────────┴──────┘ ╚═══╩═══╝ ╭─┬─╮ ┗━━┻━━┛",
        "▁▂▃▄▅▆▇█ ▏▎▍▌▋▊▉█ ░░▒▒▓▓██ ▖▗▘▝▚▞▙▟ ▛▜",
        "▐██████▌ ▄▄▄▄▄▄ ▀▀▀▀▀▀ ██  ██",
        "▐██████▌ ▀▀▀▀▀▀ ▄▄▄▄▄▄   ██",
    ] {
        line(&[(text, color(6))]);
    }
    for bright in [0, 8] {
        let parts: Vec<_> = (0..8)
            .map(|index| ("█████", color(bright + index)))
            .collect();
        line(&parts);
        let names: Vec<_> = (0..8)
            .map(|index| {
                (
                    &NAMES[index][..NAMES[index].len().min(5)],
                    color(bright + index as u8),
                )
            })
            .flat_map(|name| [name, (" ", plain)])
            .collect();
        line(&names);
    }
    line(&[
        ("❯ ", style(Some(5), CellStyle::BOLD)),
        ("git status", plain),
    ]);
    let row = rows.len() - 1;
    for row in &mut rows {
        let left = COLS.saturating_sub(row.len());
        add(row, &" ".repeat(left), plain);
        row.truncate(COLS);
    }
    for cell in &mut rows[5][6..22] {
        cell.selected = true;
    }
    Frame {
        rows,
        background: Rgb(15, 18, 23),
        cursor: Some((6, row as u16)),
    }
}
