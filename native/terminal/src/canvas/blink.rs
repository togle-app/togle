//! The caret is local to the visible pane. Blinking never modifies the VT
//! frame, requests a new screen or changes the position reported to the IME.
use crate::Frame;
use egui::{Event, Rect, Response, Ui, Vec2};
use std::time::Duration;

#[derive(Clone, Copy)]
struct Blink {
    origin: f64,
    last_frame: u64,
    cell: (u16, u16),
}

impl Blink {
    fn phase(
        &mut self,
        now: f64,
        frame: u64,
        cell: (u16, u16),
        input: bool,
        on: f64,
        off: f64,
    ) -> (bool, f64) {
        // Re-focus, revealing a hidden cursor and switching back to a pane
        // must all start with a full visible interval. Never reset on hover,
        // unrelated output, or delivery of an identical remote frame.
        if cell != self.cell
            || input
            || now < self.origin
            || frame.saturating_sub(self.last_frame) > 1
        {
            self.origin = now;
        }
        self.cell = cell;
        self.last_frame = frame;
        let elapsed = (now - self.origin) % (on + off);
        if elapsed < on {
            (true, on - elapsed)
        } else {
            (false, on + off - elapsed)
        }
    }
}

pub(super) fn visible(
    ui: &Ui,
    response: &Response,
    frame: &Frame,
    rect: Rect,
    cell: Vec2,
    active: bool,
) -> bool {
    let Some((x, y)) = frame.cursor else {
        return false;
    };
    let cursor = &ui.visuals().text_cursor;
    if !active || !cursor.blink {
        return true;
    }
    // Include both halves of a double-width character at a clip edge.
    let at = rect.min + egui::vec2(f32::from(x), f32::from(y)) * cell;
    let bounds = Rect::from_min_size(at, cell).expand2(egui::vec2(cell.x, 0.));
    if !ui.is_rect_visible(bounds)
        || frame
            .rows
            .get(y as usize)
            .is_none_or(|r| x as usize >= r.len())
    {
        return false;
    }
    let (on, off) = (
        f64::from(cursor.on_duration),
        f64::from(cursor.off_duration),
    );
    if !on.is_finite() || !off.is_finite() || on < 0.05 || off < 0.05 {
        return true;
    }
    let (now, predicted, key) = ui.input(|input| {
        let key = input.events.iter().any(|event| {
            matches!(
                event,
                Event::Key { pressed: true, .. } | Event::Text(_) | Event::Paste(_) | Event::Ime(_)
            )
        });
        (input.time, input.predicted_dt, key)
    });
    let fresh = key || response.gained_focus() || response.clicked();
    let tick = ui.ctx().cumulative_frame_nr();
    let (show, next) = ui.data_mut(|data| {
        data.get_temp_mut_or_insert_with(response.id.with("terminal-caret"), || Blink {
            origin: now,
            last_frame: tick,
            cell: (x, y),
        })
        .phase(now, tick, (x, y), fresh, on, off)
    });
    // egui subtracts predicted_dt from deferred repaints. Compensate so
    // waking just before the boundary doesn't spin at the display rate.
    let wait = next.clamp(0.001, 60.) + f64::from(predicted.clamp(0., 0.1));
    ui.ctx()
        .request_repaint_after(Duration::from_secs_f64(wait));
    show
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_desktop_and_touch_grids_blink_without_another_host_frame() {
        use super::super::{Drawing, Grid, Hands, Selection, draw_selectable_terminal};
        use crate::{Cell, Rgb, terminal_look::TerminalLook};
        use egui::{CentralPanel, Context, RawInput, ViewportId, epaint::Primitive};
        use togle_session::{CursorShape, TerminalMarks};
        let blank = Cell {
            text: " ".to_owned(),
            foreground: Rgb(255, 255, 255),
            background: Rgb::default(),
            selected: false,
            style: Default::default(),
        };
        let frame = Frame {
            cursor: Some((1, 0)),
            rows: vec![vec![blank; 10]],
            background: Rgb::default(),
        };
        for touch in [false, true] {
            let ctx = Context::default();
            crate::theme::apply(&ctx);
            let mut selection = Selection::default();
            let mut render = |time, focused, events, typing| {
                let input = RawInput {
                    time: Some(time),
                    focused,
                    events,
                    ..Default::default()
                };
                let output = ctx.run(input, |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        if touch {
                            Drawing::touch(&frame, None, 0., typing)
                                .show(ui, Hands::Touch(&mut selection));
                        } else {
                            let grid = Grid {
                                frame: &frame,
                                marks: &TerminalMarks::default(),
                                room: None,
                                title: "Terminal",
                                typing,
                                cursor: CursorShape::Block,
                            };
                            let (response, _) =
                                draw_selectable_terminal(ui, &grid, &mut selection, |_| {});
                            if time == 0. {
                                response.request_focus();
                            }
                        }
                    });
                });
                let color = ctx.style().visuals.clone();
                let cursor = TerminalLook::of(&ctx).palette(&color).cursor;
                let showing = ctx.tessellate(output.shapes, output.pixels_per_point)
                    .iter().any(|p| matches!(&p.primitive, Primitive::Mesh(mesh) if mesh.vertices.iter().any(|v| v.color == cursor)));
                let delay = output.viewport_output[&ViewportId::ROOT].repaint_delay;
                (
                    showing,
                    delay,
                    output.platform_output.ime.map(|i| i.cursor_rect),
                )
            };
            render(0., true, vec![], true);
            render(0.01, true, vec![], true);
            let (start, _, location) = render(0.05, true, vec![], true);
            assert!(start);
            let (blink, delay, after) = render(0.56, true, vec![], true);
            assert!(!blink, "cursor stayed visible, touch={touch}");
            assert_eq!(location, after, "a blink moved the composition anchor");
            assert_eq!(location.is_some(), !touch);
            assert!(
                delay >= Duration::from_millis(300) && delay <= Duration::from_millis(500),
                "{delay:?}"
            );
            assert!(render(1.06, true, vec![], true).0);
            assert!(!render(1.56, true, vec![], true).0);
            assert!(render(1.62, true, vec![Event::Text("x".into())], true).0);
            assert!(render(1.97, true, vec![], true).0);
            assert!(!render(2.2, true, vec![], true).0);
            // Inactive windows and read-only panes retain a quiet outline.
            for (t, focus, typing) in [(2.3, false, true), (2.9, true, false)] {
                let (outline, delay, _) = render(t, focus, vec![], typing);
                assert!(outline);
                assert!(
                    delay > Duration::from_secs(1) || delay.is_zero(),
                    "{delay:?}"
                );
            }
            assert!(render(3.6, true, vec![], true).0);
        }
    }

    #[test]
    fn only_the_phase_edges_need_a_repaint() {
        let mut blink = Blink {
            origin: 0.,
            last_frame: 0,
            cell: (2, 3),
        };
        let mut tick = |frame, now| blink.phase(now, frame, (2, 3), false, 0.5, 0.5);
        assert_eq!(tick(0, 0.), (true, 0.5));
        assert_eq!(tick(1, 0.375), (true, 0.125));
        assert_eq!(tick(2, 0.5), (false, 0.5));
        assert_eq!(tick(3, 0.75), (false, 0.25));
        assert_eq!(tick(4, 1.), (true, 0.5));
        // A delayed display or a sleeping window doesn't replay missed ticks.
        assert_eq!(tick(5, 42.75), (false, 0.25));
    }

    #[test]
    fn typing_moving_and_refocusing_immediately_reveal_the_cursor() {
        let mut blink = Blink {
            origin: 0.,
            last_frame: 0,
            cell: (2, 3),
        };
        assert!(!blink.phase(0.5, 1, (2, 3), false, 0.5, 0.5).0);
        assert!(blink.phase(0.6, 2, (2, 3), true, 0.5, 0.5).0);
        assert!(blink.phase(1.25, 3, (3, 3), false, 0.5, 0.5).0);
        assert!(blink.phase(2., 6, (3, 3), false, 0.5, 0.5).0);
        assert!(!blink.phase(2.5, 7, (3, 3), false, 0.5, 0.5).0);
    }
}
