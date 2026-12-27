use super::*;
use crate::{Rgb, terminal_look::TerminalLook};
use egui::{Context, Pos2, Visuals, epaint::ClippedShape, pos2, vec2};
use togle_session::ColorSource;

fn cell(text: &str) -> Cell {
    Cell {
        text: text.to_owned(),
        style: CellStyle::default(),
        foreground: Rgb(245, 247, 255),
        background: Rgb(17, 21, 28),
        selected: false,
    }
}

struct Screen {
    ctx: Context,
    frame: Frame,
    style: Style,
    clip: Rect,
    marked: Option<(usize, usize)>,
}

impl Screen {
    fn new(rows: &[&str]) -> Self {
        Self {
            ctx: Context::default(),
            frame: Frame {
                rows: rows
                    .iter()
                    .map(|s| s.chars().map(|c| cell(&c.to_string())).collect())
                    .collect(),
                cursor: None,
                background: Rgb::default(),
            },
            style: Style {
                palette: TerminalLook::default().palette(&Visuals::dark()),
                font: FontId::monospace(13.),
                cell: vec2(8., 15.),
                shape: CursorShape::Block,
                solid: true,
                show_cursor: true,
            },
            clip: Rect::from_min_size(Pos2::ZERO, vec2(800., 600.)),
            marked: None,
        }
    }

    fn draw(&self) -> (Arc<Page>, Vec<egui::epaint::ClippedShape>) {
        let mut page = None;
        let output = self.ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let rect = ui.max_rect();
                    ui.set_clip_rect(self.clip);
                    grid(
                        ui,
                        rect,
                        &self.frame,
                        self.frame.cursor,
                        &self.style,
                        |x, y, selected| selected || self.marked == Some((x, y)),
                    );
                    page = Page::current(ui);
                });
        });
        (page.unwrap(), output.shapes)
    }
}

#[test]
fn blink_reuses_every_row_and_clips_the_overlay_to_both_halves_of_a_wide_cell() {
    let mut screen = Screen::new(&["top", "", "bottom"]);
    screen.frame.rows[1] = vec![cell("雪"), cell(""), cell("e\u{301}")];
    screen.frame.cursor = Some((1, 1));
    let (on, visible) = screen.draw();
    screen.style.show_cursor = false;
    let (off, hidden) = screen.draw();
    let span = Rect::from_min_size(pos2(0., 15.), vec2(16., 15.));
    assert!(visible.len() > hidden.len());
    assert!(visible[hidden.len()..].iter().all(|s| s.clip_rect == span));
    for y in 0..3 {
        assert!(Arc::ptr_eq(&on.rows[y], &off.rows[y]));
    }
    for (shape, solid) in [
        (CursorShape::Bar, true),
        (CursorShape::Underline, true),
        (CursorShape::Block, false),
    ] {
        screen.style.shape = shape;
        screen.style.solid = solid;
        screen.style.show_cursor = true;
        let (overlay, shown) = screen.draw();
        assert!(Arc::ptr_eq(&off.rows[1], &overlay.rows[1]));
        assert_eq!(shown.len(), hidden.len() + 1);
    }
}

#[test]
fn cached_letters_move_with_scrollback_in_either_direction() {
    let mut screen = Screen::new(&["one", "two", "three"]);
    screen.frame.rows[1][0].style.flags = CellStyle::BOLD | CellStyle::UNDERLINE;
    screen.frame.rows[2][1] = cell("┤");
    let (before, original) = screen.draw();
    let first = screen.frame.rows.remove(0);
    screen.frame.rows.push(vec![cell("4")]);
    let (after, _) = screen.draw();
    assert!(Arc::ptr_eq(&before.rows[1], &after.rows[0]));
    assert!(Arc::ptr_eq(&before.rows[2], &after.rows[1]));
    screen.frame.rows.pop();
    screen.frame.rows.insert(0, first);
    let (back, restored) = screen.draw();
    assert!(Arc::ptr_eq(&back.rows[1], &after.rows[0]));
    assert!(Arc::ptr_eq(&back.rows[2], &after.rows[1]));
    assert_eq!(original, restored);
}

