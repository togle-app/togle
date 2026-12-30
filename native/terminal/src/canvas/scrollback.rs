//! A terminal on a phone, as one page: the live screen, and above it the lines
//! that scrolled out of it. The page follows the finger, and the host sends
//! the lines before the reader gets to them.
use super::{Letters, Reflow, Selection, draw_touch_terminal};
use crate::{
    Frame,
    terminal_look::{SIZES, TerminalLook},
    ui::{Density, to_end},
};
use egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, emath::GuiRounding as _, lerp, pos2, vec2};
use loading::Loading;
pub use motion::Motion;
use page::{Page, Room};
use togle_session::{TerminalMarks, Wheel};

mod kept;
mod lines;
mod loading;
mod motion;
mod page;
mod search;
#[cfg(test)]
mod tests;
mod touch;

pub use kept::{KeptScreens, OpenScreen, TerminalKey};

const LATEST: &str = "Jump to latest";
/// Narrower rows than this get smaller letters instead.
const LEAST_COLUMNS: f32 = 12.;
/// The lines of a terminal that stay when it is put away.
const RESTS: usize = 300;
/// An older host shows other lines after a swipe at the edge of this length,
/// or after this much of the wheel at once.
const TURNS: f32 = 50.;
const WHEEL_TURNS: f32 = 30.;
/// What waits for a program that is slow to answer, in steps of the wheel.
const WAITS: f32 = 60.;

/// Where a screen stands among the lines of its terminal. An older host does
/// not say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScreenPlace {
    /// How many lines ever scrolled out above the live screen.
    pub scrolled: u64,
    /// How many of them the host can still send.
    pub kept: u64,
    /// How many rows this screen is above the live one.
    pub back: u32,
    pub wheel: Wheel,
    /// Only a program that explicitly requested mouse reports accepts taps.
    /// Some older agents take the wheel without reporting a mouse mode.
    pub mouse: Option<Wheel>,
    /// Shape chosen by the application on the host.
    pub cursor: togle_session::CursorShape,
    /// Where the rows above it come from, see `ScreenView` of the session.
    pub drawing: Option<u64>,
}

/// Rows that the host should send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Load {
    /// The screen that begins this many rows above the live one.
    pub rows: u32,
    /// What the screen said about the rows above it.
    pub drawing: Option<u64>,
}

/// What this device may do with the terminal now.
#[derive(Clone, Copy, Debug, Default)]
pub struct Viewer {
    /// Its swipes can go to a program that takes the wheel.
    pub types: bool,
    /// The keyboard is already open and no modifier or input review is pending.
    pub clicks: bool,
    /// The program has the keys that it got last.
    pub free: bool,
    /// The host can send lines.
    pub loads: bool,
    /// An older host shows earlier lines in place of the live screen.
    pub away: bool,
}

/// What someone did with the terminal, and what it needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Viewed {
    pub tapped: bool,
    /// A web address to open on this device, without typing or sending a click.
    pub link: Option<String>,
    /// An explicit click on a live program, separate from a tap to start typing.
    pub click: Option<String>,
    /// Cell of the frozen screen under a long press.
    pub held: Option<usize>,
    /// For the program that takes the wheel.
    pub keys: Option<String>,
    pub load: Option<Load>,
    /// An older host should show earlier lines, or later ones.
    pub turn: Option<Turn>,
    /// Back to the live screen.
    pub latest: bool,
    /// The letters have another size, for the device to keep.
    pub resized: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Earlier,
    Later,
}

#[derive(Default)]
pub struct Scrollback {
    page: Page,
    motion: Motion,
    touch: touch::Touch,
    loading: Loading,
    pinch: Option<Pinch>,
    /// Someone looks for words in it.
    search: Option<search::Search>,
    /// The screen was accepting program swipes in the previous frame.
    program: bool,
    /// What the edge of the page left of a swipe, down above zero.
    left: f32,
    /// When a program got a part of a swipe last.
    sent: f64,
    moved: Option<f64>,
    /// How far down the line with the cursor ended in the last frame.
    prompt: Option<f32>,
}

/// Two fingers change the size of the letters.
struct Pinch {
    before: f32,
    size: f32,
}

impl Scrollback {
    /// There is no screen to show yet.
    pub fn is_empty(&self) -> bool {
        self.page.is_empty()
    }

    /// The columns and rows that fit into the view, once it was drawn.
    pub fn size(&self) -> Option<(u16, u16)> {
        self.page.size()
    }

    /// The screen last received from this terminal, without type-ahead.
    pub fn received(&self) -> Option<&Frame> {
        self.page.received()
    }

