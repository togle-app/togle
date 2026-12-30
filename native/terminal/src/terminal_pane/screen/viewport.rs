//! Which cells this desktop can see. The PTY is shared, but each window has
//! its own font, scroll position and clip. Never rewrap a program's grid:
//! selections, mouse reports, search and IME all use its original coordinates.
use super::{Frame, Rect, TRACK, Vec2, vec2};

pub(super) struct Viewport {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub horizontal_grip: Option<f32>,
    target: Option<(u32, u32, bool)>,
    pinned: bool,
    pan: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
            horizontal_grip: None,
            target: None,
            pinned: true,
            pan: 0.,
        }
    }
}

impl Viewport {
    /// Reserve a horizontal track only in the visible area. It must never
    /// change the dimensions we would ask for when the user types here.
    pub fn arrange(
        &mut self,
        room: &mut Rect,
        cell: Vec2,
        frame: &Frame,
        found: Option<usize>,
        history: bool,
        covered: bool,
    ) -> Option<Rect> {
        let columns = frame.rows.first().map_or(0, Vec::len) as u32;
        let rows = frame.rows.len() as u32;
        let across = ((room.width() / cell.x).floor() as u32).max(1);
        let right = columns.saturating_sub(across);
        let bar = if right > 0 && room.height() >= cell.y + TRACK {
            let bar = room.with_min_y(room.bottom() - TRACK);
            room.max.y = bar.top();
            Some(bar)
        } else {
            self.horizontal_grip = None;
            None
        };
        let down = ((room.height() / cell.y).floor() as u32).max(1);
        let bottom = rows.saturating_sub(down);
        let changed = self.right != right || self.bottom != bottom;
        self.right = right;
        self.bottom = bottom;
        self.left = self.left.min(right);
        self.top = self.top.min(bottom);
        if right == 0 && bottom == 0 {
            self.pinned = true;
            self.target = None;
            self.pan = 0.;
            return bar;
        }
        let target = if let Some(at) = found {
            let width = columns.max(1);
            Some((at as u32 % width, at as u32 / width, true))
        } else if history {
            None
        } else {
            let (x, y) = frame.cursor.unwrap_or_else(|| {
                let used = |row: &Vec<togle_native_terminal::Cell>| {
                    row.iter().any(|cell| !cell.text.trim().is_empty())
                };
                (
                    0,
                    frame.rows.iter().rposition(used).unwrap_or_default() as u16,
                )
            });
            Some((u32::from(x), u32::from(y), false))
        };
        // A heartbeat or repaint must not undo a deliberate pan or scrollback.
        // Only reveal a new cursor/output target when pinned, covered by a
        // question card, or jumping to a search match.
        if let Some((x, y, search)) = target
            && (changed
                || self.target != target
                || (!search && !covered && self.pinned && y >= bottom && self.top < bottom))
            && (search || covered || self.pinned)
        {
            let reveal = |start: u32, count: u32, goal: u32| {
                start.min(goal).max(goal.saturating_sub(count - 1))
            };
            self.left = if search {
                x.saturating_sub(across / 3)
            } else {
                reveal(self.left, across, x)
            }
            .min(right);
            self.top = if search {
                y.saturating_sub(down / 2)
            } else if covered {
                y.min(bottom)
            } else if y >= bottom {
                bottom
            } else {
                reveal(self.top, down, y)
            }
            .min(bottom);
            if search && self.top < bottom {
                self.pinned = false;
            }
        }
        self.target = target;
        bar
    }

    pub fn offset(&self, cell: Vec2) -> Vec2 {
        cell * vec2(self.left as f32, self.top as f32)
    }

    pub fn scrolled_away(&self) -> bool {
        !self.pinned && self.bottom > 0 && self.top < self.bottom
    }

    pub fn set_pinned(&mut self, pinned: bool) {
        self.pinned = pinned;
    }

    pub fn jump_to_latest(&mut self) {
        self.top = self.bottom;
        self.pinned = true;
        self.target = None;
    }

    pub fn follow_cursor(&mut self) {
        self.pinned = true;
        self.target = None;
    }

    /// Move across an oversized grid without sending horizontal gestures
    /// to a shell. Keep fractional trackpad motion between frames.
    pub fn pan(&mut self, columns: f32) -> bool {
        if !columns.is_finite() || columns == 0. || self.right == 0 {
            return false;
        }
        self.pan += columns;
        let before = self.left;
        self.left = self
            .left
            .saturating_add_signed(self.pan as i32)
            .min(self.right);
        self.pan = self.pan.fract();
        self.left != before
    }

    /// Consume visible viewport rows when appropriate and return any remaining
    /// steps for terminal scrollback or the program's wheel handler.
    pub fn vertical(&mut self, steps: i32, back: u32, program: bool) -> i32 {
        if self.bottom == 0 || steps == 0 {
            return steps;
        }
        if steps > 0 {
            // For mouse-wheel apps at the bottom of the live viewport, forward
            // upward wheel turns directly so the prompt stays visible.
            if program && self.top >= self.bottom {
                return steps;
            }
            let move_up = steps.unsigned_abs().min(self.top);
            self.top -= move_up;
            if self.top < self.bottom {
                self.pinned = false;
            }
            return steps - move_up as i32;
        }
        let down = steps.unsigned_abs();
        let from_history = down.min(back);
        let after_history = down - from_history;
        let before = self.top;
        if after_history > 0 {
            self.top = self.top.saturating_add(after_history).min(self.bottom);
        }
        let moved_view = self.top - before;
        let leftover = after_history - moved_view;
        if back.saturating_sub(from_history) == 0 && self.top >= self.bottom {
            self.pinned = true;
        } else if self.top < self.bottom {
            self.pinned = false;
        }
        let rest = if program {
            from_history + leftover
        } else {
            from_history
        };
        // A wheel can report any number, and the smallest one has no opposite.
        0_i32.saturating_sub_unsigned(rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wheel_that_reports_an_absurd_number_ends_nothing() {
        for (top, back) in [(10, 0), (10, 5), (3, 0), (0, 50_000)] {
            for program in [false, true] {
                for steps in [i32::MIN, i32::MIN + 1, i32::MAX] {
                    let mut viewport = Viewport {
                        top,
                        bottom: 10,
                        ..Default::default()
                    };
                    let rest = viewport.vertical(steps, back, program);
                    assert!(rest == 0 || rest.signum() == steps.signum(), "{rest}");
                    assert!(viewport.top <= 10);
                }
            }
        }
        let mut viewport = Viewport {
            top: 10,
            bottom: 10,
            ..Default::default()
        };
        assert_eq!(viewport.vertical(i32::MIN, 5, true), i32::MIN);
        assert_eq!(viewport.vertical(-7, 5, true), -7);
        assert_eq!(viewport.vertical(-7, 5, false), -5);
    }
}