/// Lines with letters, colors, a box, a wide letter and a line below, on a
/// screen with this scale.
fn lines_at(scale: f32) -> Screen {
    let lines: Vec<_> = (0..40).map(|line| format!("│ line {line} ┤")).collect();
    let mut screen = Screen::new(&lines.iter().map(String::as_str).collect::<Vec<_>>());
    for row in &mut screen.frame.rows {
        row[3].foreground = Rgb(200, 90, 90);
        row[4].style.flags = CellStyle::BOLD | CellStyle::UNDERLINE;
        row[5].background = Rgb(20, 60, 40);
        row.extend([cell("雪"), cell("")]);
    }
    screen.ctx.set_pixels_per_point(scale);
    screen.style.cell = (vec2(8., 15.) * scale).round() / scale;
    // The first frame still has the scale from before.
    screen.draw();
    screen
}

#[test]
fn a_moved_line_keeps_its_letters_at_every_scale_of_a_screen() {
    for scale in [1., 1.25, 1.5, 1.75, 2., 2.25, 3.] {
        let mut screen = lines_at(scale);
        for lines in [1, 3] {
            let (before, _) = screen.draw();
            screen.frame.rows.rotate_left(lines);
            let (after, _) = screen.draw();
            let kept = |y: &usize| Arc::ptr_eq(&after.rows[*y], &before.rows[y + lines]);
            let kept = (0..40 - lines).filter(kept).count();
            assert_eq!(kept, 40 - lines, "{lines} lines at a scale of {scale}");
        }
    }
}

/// The lines of a box and below letters, apart from everything else. Egui draws
/// a rectangle of up to two pixels as a line and a thicker one as an area. Both
/// cover the same pixels, but the last digits decide it for exactly two.
fn thin_lines(shapes: Vec<ClippedShape>, scale: f32) -> (Vec<(Rect, Color32)>, Vec<ClippedShape>) {
    let mut thin = Vec::new();
    let mut rest = shapes;
    rest.retain(|shape| match &shape.shape {
        Shape::Rect(line) if line.rect.size().min_elem() * scale < 2.5 => {
            thin.push((line.rect, line.fill));
            false
        }
        _ => true,
    });
    (thin, rest)
}

#[test]
fn a_moved_line_lies_on_the_same_pixels_as_a_new_one() {
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let mut screen = lines_at(scale);
        for lines in [1, 3, 36] {
            screen.draw();
            screen.frame.rows.rotate_left(lines);
            let (moved, shapes) = screen.draw();
            let (thin, shapes) = thin_lines(shapes, scale);
            let shown = screen.ctx.tessellate(shapes, scale);
            screen
                .ctx
                .memory_mut(|memory| memory.caches.cache::<cache::Pages>().evict_cache());
            let (new, shapes) = screen.draw();
            let (new_thin, shapes) = thin_lines(shapes, scale);
            let fresh = screen.ctx.tessellate(shapes, scale);
            assert!(!thin.is_empty());
            assert_eq!(thin.len(), new_thin.len());
            for ((a, ink), (b, new_ink)) in thin.iter().zip(&new_thin) {
                let apart = (a.min - b.min).abs().max((a.max - b.max).abs()).max_elem();
                assert!(apart * scale < 0.01, "{a} and {b} at a scale of {scale}");
                assert_eq!(ink, new_ink);
            }
            assert!(
                !Arc::ptr_eq(&moved.rows[0], &new.rows[0]),
                "it is laid out anew"
            );
            assert_eq!(shown.len(), fresh.len());
            for (shown, fresh) in shown.iter().zip(&fresh) {
                use egui::epaint::Primitive::Mesh;
                let (Mesh(shown), Mesh(fresh)) = (&shown.primitive, &fresh.primitive) else {
                    unreachable!("a terminal has only triangles")
                };
                assert_eq!(shown.indices, fresh.indices);
                assert_eq!(shown.vertices.len(), fresh.vertices.len());
                for (a, b) in shown.vertices.iter().zip(&fresh.vertices) {
                    let apart = (a.pos - b.pos).abs().max_elem() * scale;
                    assert!(apart < 0.01, "{apart} pixels at a scale of {scale}");
                    assert_eq!((a.uv, a.color), (b.uv, b.color));
                }
            }
        }
    }
}

#[test]
fn a_line_that_gets_one_pixel_more_is_a_new_row() {
    let mut screen = lines_at(1.);
    // Rows of 15 and 16 pixels take turns.
    screen.style.cell.y = 15.5;
    let (before, _) = screen.draw();
    screen.frame.rows.rotate_left(1);
    let (after, _) = screen.draw();
    for y in 0..39 {
        assert!(!Arc::ptr_eq(&after.rows[y], &before.rows[y + 1]), "row {y}");
    }
}