    /// Link spans and soft wraps belong to the host grid before reflow.
    pub fn receive_marked(
        &mut self,
        frame: Frame,
        place: Option<ScreenPlace>,
        marks: TerminalMarks,
        input: Option<crate::ahead::Line<'_>>,
    ) {
        if self.page.wheel() != place.unwrap_or_default().wheel {
            self.left = 0.;
            self.motion.cancel();
            self.touch = touch::Touch::default();
        }
        self.page.receive(frame, place, marks, input);
    }

    /// Typing changes one line. It does not deliver another host screen.
    pub fn preview(&mut self, input: Option<crate::ahead::Line<'_>>) {
        self.page.preview(input);
    }

    /// The host may send explicit links in an earlier page too.
    pub fn add_marked(&mut self, frame: Frame, place: ScreenPlace, marks: TerminalMarks) {
        let news = self.page.add(frame, place, marks);
        self.loading.answered(place.scrolled, news);
    }

    /// An unavailable page counts as an answer without new lines. Keep the
    /// same retry delay even if a swipe schedules a repaint every frame.
    pub fn unanswered(&mut self) {
        self.loading.answered(self.page.first_live(), false);
    }

    /// Someone typed. The words go to the end of the page, or to the cursor
    /// of a program that fills the screen.
    pub fn typed(&mut self) {
        self.motion.stop();
        self.left = 0.;
        if self.page.wheel().is_history() {
            self.page.go_to_end();
        } else {
            self.page.show_cursor();
        }
    }

    pub fn to_latest(&mut self) {
        self.motion.stop();
        self.left = 0.;
        self.page.go_to_end();
    }

    /// Someone reads earlier lines.
    pub fn is_away(&self) -> bool {
        self.page.away()
    }

    /// How far down the screen the line with the cursor ends. Nothing while
    /// someone reads earlier lines.
    pub fn cursor_end(&self) -> Option<f32> {
        self.prompt.filter(|_| !self.is_away())
    }

    /// Nothing moves and no finger is on the page.
    pub fn is_still(&self) -> bool {
        self.motion.is_still() && self.pinch.is_none()
    }

    /// It is put away, and begins at its end the next time. Someone who
    /// `stays` still reads it.
    fn rest(&mut self, stays: bool) {
        if stays {
            self.page.preview(None);
        } else {
            self.page.rest(RESTS);
        }
        *self = Self {
            page: std::mem::take(&mut self.page),
            ..Self::default()
        };
    }

    pub fn show(&mut self, ui: &mut Ui, height: f32, viewer: Viewer) -> Viewed {
        let size = vec2(ui.available_width(), height);
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        let mut viewed = Viewed {
            resized: self.resize(ui, area),
            ..Viewed::default()
        };
        let cell = Letters::of(ui, Density::Touch).cell(ui);
        self.page.fit(Room {
            columns: (area.width() / cell.x)
                .floor()
                .clamp(LEAST_COLUMNS, f32::from(togle_session::TERMINAL_SIDE))
                as usize,
            row: cell.y,
            height,
        });
        self.swipe(ui, area, cell, viewer, &mut viewed);
        self.seek(ui);
        let typing = viewer.types && !viewer.away && !self.page.away();
        let cursor = self.page.cursor();
        self.page.look();
        let marked = self.marked();
        let (frame, hidden) = self.page.look();
        let frame = marked.as_ref().unwrap_or(frame);
        let line = frame.cursor.map(|(_, y)| f32::from(y) + 1.);
        // Only a narrow screen can shrink the reflowed rows further.
        let cell = if area.width() < LEAST_COLUMNS * cell.x {
            Letters::of(ui, Density::Touch)
                .fitted(ui, frame, Some(super::across(ui)))
                .0
        } else {
            cell
        };
        let tap = rows(ui, area, hidden, |ui| {
            let mut drawing =
                super::Drawing::touch(frame, Some(super::across(ui)), height + cell.y, typing);
            drawing.cursor = cursor;
            drawing.show(ui, super::Hands::None)
        });
        self.prompt = line.map(|line| area.top() - hidden + line * cell.y);
        self.contact(ui, &tap, area, cell, viewer, &mut viewed);
        self.position(ui, area);
        if (viewer.away || self.page.away()) && to_end(ui, Density::Touch, area, LATEST, LATEST) {
            self.to_latest();
            viewed.latest = true;
        }
        let now = ui.input(|input| input.time);
        if viewer.loads {
            viewed.load = self.loading.next(&self.page, now);
            if let Some(wait) = self.loading.waits(&self.page, now) {
                ui.ctx().request_repaint_after_secs(wait);
            }
        }
        if self.motion.glides() {
            ui.ctx().request_repaint();
        }
        viewed
    }

