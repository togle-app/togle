//! ConPTY and several CLIs hide the cursor while redrawing a prompt. A
//! snapshot may fall between DECTCEM reset and set, even with no change to
//! the prompt itself. Keep only the last *paint position* across that gap.
use crate::Frame;
use egui::{Id, Rect, Response, Ui, Vec2};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::Duration,
};

// A split local redraw can take a full 40 ms poll on an older host.
// Never extend the deadline when more hidden snapshots arrive.
const GRACE: f64 = 0.060;
type Position = (u16, u16);

#[derive(Clone, Copy, PartialEq)]
struct View {
    pane: Id,
    rect: Rect,
    cell: Vec2,
    rows: usize,
}

#[derive(Clone, Copy)]
struct Last {
    at: Position,
    view: View,
    line: u64,
    tick: u64,
    hidden_since: Option<f64>,
}

// Never retain terminal text, duplicate a screen, or mask an edit. Include
// inverse video so a CLI drawing its own caret takes over immediately.
fn line(frame: &Frame, (x, y): Position) -> Option<u64> {
    let row = frame.rows.get(usize::from(y))?;
    row.get(usize::from(x))?;
    let mut hash = DefaultHasher::new();
    for cell in row {
        cell.style.flags.hash(&mut hash);
        cell.selected.hash(&mut hash);
        cell.text.hash(&mut hash);
    }
    Some(hash.finish())
}

fn update(
    last: &mut Option<Last>,
    frame: &Frame,
    view: View,
    tick: u64,
    now: f64,
) -> (Option<Position>, Option<f64>) {
    let previous = last.take();
    if let Some(at) = frame.cursor {
        if let Some(line) = line(frame, at) {
            *last = Some(Last {
                at,
                view,
                line,
                tick,
                hidden_since: None,
            });
            return (Some(at), None);
        }
    } else if let Some(mut old) = previous
        && old.view == view
        && tick.saturating_sub(old.tick) <= 1
        && line(frame, old.at) == Some(old.line)
    {
        let elapsed = now - *old.hidden_since.get_or_insert(now);
        if (0.0..GRACE).contains(&elapsed) {
            old.tick = tick;
            *last = Some(old);
            return (Some(old.at), Some(GRACE - elapsed));
        }
    }
    (None, None)
}

pub(super) fn position(
    ui: &Ui,
    response: &Response,
    frame: &Frame,
    title: &str,
    typing: bool,
    cell: Vec2,
) -> Option<Position> {
    let view = View {
        pane: response.id.with((title, typing)),
        rect: response.rect,
        cell,
        rows: frame.rows.len(),
    };
    let tick = ui.ctx().cumulative_frame_nr();
    let (now, predicted) = ui.input(|i| (i.time, i.predicted_dt));
    let (position, wake) = ui.data_mut(|data| {
        let last = data.get_temp_mut_or_default(response.id.with("terminal-cursor-position"));
        update(last, frame, view, tick, now)
    });
    if let Some(wait) = wake {
        // The last byte may have been an intentional hide. In that case
        // there is no more terminal output to wake this pane.
        let wait = wait + f64::from(predicted.clamp(0., 0.1));
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(wait));
    }
    position
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cell, Rgb};
    use togle_session::CellStyle;

    fn prompt() -> (Frame, View) {
        let blank = Cell {
            text: String::new(),
            style: CellStyle::default(),
            foreground: Rgb(222, 222, 222),
            background: Rgb::default(),
            selected: false,
        };
        let mut frame = Frame {
            rows: vec![vec![blank; 12]; 3],
            background: Rgb::default(),
            cursor: Some((2, 1)),
        };
        frame.rows[1][0].text = ">".into();
        let view = View {
            pane: Id::new("first"),
            rect: Rect::EVERYTHING,
            cell: Vec2::new(8., 15.),
            rows: frame.rows.len(),
        };
        (frame, view)
    }

    #[test]
    fn split_redraws_keep_the_cursor_while_other_lines_change() {
        let (mut frame, view) = prompt();
        let mut last = None;
        let at = frame.cursor;
        for (tick, visible) in [true, false, true, false, true].into_iter().enumerate() {
            frame.cursor = if visible { at } else { None };
            frame.rows[0][1].text = tick.to_string();
            let (shown, wake) = update(&mut last, &frame, view, tick as u64, tick as f64 * 0.042);
            assert_eq!(shown, at);
            assert_eq!(wake, (!visible).then_some(GRACE));
        }
    }

    #[test]
    fn a_real_hide_expires_once_and_never_creates_a_caret() {
        let (mut frame, view) = prompt();
        let mut last = None;
        let shown = frame.cursor.take();
        assert_eq!(update(&mut last, &frame, view, 0, 0.), (None, None));
        frame.cursor = shown;
        update(&mut last, &frame, view, 1, 0.1);
        frame.cursor = None;
        assert_eq!(
            update(&mut last, &frame, view, 2, 0.2),
            (shown, Some(GRACE))
        );
        let (position, next) = update(&mut last, &frame, view, 3, 0.255);
        assert_eq!(position, shown);
        assert!(next.unwrap() < 0.006);
        for tick in 4..9 {
            assert_eq!(update(&mut last, &frame, view, tick, 0.261), (None, None));
        }
        assert!(last.is_none());
    }

    #[test]
    fn edits_inverse_carets_resizes_and_pane_switches_cancel_a_pending_hide() {
        for case in 0..7 {
            let (mut frame, mut view) = prompt();
            let mut last = None;
            update(&mut last, &frame, view, 0, 0.);
            frame.cursor = None;
            update(&mut last, &frame, view, 1, 0.01);
            let mut tick = 2;
            match case {
                0 => frame.rows[1][0].text.clear(),
                1 => frame.rows[1][2].style.flags = CellStyle::INVERSE,
                2 => view.cell.x += 1.,
                3 => view.pane = Id::new("second"),
                4 => tick = 4,
                5 => frame.rows[1].truncate(1),
                _ => frame.cursor = Some((60, 4)),
            }
            assert_eq!(update(&mut last, &frame, view, tick, 0.02), (None, None));
            assert!(last.is_none());
        }
    }
}