#[test]
fn unchanged_bytes_with_different_cell_boundaries_or_ink_are_a_new_row() {
    let mut cells = vec![cell("e\u{301}"), cell(""), cell("private")];
    cells[2].style.flags = CellStyle::HIDDEN;
    let row = Row::new(&cells, |_| false, 0., 12.);
    assert_eq!(row.text(0..3), "e\u{301}");
    let same = |cells: &[Cell]| row.matches(cells, |_| false, 12.);
    assert!(same(&cells));
    cells[0] = cell("e");
    cells[1] = cell("\u{301}");
    assert!(!same(&cells));
    cells[0] = cell("e\u{301}");
    cells[1] = cell("");
    cells[0].style.foreground = ColorSource::Direct;
    assert!(!same(&cells));
    cells[0].style.foreground = ColorSource::Default;
    cells[1].style.background = ColorSource::Palette(2);
    assert!(!same(&cells));
}

#[test]
fn clip_selection_font_and_theme_cannot_reuse_stale_output() {
    let mut screen = Screen::new(&[&"x".repeat(RUN_CELLS), "more", "last"]);
    screen.frame.rows[0].extend(["雪", "", "h", "i", "j", "k"].map(cell));
    let (before, _) = screen.draw();
    let (steady, _) = screen.draw();
    assert!(Arc::ptr_eq(&before.rows[0], &steady.rows[0]));
    screen.marked = Some((RUN_CELLS + 2, 0));
    let (marked, _) = screen.draw();
    assert!(!Arc::ptr_eq(&marked.rows[0], &steady.rows[0]));
    assert!(Arc::ptr_eq(&marked.rows[1], &steady.rows[1]));
    let left = RUN_CELLS as f32 * screen.style.cell.x;
    screen.clip = Rect::from_min_max(pos2(left + 10., 0.), pos2(left + 32., 15.));
    let (clipped, _) = screen.draw();
    assert_eq!(clipped.rows.len(), 2);
    assert_eq!(clipped.rows[0].text(0..5), "雪hij");
    assert!(clipped.rows[0].selected(2));
    screen.style.font.size += 2.;
    let (bigger, _) = screen.draw();
    assert!(!Arc::ptr_eq(&clipped.rows[0], &bigger.rows[0]));
    screen.style.palette = TerminalLook::default().palette(&Visuals::light());
    let (light, _) = screen.draw();
    assert!(!Arc::ptr_eq(&light.rows[0], &bigger.rows[0]));
    screen.ctx.set_pixels_per_point(2.);
    let (zoomed, _) = screen.draw();
    assert!(!Arc::ptr_eq(&zoomed.rows[0], &light.rows[0]));
}

#[test]
fn blank_padding_skips_text_layout_without_dropping_ink_or_decoration() {
    let mut screen = Screen::new(&["     ", "     "]);
    screen.frame.rows[0][1].style.flags = CellStyle::UNDERLINE;
    screen.marked = Some((3, 0));
    let (page, _) = screen.draw();
    let first = &page.rows[0].shapes;
    assert_eq!(first.len(), 2);
    assert!(first.iter().all(|s| matches!(s, Shape::Rect(_))));
    assert!(page.rows[1].shapes.is_empty());
}