    /// Two fingers change the size of the letters. True once they lift.
    fn resize(&mut self, ui: &Ui, area: Rect) -> bool {
        let look = TerminalLook::of(ui.ctx());
        let shown = look.size(Density::Touch);
        let (zoom, inside) = ui.input(|input| {
            let zoom = input.zoom_delta();
            let place = match input.multi_touch() {
                Some(touch) => Some(touch.start_pos),
                None => input.pointer.hover_pos().filter(|_| zoom != 1.),
            };
            (zoom, place.is_some_and(|place| area.contains(place)))
        });
        if !inside {
            let pinch = self.pinch.take();
            return pinch.is_some_and(|pinch| pinch.before != shown);
        }
        let pinch = self.pinch.get_or_insert(Pinch {
            before: shown,
            size: shown,
        });
        pinch.size = (pinch.size * zoom).clamp(*SIZES.start(), *SIZES.end());
        // Fingers are never quite still. Between two sizes the last one stays.
        if (pinch.size - shown).abs() > 0.6 {
            let size = Some(pinch.size.round());
            TerminalLook { size, ..look }.set(ui.ctx());
        }
        false
    }

    /// Moves the page with the finger or the wheel. What is left at its edge
    /// goes to a program that takes the wheel.
    fn swipe(
        &mut self,
        ui: &Ui,
        area: Rect,
        cell: egui::Vec2,
        viewer: Viewer,
        viewed: &mut Viewed,
    ) {
        let drag = ui.interact(area, ui.id().with("terminal-page"), Sense::drag());
        if ui.input(touch::cancelled) {
            // There might never be a release. Drop both inertia and any
            // reports still waiting for the program, and accept a new drag.
            self.motion = Motion::default();
            self.left = 0.;
            return;
        }
        let takes = self.page.wheel();
        let program = viewer.types && !takes.is_history();
        if self.program != program {
            self.program = program;
            self.left = 0.;
            self.motion.cancel();
        }
        let mut by = self.motion.step(ui, &drag);
        // A new gesture stops an earlier swipe, even if the device is still
        // waiting for the remote program to catch up.
        if self.pinch.is_some() || ui.input(|i| i.pointer.primary_pressed()) {
            self.left = 0.;
        }
        let wheel = if ui.rect_contains_pointer(area) {
            ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta.y))
        } else {
            0.
        };
        by += wheel;
        if !program && self.page.numbered() {
            // Nobody else gets what was left over for a program.
            self.left = 0.;
        }
        if by != 0. {
            self.moved = Some(ui.input(|input| input.time));
            let left = -self.page.swipe(-by, program);
            if left == 0. || left.signum() != self.left.signum() {
                self.left = 0.;
            }
            if program || !(self.page.numbered() || self.motion.glides()) {
                self.left += left;
            } else if left != 0. {
                self.motion.stop();
            }
        }
        if program {
            let row = cell.y * self.page.rows_per_line();
            let most = WAITS * takes.rows() * row;
            self.left = self.left.clamp(-most, most);
            let (steps, turned) = takes.swiped((self.left / row) as i32);
            if steps != 0 && viewer.free {
                let now = ui.input(|input| input.time);
                let rests = self.sent + takes.rests() - now;
                if rests > 0. {
                    ui.ctx().request_repaint_after_secs(rests as f32);
                    return;
                }
                self.sent = now;
                self.left -= turned as f32 * row;
                let hover = ui.input(|input| input.pointer.hover_pos());
                let place = if wheel == 0. {
                    self.motion.place
                } else {
                    hover
                };
                let place = place.unwrap_or(area.center()) - area.min;
                viewed.keys = takes.keys(steps, self.page.cell_at(place, cell.x));
            } else if steps == 0 && self.motion.is_still() {
                self.left = 0.;
            }
            return;
        }
        let turns = (self.motion.lifted() && self.left.abs() >= TURNS)
            || (self.left != 0. && wheel.abs() > WHEEL_TURNS);
        if turns {
            let earlier = self.left > 0.;
            viewed.turn = Some(if earlier { Turn::Earlier } else { Turn::Later });
        }
        if turns || self.motion.is_still() {
            self.left = 0.;
        }
    }

    /// A thin bar tells where in all of the lines the view is, while it moves.
    fn position(&mut self, ui: &Ui, area: Rect) {
        const STAYS: f64 = 0.7;
        const FADES: f64 = 0.3;
        const LEAST: f32 = 32.;
        let Some(moved) = self.moved else { return };
        let past = ui.input(|input| input.time) - moved - STAYS;
        if past >= FADES {
            self.moved = None;
            return;
        }
        if past < 0. {
            ui.ctx().request_repaint_after_secs(-past as f32);
        } else {
            ui.ctx().request_repaint();
        }
        let (from, to) = self.page.share();
        if to - from >= 1. {
            return;
        }
        let track = area.shrink2(vec2(2., 4.));
        let length = (track.height() * (to - from)).max(LEAST);
        // From 0 at the first line to 1 at the end.
        let share = (from / (1. - (to - from))).clamp(0., 1.);
        let top = lerp(track.top()..=track.bottom() - length, share);
        let bar = Rect::from_min_size(pos2(track.right() - 3., top), vec2(3., length));
        let ink = TerminalLook::of(ui.ctx()).palette(ui.visuals()).foreground;
        let faded = 1. - (past.max(0.) / FADES) as f32;
        ui.painter_at(area)
            .rect_filled(bar, 1.5, ink.gamma_multiply(0.4 * faded));
    }

    /// The rows in view as they are now, for someone who marks words in them.
    pub fn freeze(&self, ui: &Ui) -> Option<Frozen> {
        let tallest = ui.ctx().content_rect().height();
        let (rows, hidden) = self.page.copy(tallest)?;
        Some(Frozen {
            rows,
            hidden,
            holding: None,
        })
    }
}

