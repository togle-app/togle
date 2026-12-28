//! Which cells this desktop can see. The PTY is shared, but each window has
//! its own font, scroll position and clip. Never rewrap a program's grid:
//! selections, mouse reports, search and IME all use its original coordinates.
use super::{Frame, Rect, TRACK, Vec2, vec2};

#[derive(Default)]
pub(super) struct Viewport {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub horizontal_grip: Option<f32>,
    target: Option<(u32, u32, bool)>,
    pan: f32,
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
        // A heartbeat or repaint must not undo a deliberate pan. A new cursor
        // position, search match or resize brings the target back into view.
        if let Some((x, y, search)) = target
            && (changed || self.target != target)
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
            } else {
                reveal(self.top, down, y)
            }
            .min(bottom);
        }
        self.target = target;
        bar
    }

    pub fn offset(&self, cell: Vec2) -> Vec2 {
        cell * vec2(self.left as f32, self.top as f32)
    }

    pub fn follow_cursor(&mut self) {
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

    /// Consume visible rows first. Only the part beyond the grid goes on
    /// to normal terminal scrollback or the program's own wheel handler.
    pub fn vertical(&mut self, steps: i32, back: u32) -> i32 {
        if self.bottom == 0 || (back > 0 && steps < 0) {
            return steps;
        }
        let before = self.top;
        self.top = before
            .saturating_add_signed(steps.saturating_neg())
            .min(self.bottom);
        steps + (self.top as i32 - before as i32)
    }
}
