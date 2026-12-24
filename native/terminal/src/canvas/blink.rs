//! The caret is local to the visible pane. Blinking never modifies the VT
//! frame, requests a new screen or changes the position reported to the IME.
#[cfg(test)]
use crate::Frame;
use egui::{Event, Rect, Response, Ui, Vec2};
use std::time::Duration;

#[derive(Clone, Copy)]
struct Blink {
    shown: bool,
    since: f64,
    last_frame: u64,
    cell: (u16, u16),
}

impl Blink {
    fn new(now: f64, frame: u64, cell: (u16, u16)) -> Self {
        Self {
            shown: true,
            since: now,
            last_frame: frame,
            cell,
        }
    }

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
        let duration = |shown| if shown { on } else { off };
        if cell != self.cell
            || input
            || now < self.since
            || frame.saturating_sub(self.last_frame) > 1
        {
            *self = Self::new(now, frame, cell);
        } else if frame != self.last_frame {
            // A late redraw can arrive just before the following edge. Give
            // each displayed phase its full interval. If most of the hidden
            // interval was missed, stay visible and start a fresh cycle.
            let late = now - self.since - duration(self.shown);
            // Allow one microsecond for rounding in the frame timestamps.
            if late >= -1e-6 {
                self.shown = !self.shown || late >= off / 2.;
                self.since = now;
            }
        }
        self.last_frame = frame;
        let next = duration(self.shown) - (now - self.since);
        (self.shown, next.max(0.))
    }
}

pub(super) fn visible(
    ui: &Ui,
    response: &Response,
    position: Option<(u16, u16)>,
    rect: Rect,
    cell: Vec2,
    active: bool,
) -> bool {
    let Some((x, y)) = position else {
        return false;
    };
    let cursor = &ui.visuals().text_cursor;
    if !active || !cursor.blink {
        return true;
    }
    // Include both halves of a double-width character at a clip edge.
    let at = rect.min + egui::vec2(f32::from(x), f32::from(y)) * cell;
    let bounds = Rect::from_min_size(at, cell).expand2(egui::vec2(cell.x, 0.));
    if !ui.is_rect_visible(bounds) {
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
        data.get_temp_mut_or_insert_with(response.id.with("terminal-caret"), || {
            Blink::new(now, tick, (x, y))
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
            // The next actual paint arrives near the end of a missed blink.
            // A second frame a few milliseconds later must not flash the caret.
            assert!(render(4.58, true, vec![], true).0);
            assert!(render(4.61, true, vec![], true).0);
            assert!(!render(5.09, true, vec![], true).0);
            assert!(!render(5.58, true, vec![], true).0);
            assert!(render(5.60, true, vec![], true).0);
        }
    }

    #[test]
    fn only_the_phase_edges_need_a_repaint() {
        let mut blink = Blink::new(0., 0, (2, 3));
        let mut tick = |frame, now| blink.phase(now, frame, (2, 3), false, 0.5, 0.5);
        assert_eq!(tick(0, 0.), (true, 0.5));
        assert_eq!(tick(1, 0.375), (true, 0.125));
        assert_eq!(tick(2, 0.5), (false, 0.5));
        assert_eq!(tick(3, 0.75), (false, 0.25));
        assert_eq!(tick(4, 1.), (true, 0.5));
        // A delayed display or a sleeping window doesn't replay missed ticks.
        assert_eq!(tick(5, 42.75), (true, 0.5));
    }

    #[test]
    fn delayed_paints_and_extra_passes_cannot_shorten_a_phase() {
        let mut blink = Blink::new(0., 0, (2, 3));
        let mut tick = |frame, now| blink.phase(now, frame, (2, 3), false, 0.5, 0.25);
        // A second layout pass of the same frame crosses the deadline.
        assert!(tick(1, 0.49).0);
        assert!(tick(1, 0.51).0);
        assert_eq!(tick(2, 0.56), (false, 0.25));
        assert!(!tick(2, 0.56).0);
        assert!(!tick(3, 0.80).0);
        // A late wake while hidden must also leave a full visible interval.
        assert_eq!(tick(4, 1.23), (true, 0.5));
        assert!(tick(5, 1.72).0);
        assert_eq!(tick(6, 1.73), (false, 0.25));
    }

    #[test]
    fn missing_a_hidden_interval_does_not_cause_a_catch_up_flash() {
        let mut blink = Blink::new(0., 0, (2, 3));
        let mut tick = |frame, now| blink.phase(now, frame, (2, 3), false, 0.5, 0.5);
        assert!(tick(1, 0.49).0);
        assert_eq!(tick(2, 0.985), (true, 0.5));
        assert!(tick(3, 1.001).0);
        assert_eq!(tick(4, 1.485), (false, 0.5));
        assert!(!tick(5, 1.984).0);
        assert_eq!(tick(6, 1.985), (true, 0.5));
    }

    #[test]
    fn typing_moving_and_refocusing_immediately_reveal_the_cursor() {
        let mut blink = Blink::new(0., 0, (2, 3));
        assert!(!blink.phase(0.5, 1, (2, 3), false, 0.5, 0.5).0);
        let full = (true, 0.5);
        assert_eq!(blink.phase(0.6, 2, (2, 3), true, 0.5, 0.5), full);
        assert_eq!(blink.phase(1.25, 3, (3, 3), false, 0.5, 0.5), full);
        assert!(!blink.phase(1.75, 4, (3, 3), false, 0.5, 0.5).0);
        // The pane lost focus for frame 5, then returned at the same cell.
        assert_eq!(blink.phase(1.8, 6, (3, 3), false, 0.5, 0.5), full);
        assert!(blink.phase(2.29, 7, (3, 3), false, 0.5, 0.5).0);
        assert!(!blink.phase(2.3, 8, (3, 3), false, 0.5, 0.5).0);
    }
}