#[test]
fn a_small_edit_reuses_the_rest_of_a_long_line_and_hidden_pages_expire() {
    let mut screen = Screen::new(&[&"x".repeat(160)]);
    screen.style.cell.x = 4.;
    let (first, _) = screen.draw();
    screen.frame.rows[0][1] = cell("a");
    let (next, _) = screen.draw();
    let glyphs = |page: &Page| {
        page.rows[0]
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text(text) => Some(text.galley.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let (before, after) = (glyphs(&first), glyphs(&next));
    assert!(before.len() > 1 && before.len() == after.len());
    assert!(!Arc::ptr_eq(&before[0], &after[0]));
    assert!(
        before[1..]
            .iter()
            .zip(&after[1..])
            .all(|(a, b)| Arc::ptr_eq(a, b))
    );
    let cached = Arc::downgrade(&next);
    drop(next);
    assert!(cached.upgrade().is_some());
    let _ = screen.ctx.run(Default::default(), |_| {});
    assert!(cached.upgrade().is_none());
}

#[test]
fn adjacent_ansi_colors_and_blinks_share_layout_without_moving_characters() {
    let mut screen = Screen::new(&["terminal"]);
    screen.style.cell.x = 7.25;
    let positions = |row: &Row| {
        let mut runs = row.shapes.iter().filter_map(|shape| match shape {
            Shape::Text(text) => Some(text),
            _ => None,
        });
        let text = runs.next().unwrap();
        assert!(runs.next().is_none());
        text.galley.rows[0]
            .glyphs
            .iter()
            .map(|g| g.pos)
            .collect::<Vec<_>>()
    };
    let (plain, _) = screen.draw();
    for (i, cell) in screen.frame.rows[0].iter_mut().enumerate() {
        cell.style.foreground = ColorSource::Palette(i as u8 + 1);
    }
    let (colored, _) = screen.draw();
    assert_eq!(positions(&colored.rows[0]), positions(&plain.rows[0]));
    let [Shape::Text(text)] = &colored.rows[0].shapes[..] else {
        unreachable!()
    };
    assert!(text.galley.job.sections.len() > 1);
    for part in &mut screen.frame.rows[0] {
        part.style.flags = CellStyle::UNDERLINE;
    }
    screen.frame.cursor = Some((3, 0));
    let (underlined, _) = screen.draw();
    assert_eq!(positions(&underlined.rows[0]), positions(&plain.rows[0]));
}

/// Optional CPU comparison with the same warm font cache on both sides.
/// Run with default fonts and --ignored --nocapture. The timings include
/// egui painting and tessellation, excluding GPU submission and transport.
#[test]
#[ignore = "manual terminal rendering benchmark"]
fn benchmark_terminal_frames() {
    use std::{hint::black_box, time::Instant};
    for (cols, rows, size, font, dpi) in [
        (220, 58, vec2(8., 15.), 13., 1.),
        (80, 40, vec2(4.5, 9.5), 7.5, 2.),
    ] {
        let make_screen = || {
            let mut screen = Screen::new(&[]);
            screen.ctx.set_pixels_per_point(dpi);
            screen.style.cell = size;
            screen.style.font.size = font;
            screen.clip = Rect::from_min_size(Pos2::ZERO, size * vec2(cols as f32, rows as f32));
            screen.frame.cursor = Some((5, rows as u16 - 1));
            screen.frame.rows = (0..rows)
                .map(|y| {
                    format!("{y:04}   let result = render_shell(&mut host, ready, key)?;    ")
                        .chars()
                        .cycle()
                        .take(cols)
                        .enumerate()
                        .map(|(x, c)| {
                            let mut item = cell(&c.to_string());
                            item.style.foreground = ColorSource::Palette((x / 9 % 16) as u8);
                            item
                        })
                        .collect()
                })
                .collect();
            screen
        };
        for mode in ["blink", "edit", "scroll"] {
            let mut screens = [make_screen(), make_screen()];
            let mut samples = [vec![], vec![]];
            for n in 0..36 {
                // Alternate which path runs first, discarding five warmups.
                for side in [n % 2, 1 - n % 2] {
                    let screen = &mut screens[side];
                    if side == 0 {
                        // Evict only the terminal rows, not the glyph atlas.
                        screen
                            .ctx
                            .memory_mut(|m| m.caches.cache::<cache::Pages>().evict_cache());
                    }
                    let position = 6 + n;
                    match mode {
                        "blink" => screen.style.show_cursor = n % 2 == 0,
                        "edit" => {
                            screen.frame.rows[rows - 1][position].text = "X".into();
                            screen.frame.cursor = Some(((position + 1) as u16, rows as u16 - 1));
                        }
                        _ => {
                            screen.frame.rows.rotate_left(1);
                            screen.frame.rows[rows - 1][position].text = "!".into();
                        }
                    }
                    let start = Instant::now();
                    let (_, shapes) = screen.draw();
                    let paint = start.elapsed().as_micros();
                    let output =
                        black_box(screen.ctx.tessellate(shapes, screen.ctx.pixels_per_point()));
                    let total = start.elapsed().as_micros();
                    if n >= 5 {
                        samples[side].push((paint, total));
                    }
                    drop(output);
                }
            }
            for (label, sample) in ["rebuild", "reuse"].into_iter().zip(samples) {
                let (mut paint, mut total): (Vec<_>, Vec<_>) = sample.into_iter().unzip();
                paint.sort_unstable();
                total.sort_unstable();
                let (mid, tail) = (paint.len() / 2, paint.len() * 9 / 10);
                println!(
                    "{cols}x{rows} {mode} {label} us p50/p90 paint {}/{} with tessellation {}/{}",
                    paint[mid], paint[tail], total[mid], total[tail]
                );
            }
        }
    }
}