/// Draws rows that begin this far above the area.
fn rows<R>(ui: &mut Ui, area: Rect, hidden: f32, draw: impl FnOnce(&mut Ui) -> R) -> R {
    // Whole pixels, so that letters stay sharp and rows keep their distance.
    let hidden = hidden.round_to_pixels(ui.pixels_per_point());
    let place = area.translate(vec2(0., -hidden));
    let layout = Layout::top_down(Align::Min);
    let inside = UiBuilder::new().id_salt("terminal-rows").max_rect(place);
    let mut inside = ui.new_child(inside.layout(layout));
    inside.set_clip_rect(area.intersect(ui.clip_rect()));
    draw(&mut inside)
}

/// A part of the page that stays as it is while someone marks words in it.
pub struct Frozen {
    rows: Reflow,
    /// How much of the first row is above the view. None shows the last row,
    /// also when the keyboard makes room for more.
    hidden: Option<f32>,
    /// Word bounds and the pressed cell until the finger lifts.
    holding: Option<(usize, usize, usize)>,
}

impl Frozen {
    /// Begin a selection at the cell from `Viewed::held`. Soft wraps on the
    /// phone do not split a path or word.
    pub fn word(&mut self, at: usize) -> Option<Selection> {
        let mut marked = Selection::default();
        marked.word(&self.rows.frame, at, |y| self.rows.parts[y].continued);
        let (first, last) = marked.cells?;
        if self.text(&marked).trim().is_empty() {
            return None;
        }
        self.holding = Some((first, last, at));
        Some(marked)
    }

    pub fn show(&mut self, ui: &mut Ui, height: f32, marked: &mut Selection) {
        let size = vec2(ui.available_width(), height);
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        let row = Letters::of(ui, Density::Touch).cell(ui).y;
        let over = self.rows.frame.rows.len() as f32 * row - height;
        let hidden = self.hidden.unwrap_or(over.max(0.));
        rows(ui, area, hidden, |ui| {
            if let Some((first, last, at)) = self.holding {
                // The original press belongs to the word. Its release must
                // not act as a fresh tap selecting the whole row.
                ui.disable();
                ui.set_opacity(1.);
                let (down, motion) = ui.input(|i| {
                    (
                        i.pointer.primary_down() && !touch::cancelled(i),
                        i.pointer.total_drag_delta(),
                    )
                });
                if !down {
                    self.holding = None;
                } else if let Some(delta) = motion {
                    let frame = &self.rows.frame;
                    let columns = frame.rows[0].len();
                    let cell = Letters::of(ui, Density::Touch)
                        .fitted(ui, frame, Some(super::across(ui)))
                        .0;
                    // Relative movement keeps the same anchor when hiding the
                    // software keyboard changes the height of the terminal.
                    let by = delta / cell;
                    let x = (at % columns)
                        .saturating_add_signed(by.x.round() as isize)
                        .min(columns - 1);
                    let y = (at / columns)
                        .saturating_add_signed(by.y.round() as isize)
                        .min(frame.rows.len() - 1);
                    let end = y * columns + x;
                    marked.start(first.min(end), last.max(end));
                }
            }
            draw_touch_terminal(ui, &self.rows.frame, Some(marked), height + hidden);
        });
    }

    pub fn text(&self, marked: &Selection) -> String {
        self.rows.selected_text(marked)
    }
}
