//! The screen of one terminal in the window, on this computer or on a paired
//! one. It draws, marks and scrolls, and collects what a person types, pastes
//! and drops on it. The pane around it decides where that goes.
mod composed;
mod dock;
mod find;
mod motion;
mod pointer;
mod viewport;

use super::PASTE;
use crate::{
    clipboard::{self, Clip, Reading},
    enter::{ASKS, Rest, SECOND, Says, TOO_MUCH, UNSENT, interrupts, writes, written},
    file_dialog::{Choosing, FileDialog},
};
use anyhow::Result;
use composed::Composed;
use eframe::egui::{
    self, Align2, Color32, Event, Id, ImeEvent, Key, Margin, Modifiers, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, vec2,
};
use motion::{Bar, Fitting, HISTORY, TRACK, Turning, size_key, turned};
use std::{
    path::PathBuf,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};
use togle_native_terminal::{
    Frame,
    ahead::{Ahead, caret::secret},
    canvas::{self, Grid, Selection, draw_interactive_terminal, draw_selectable_terminal},
    keyboard,
    terminal_look::{self, TerminalLook},
    theme::{self, palette},
    ui::{
        Density, MenuItem, NoteAction, PaneNote, menu_divider,
        typing::{Takes, takes},
    },
};
use togle_session::{ScreenView, TerminalMarks, Wheel};

/// How long a note stays, unless someone puts it away.
const NOTE: Duration = Duration::from_secs(15);
/// Keys after a paste wait so long, in seconds, for the clipboard. The program
/// can show something else after that.
const BEHIND: f64 = 10.;
const SLOW: &str = "The paste took too long.";
/// The row of the buttons under the screen.
const FOOT: f32 = togle_native_terminal::pages::terminal::desk::FOOT;
const NOT_ATTACHED: &str = "Couldn’t attach the file.";
/// A fresh shell has its prompt in one of so many rows.
const FIRST_ROWS: u16 = 4;
/// A note with two lines is about this high.
const NOTE_HEIGHT: f32 = 60.;

/// The height of that row. A low pane needs all of its room for the screen.
fn foot(pane: Rect) -> f32 {
    if pane.height() < 90. { 0. } else { FOOT }
}

/// The place of the line below the screen in a pane that has room for it.
pub(crate) fn bar(pane: Rect) -> Option<Rect> {
    let foot = foot(pane);
    (foot > 0.).then(|| pane.with_min_y(pane.bottom() - foot))
}

struct Note {
    title: String,
    text: String,
    until: Option<Instant>,
    /// Opens with "Open anyway".
    link: Option<String>,
    /// It asks for an Enter, and is over with that.
    enter: bool,
}

#[derive(Default)]
pub(crate) struct Screen {
    pub frame: Option<Frame>,
    pub view: ScreenView,
    /// Set only for a live screen with an explicit mouse mode from the host.
    pub pointer: bool,
    gestures: pointer::Gestures,
    selection: Selection,
    composing: bool,
    /// The same word with its place, for the input method.
    composed: Composed,
    note: Option<Note>,
    clip: Option<Reading>,
    /// Keys that came after a paste whose words or files are not there yet.
    /// The program gets them behind those, but no Enter.
    after: Vec<Event>,
    /// When the first of them came. The time before Togle looks into the
    /// clipboard does not count.
    since: f64,
    /// An Enter came after them.
    ended: bool,
    rest: Rest,
    /// What became of words that came before the first screen.
    early: Says,
    /// The place of the note about that in the last frame, and whether
    /// someone presses it.
    early_note: Option<Rect>,
    on_note: bool,
    turning: Turning,
    fitting: Fitting,
    viewport: viewport::Viewport,
    dock: dock::Dock,
    dock_height: f32,
    frame_seq: u64,
    /// Last displayed reflowed grid `(cols, frame_seq, frame, wrapped_rows)`.
    displayed: Option<(usize, u64, Frame, Vec<u16>)>,
    /// Where someone holds the handle beside the screen, from its top.
    grip: Option<f32>,
    /// The keyboard was here with the last frame.
    focused: Option<egui::Id>,
    focused_pane: Option<(egui::Id, egui::Rect)>,
    /// What takes the keyboard for this screen.
    grid: Option<egui::Id>,
    /// Someone holds the button down beside the letters.
    beside: bool,
    /// Someone looks for words in it.
    find: Option<find::Find>,
    /// The height of the line for that.
    line: f32,
    /// What stays free around the letters.
    pub pad: Vec2,
    /// A temporary question should not shrink the editor that takes its reply.
    pub question_height: f32,
    /// Someone wants to choose files for the program.
    pub wants_files: bool,
    /// The dialog for that. Its files come here, whatever shows meanwhile.
    choosing: Choosing,
    /// The pane with its foot in the last frame, and where its notes ended.
    pub free: Option<(Rect, f32)>,
}

/// How a screen stands in its pane this time.
pub(crate) struct Look<'a> {
    pub title: &'a str,
    /// A host screen with its own terminal scrollback.
    pub fit: bool,
    /// A shared program grid. Its size may have been chosen by another viewer.
    pub follows: bool,
    /// The program takes keys and the wheel from here. Without this the wheel
    /// moves through the lines above, and the program hears nothing.
    pub writable: bool,
    /// How many rows back the pane looks.
    pub back: u32,
    /// The same for the screen that is here. The next one can still be on
    /// its way.
    pub shown: u32,
    /// How many rows above the live screen can be read, where the host says so.
    pub above: Option<u64>,
    /// Takes the keyboard now. The key that led here belongs to the button.
    pub focus: bool,
    /// A pane command or a press that changes focus owns this frame.
    pub quiet: bool,
    /// A sibling already handled keyboard input. A wheel, swipe or file drop
    /// over this pane still belongs to it regardless of the drawing order.
    pub keys_taken: bool,
    /// Whether files can go in, and whether that works at the moment.
    pub files: Option<bool>,
    /// The program runs on another computer.
    pub away: bool,
    /// Files are on their way there. What someone types meanwhile comes after
    /// their paths.
    pub uploads: bool,
}

/// Pictures and files whose paths go to the program.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Files {
    pub paths: Vec<PathBuf>,
    /// Stand in front of the paths.
    pub words: String,
    /// Pasted. More words follow the ones that a person chose or dropped.
    pub pasted: bool,
}

impl Files {
    /// The words and the paths as one line for the program.
    pub fn line(&self) -> Result<String> {
        let words = self.words.split(char::is_control);
        let words: Vec<_> = words.filter(|part| !part.is_empty()).collect();
        let mut line = words.join(" ").trim().to_owned();
        for path in &self.paths {
            if !line.is_empty() {
                line.push(' ');
            }
            line += &keyboard::path_words(path)?;
        }
        if !self.pasted {
            line.push(' ');
        }
        Ok(line)
    }
}

/// Writes into the line. A letter comes as a text beside its key.
fn line(event: &Event) -> bool {
    match event {
        Event::Key {
            key,
            pressed,
            modifiers,
            ..
        } => *pressed && writes(*key, *modifiers),
        Event::Ime(ime) => written(ime),
        event => matches!(event, Event::Text(_) | Event::Paste(_)),
    }
}

/// On Linux a program reads Ctrl+V itself, and Ctrl+Shift+V pastes words.
fn program_pastes(linux: bool, away: bool, modifiers: egui::Modifiers) -> bool {
    linux && !away && modifiers.ctrl && !modifiers.shift
}

/// What a person did with a screen.
pub(crate) struct Touched {
    pub response: egui::Response,
    /// Keys and pasted words, in their order.
    pub words: String,
    /// Turns of the wheel that the program asked for.
    pub turns: String,
    pub files: Option<Files>,
    /// Someone works in another field by now. It keeps the keyboard when the
    /// files come.
    pub elsewhere: bool,
    /// Ctrl+C took back a paste that was not in the program yet.
    pub takes_back: bool,
    /// Rows to look further back, or forward below zero.
    pub scroll: i32,
    /// The place of the screen without what stands beside and under it.
    pub room: Rect,
    /// The room and its letters keep their size for now. A program that gets
    /// its size only then draws its screen anew once.
    pub rests: bool,
}

impl Screen {
    /// The marked words stay marked while the screen changes under them.
    pub fn set(&mut self, frame: Frame, view: ScreenView) {
        if self.view.wheel != view.wheel {
            self.turning = Turning::default();
        }
        if self.displayed.is_none()
            && let Some(before) = &self.frame
        {
            let marks = &self.view.marks;
            self.selection
                .follow(before, &frame, |row| marks.wrapped.contains(&(row as u16)));
        }
        self.frame_seq = self.frame_seq.wrapping_add(1);
        self.frame = Some(frame);
        self.view = view;
    }

    pub fn scrolled_away(&self) -> bool {
        self.viewport.scrolled_away()
    }

    pub fn jump_to_latest(&mut self) {
        self.viewport.jump_to_latest();
    }

    pub fn dock_height(&self) -> f32 {
        self.dock_height
    }

    /// Measure the terminal grid dimensions that fit inside `pane` before any
    /// frame has arrived, matching the exact padding and scrollbar layout used
    /// during rendering.
    pub fn measure(&self, ui: &mut Ui, pane: Rect) -> (u16, u16) {
        let mut room = pane;
        room.max.y -= foot(pane);
        room.max.x -= TRACK;
        let pad = self.pad.min(room.size() / 6.);
        room.min += pad;
        room.max.x = room.max.x.min(pane.right() - pad.x);
        room.max.y -= pad.y;
        let grid = UiBuilder::new().max_rect(self.program_room(room));
        canvas::fit(&ui.new_child(grid), true)
    }

    pub fn note(&mut self, title: &str, text: impl Into<String>) {
        self.note = Some(Note {
            title: title.to_owned(),
            text: text.into(),
            until: Some(Instant::now() + NOTE),
            link: None,
            enter: false,
        });
    }

    /// What the program's host says about the last keys. The first sentence
    /// is the title.
    pub fn told(&mut self, text: &str) {
        let (title, rest) = text.split_once(". ").unwrap_or((text, ""));
        let end = if rest.is_empty() { "" } else { "." };
        self.note(&format!("{title}{end}"), rest);
    }

    /// Stays until something else takes its place.
    pub fn progress(&mut self, title: &str, text: &str) {
        self.note(title, text);
        self.note.iter_mut().for_each(|note| note.until = None);
    }

    /// Puts a progress note away once it is over.
    pub fn progress_over(&mut self) {
        self.note.take_if(|note| note.until.is_none());
    }

    /// A person is in the middle of a word, or a paste is on its way.
    pub fn busy(&self) -> bool {
        self.composing || self.clip.is_some() || self.ended || !self.after.is_empty()
    }

    /// Someone still chooses files for the program, or it did not get them yet.
    pub fn chooses(&self) -> bool {
        self.choosing.waits()
    }

    /// Its pane in the last frame.
    pub fn place(&self) -> Option<Rect> {
        self.free.map(|(pane, _)| pane)
    }

    /// Where the keyboard was when it was here with the last frame.
    pub fn keyboard(&self) -> Option<Id> {
        self.focused
    }

    /// Someone pressed a button that stands over this screen, and types here
    /// next.
    pub fn take_keyboard(&self, ctx: &egui::Context) {
        if let Some(grid) = self.grid {
            ctx.memory_mut(|memory| memory.request_focus(grid));
        }
    }

    /// A key can precede drawing only when the last settled grid is still
    /// the focused widget in the very same pane. Otherwise let grid() decide.
    pub(super) fn settled_focus(&self, ui: &Ui) -> Option<egui::Id> {
        let id = self.focused?;
        if self.busy()
            || self.rest.why().is_some()
            || self.rest.down()
            || !self.selection.is_empty()
            || self.grip.is_some()
            || self.viewport.horizontal_grip.is_some()
            || self.focused_pane != Some((ui.id(), ui.available_rect_before_wrap()))
            || !ui.is_enabled()
            || !ui.is_visible()
            || !ui.memory(|m| m.has_focus(id) && m.top_modal_layer().is_none())
            || egui::Popup::is_any_open(ui.ctx())
        {
            return None;
        }
        Some(id)
    }

    /// The room for what a page lays over the screen, below its notes, and
    /// the height of the foot at its end.
    pub fn room(&self) -> Option<(Rect, f32)> {
        let (pane, notes) = self.free.filter(|_| self.frame.is_some())?;
        let foot = foot(pane);
        (notes + foot < pane.bottom()).then(|| (pane.with_min_y(notes), foot))
    }

    /// The program asks something. An Enter would answer that.
    fn asks(&self) -> bool {
        let frame = self.frame.as_ref();
        frame.is_some_and(|frame| Ahead::takes_words(frame) == Some(false))
    }

    /// Where a note over the first prompt of a shell stands instead. None when
    /// the prompt is further down, or the pane too low.
    fn below_prompt(&self, ui: &Ui, pane: Rect) -> Option<f32> {
        let frame = self.frame.as_ref()?;
        frame.cursor.filter(|(_, row)| *row < FIRST_ROWS)?;
        let end = self.line + self.pad.y + canvas::overflow(ui, frame, 0.);
        let top = pane.top() + end + 6.;
        (top + NOTE_HEIGHT <= pane.bottom() - foot(pane)).then_some(top)
    }

    /// How far down the line with the cursor ends.
    pub fn cursor_end(&self, ui: &Ui) -> Option<f32> {
        let (pane, _) = self.free?;
        let end = pane.top() + self.pad.y + canvas::overflow(ui, self.frame.as_ref()?, 0.);
        Some(end.min(pane.bottom() - foot(pane)))
    }

    /// Opens the search, or closes it.
    pub fn look_for_words(&mut self, back: u32) {
        self.find = match self.find {
            Some(_) => None,
            None => Some(find::Find::open(back)),
        };
    }

    pub fn finds_words(&self) -> bool {
        self.find.is_some()
    }

    pub fn stop_typing(&mut self) {
        self.focused_pane = None;
        self.composing = false;
        self.composed.ends();
        self.clip = None;
        self.forget_waiting();
        self.turning = Turning::default();
        self.grip = None;
        self.viewport.horizontal_grip = None;
        self.gestures = pointer::Gestures::default();
    }

    /// What became of words that came before the first screen.
    pub fn hears(&mut self, says: Says) {
        self.early = says;
        if says.once()
            && let Some((title, text)) = says.note()
        {
            self.note(&title, text);
            self.note
                .iter_mut()
                .for_each(|note| note.enter = says.wants_enter());
        }
    }

    /// How many letters wait, for the text of a terminal that opens. It needs
    /// no note then.
    pub fn waiting(&mut self) -> Option<String> {
        let waits = self.early.waiting()?;
        self.early = Says::Nothing;
        Some(waits)
    }

    /// The note about words that went nowhere, for a pane without a screen.
    pub fn unsent(&self) -> Option<&str> {
        let note = self.note.as_ref().filter(|note| note.title == UNSENT)?;
        note.until
            .is_some_and(|until| until > Instant::now())
            .then_some(&note.title)
    }

    /// The keys that wait for a paste go nowhere, and neither does the rest of
    /// their line.
    fn lose_waiting(&mut self, why: &'static str) {
        self.after.clear();
        self.ended = false;
        self.rest.begins(why);
    }

    /// The keys that wait for a paste go nowhere. They must not come to the
    /// program much later, when someone looks at it again.
    pub fn forget_waiting(&mut self) {
        self.rest = Rest::default();
        self.ended = false;
        if self.after.is_empty() {
            return;
        }
        self.after.clear();
        if self.note.as_ref().is_none_or(|note| note.until.is_none()) {
            self.note(UNSENT, "Type them again.");
        }
    }

    pub fn show(&mut self, ui: &mut Ui, look: &Look<'_>) -> Touched {
        self.show_with_preview(ui, look, None)
    }

    pub fn show_with_preview(
        &mut self,
        ui: &mut Ui,
        look: &Look<'_>,
        preview: Option<usize>,
    ) -> Touched {
        self.dock_height = 0.;
        let pane = ui.available_rect_before_wrap();
        // A sibling can draw later in this frame. Release the previous
        // grid on press so its CLI cannot receive Ctrl+C during a drag
        // there. The scrollbar and footer still belong to this pane.
        if let Some(id) = self.focused
            && ui.input(|i| {
                i.pointer.primary_pressed()
                    && i.events.iter().any(|e| {
                        matches!(e, Event::PointerButton {
                        pos, button: egui::PointerButton::Primary, pressed: true, ..
                    } if !pane.contains(*pos))
                    })
            })
        {
            ui.memory_mut(|memory| memory.surrender_focus(id));
        }
        let letters = TerminalLook::of(ui.ctx());
        // The rows seldom end where the pane does.
        let ground = canvas::pane_background(
            self.frame.as_ref(),
            letters.palette(ui.visuals()).background,
        );
        ui.painter().rect_filled(pane, 0, ground);
        let framed = look.fit || look.files.is_some();
        let foot = if framed { foot(pane) } else { 0. };
        let wants = self.search(ui, pane, look);
        let mut room = pane;
        room.max.y -= foot;
        let mut track = room.with_min_y((room.top() + self.line).min(room.bottom()));
        if look.fit {
            room.max.x -= TRACK;
        }
        track.min.x = room.right();
        let around = track.with_min_x(pane.left());
        // A small pane needs its room for the letters.
        let pad = self.pad.min(room.size() / 6.);
        room.min += pad;
        room.max.x = room.max.x.min(pane.right() - pad.x);
        room.max.y -= pad.y;
        let rests = self.rests(ui, room);
        // The search takes its line from the screen. The program keeps its
        // size, so opening the search never makes it draw everything anew.
        let all = room;
        room.min.y = (room.top() + self.line).min(room.bottom());
        let shared = look.fit && look.follows;
        let whole = shared || (self.find.is_some() && look.fit && self.fits(ui, all));
        let mut horizontal = None;
        let mut place = room;
        let mut reflowed: Option<(canvas::Reflow, TerminalMarks)> = None;
        let mut dock_composited: Option<(Frame, TerminalMarks, usize)> = None;
        let mut cell_size: Option<Vec2> = None;
        let mut displayed_dims: Option<(u32, u32)> = None;
        if shared && let Some(frame) = &self.frame {
            let cell = canvas::desktop_cell(ui);
            let across = ((room.width() / cell.x).floor() as usize).max(1);
            let source_cols = frame.rows.first().map_or(0, Vec::len);
            let found = self
                .find
                .as_ref()
                .and_then(|find| find.at(frame, &self.view, look.shown));
            let intact_tui = self.view.alt_screen
                || matches!(self.view.wheel, Wheel::Arrows | Wheel::Keypad)
                || canvas::has_solid_canvas(frame).is_some();
            if source_cols > across && !intact_tui {
                let source = match &self.find {
                    Some(find) => find.marked(frame, &self.view, look.shown),
                    None => std::borrow::Cow::Borrowed(frame),
                };
                let reflow = canvas::Reflow::fit(&source, across);
                let remapped_marks = reflow.marks(&self.view.marks);
                match &self.displayed {
                    Some((prev_cols, prev_seq, prev_frame, prev_wrapped))
                        if *prev_cols == across =>
                    {
                        if *prev_seq != self.frame_seq {
                            self.selection.follow(prev_frame, &reflow.frame, |row| {
                                prev_wrapped.contains(&(row as u16))
                            });
                            self.displayed = Some((
                                across,
                                self.frame_seq,
                                reflow.frame.clone(),
                                remapped_marks.wrapped.clone(),
                            ));
                        }
                    }
                    _ => {
                        if !self.selection.is_empty() {
                            self.selection.clear();
                        }
                        self.displayed = Some((
                            across,
                            self.frame_seq,
                            reflow.frame.clone(),
                            remapped_marks.wrapped.clone(),
                        ));
                    }
                }
                let mapped_found = found.and_then(|at| {
                    let (sx, sy) = ((at % source_cols) as u16, (at / source_cols) as u16);
                    let (rx, ry) = reflow.cell_of(sx, sy)?;
                    Some(usize::from(ry) * across + usize::from(rx))
                });
                horizontal = self.viewport.arrange(
                    &mut room,
                    cell,
                    &reflow.frame,
                    mapped_found,
                    look.shown > 0,
                    self.question_height > 0.,
                );
                displayed_dims = Some((across as u32, reflow.frame.rows.len() as u32));
                reflowed = Some((reflow, remapped_marks));
            } else {
                if self.displayed.take().is_some() {
                    self.selection.clear();
                }
                horizontal = self.viewport.arrange(
                    &mut room,
                    cell,
                    frame,
                    found,
                    look.shown > 0,
                    self.question_height > 0.,
                );
                displayed_dims = Some((source_cols as u32, frame.rows.len() as u32));
            }
            place = room.translate(-self.viewport.offset(cell));
            track.max.y = track.bottom().min(room.bottom() + pad.y);
            let (active_frame, active_marks) = match &reflowed {
                Some((reflow, marks)) => (&reflow.frame, marks),
                None => (frame, &self.view.marks),
            };
            if look.shown == 0 && self.view.wheel.is_history() && !intact_tui && self.find.is_none()
            {
                self.dock.capture(active_frame, active_marks);
            } else if (!self.view.wheel.is_history() || intact_tui) && look.shown == 0 {
                self.dock.clear();
            }
            if (look.shown > 0 || self.viewport.scrolled_away()) && self.find.is_none() {
                let down = ((room.height() / cell.y).floor() as usize).max(1);
                let vis_top = self.viewport.top as usize;
                let vis_rows = down.min(active_frame.rows.len().saturating_sub(vis_top));
                if let Some((comp_frame, comp_marks, dock_start)) =
                    self.dock
                        .composite(active_frame, active_marks, vis_top, vis_rows)
                {
                    let dock_top = room.top() + dock_start.saturating_sub(vis_top) as f32 * cell.y;
                    self.dock_height = (pane.bottom() - foot - dock_top).max(0.);
                    dock_composited = Some((comp_frame, comp_marks, dock_start));
                    cell_size = Some(cell);
                }
            }
        } else if whole && let Some(frame) = &self.frame {
            if self.displayed.take().is_some() {
                self.selection.clear();
            }
            let mut up = if self.question_height > 0. {
                canvas::below_question(ui, frame, room.height())
            } else {
                canvas::overflow(ui, frame, room.height())
            };
            let found = self.find.as_ref();
            if let Some(row) = found.and_then(|find| find.row(frame, &self.view, look.shown)) {
                up = canvas::reveal(ui, up, row, room.height());
            }
            place = place.translate(vec2(0., -up));
        } else if self.displayed.take().is_some() {
            self.selection.clear();
        }
        if !shared {
            self.viewport = viewport::Viewport::default();
        }
        // Put the background behind the cells. A short screen may leave
        // unused space below or beside them, including during a resize.
        let background = look.fit
            && ui
                .interact(around, ui.id().with("terminal-background"), Sense::CLICK)
                .clicked_by(egui::PointerButton::Primary);
        let mut screen = ui.new_child(UiBuilder::new().max_rect(place));
        screen.set_clip_rect(room.intersect(ui.clip_rect()));
        let mut touched = self.grid(
            &mut screen,
            room,
            look,
            whole,
            preview,
            reflowed.as_ref(),
            dock_composited.as_ref().map(|(f, m, _)| (f, m)),
        );
        if let (Some((_, _, dock_start)), Some(cell)) = (&dock_composited, cell_size)
            && touched.response.clicked_by(egui::PointerButton::Primary)
            && let Some(pos) = touched.response.interact_pointer_pos()
            && ((pos.y - touched.response.rect.min.y) / cell.y).floor() >= *dock_start as f32
        {
            touched.scroll = -(look.back as i32);
            self.viewport.jump_to_latest();
            touched.response.request_focus();
            ui.ctx().request_repaint();
        }
        if !touched.words.is_empty() {
            self.viewport.follow_cursor();
        }
        touched.room = all;
        touched.scroll += wants.scroll;
        // A press beside the letters is meant for them too.
        let (pressed, released, at) = ui.input(|input| {
            let pointer = &input.pointer;
            let (pressed, released) = (pointer.primary_pressed(), pointer.primary_released());
            (pressed, released, pointer.interact_pos())
        });
        // The rows seldom fill the room. A screen for a smaller pane leaves
        // even more of it empty.
        let rows = if look.fit {
            room.intersect(touched.response.rect)
        } else {
            room
        };
        let beside = at
            .filter(|_| pressed)
            .filter(|at| around.contains(*at) && !rows.contains(*at) && !track.contains(*at))
            .is_some_and(|_| ui.is_enabled() && ui.rect_contains_pointer(around));
        if pressed {
            self.beside = beside;
        }
        // egui takes the keyboard from the letters when that press ends.
        let ends = released && std::mem::take(&mut self.beside);
        let ends = ends && ui.memory(|memory| memory.focused().is_none());
        if wants.closes || beside || ends || background {
            touched.response.request_focus();
        }
        // Someone can change the letters while this frame is drawn.
        touched.rests = rests && TerminalLook::of(ui.ctx()) == letters;
        if look.fit {
            self.bar(ui, track, look, &mut touched, false, displayed_dims);
            if let Some(track) = horizontal {
                self.bar(ui, track, look, &mut touched, true, displayed_dims);
            }
        }
        self.grid = Some(touched.response.id);
        self.focused = touched.response.has_focus().then_some(touched.response.id);
        self.focused_pane = (touched.rests && self.focused.is_some()).then_some((ui.id(), pane));
        ui.advance_cursor_after_rect(pane);
        let ctx = ui.ctx().clone();
        // The clipboard and files.
        let mut dropped = Vec::new();
        if look.files.is_some() && !look.quiet {
            dropped = dropped_on(&ctx, pane);
        }
        if std::mem::take(&mut self.wants_files) && look.files == Some(true) {
            self.choosing.open(&ctx, FileDialog::files(), ());
            touched.response.request_focus();
        }
        if let Some(answer) = self.choosing.take()
            && !answer.paths.is_empty()
        {
            if look.files.is_some() {
                let own = touched.response.id;
                let focused = ctx.memory(|memory| memory.focused());
                touched.elsewhere = focused.is_some_and(|id| id != own);
                dropped.extend(answer.paths);
            } else {
                // Its program ended while the dialog was open.
                self.note(NOT_ATTACHED, "This terminal takes no files now.");
            }
        }
        if !dropped.is_empty() {
            touched.files = Some(Files {
                paths: dropped,
                ..Files::default()
            });
        }
        self.pasted(&ctx, look, &mut touched);
        if self.ended || !self.after.is_empty() {
            // They go out in the next frame, or when the files are there.
            let wait = if self.clip.is_some() || look.uploads {
                100
            } else {
                0
            };
            ctx.request_repaint_after(Duration::from_millis(wait));
        }
        touched
    }

    /// The line of the search at the top of the pane, and how it goes on.
    fn search(&mut self, ui: &mut Ui, pane: Rect, look: &Look<'_>) -> find::Wants {
        let mut wants = find::Wants::default();
        self.line = 0.;
        let Some(find) = &mut self.find else {
            return wants;
        };
        let mut top = ui.new_child(UiBuilder::new().max_rect(pane));
        wants.closes = find.show(&mut top);
        if wants.closes {
            self.find = None;
            ui.ctx().request_repaint();
            return wants;
        }
        self.line = top.min_rect().height();
        if let Some(frame) = &self.frame {
            wants.scroll = find.seek(ui.ctx(), frame, &self.view, look);
        }
        wants
    }

    /// Whether the screen has room here in the usual size of its letters.
    fn fits(&self, ui: &mut Ui, room: Rect) -> bool {
        let place = ui.new_child(UiBuilder::new().max_rect(room));
        let (cols, rows) = canvas::fit(&place, true);
        self.frame.as_ref().is_some_and(|frame| {
            let wide = frame.rows.first().map_or(0, Vec::len);
            wide <= cols.into() && frame.rows.len() <= rows.into()
        })
    }

    /// Keep the PTY at the height it had before the question appeared. Only
    /// the visible rows receive clicks. Codex can still show the whole answer
    /// to the host, including when a host update is waiting on this session.
    pub(super) fn program_room(&self, room: Rect) -> Rect {
        room.with_max_y(room.bottom() + self.question_height)
    }

    /// Delay physical resize hints while dragging. The displayed font is
    /// independent of the wait and of the size returned by the host.
    fn rests(&mut self, ui: &mut Ui, room: Rect) -> bool {
        let place = ui.new_child(UiBuilder::new().max_rect(self.program_room(room)));
        let size = canvas::fit(&place, true);
        let (now, held) = ui.input(|input| (input.time, input.pointer.any_down()));
        let rests = self.fitting.rests(size, now, held);
        if !rests {
            ui.ctx().request_repaint_after(Fitting::REST);
        }
        rests
    }

    fn grid(
        &mut self,
        ui: &mut Ui,
        room: Rect,
        look: &Look<'_>,
        whole: bool,
        preview: Option<usize>,
        reflowed: Option<&(canvas::Reflow, TerminalMarks)>,
        composited: Option<(&Frame, &TerminalMarks)>,
    ) -> Touched {
        let blank = Frame {
            rows: Vec::new(),
            background: togle_session::Rgb(0, 0, 0),
            cursor: None,
        };
        let frame = self.frame.as_ref().unwrap_or(&blank);
        let reflow = reflowed.map(|(reflow, _)| reflow);
        let (shown, marks, preview): (std::borrow::Cow<'_, Frame>, &TerminalMarks, Option<usize>) =
            if let Some((comp_frame, comp_marks)) = composited {
                (
                    std::borrow::Cow::Borrowed(comp_frame),
                    comp_marks,
                    preview.and_then(|row| match reflow {
                        Some(reflow) => reflow.row_of_source(row),
                        None => Some(row),
                    }),
                )
            } else if let Some((reflow, marks)) = reflowed {
                (
                    std::borrow::Cow::Borrowed(&reflow.frame),
                    marks,
                    preview.and_then(|row| reflow.row_of_source(row)),
                )
            } else {
                let shown = match &self.find {
                    Some(find) => find.marked(frame, &self.view, look.shown),
                    None => std::borrow::Cow::Borrowed(frame),
                };
                (shown, &self.view.marks, preview)
            };
        let grid = Grid {
            frame: &shown,
            marks,
            room: (look.fit && !whole).then(|| ui.available_size()),
            title: look.title,
            typing: look.writable,
            cursor: self.view.cursor,
        };
        let cell = grid.cell(ui);
        let fits = grid.room;
        let wheel = self.wheel(look);
        let mut paste = false;
        let selection = &mut self.selection;
        let mut menu = |ui: &mut Ui| {
            paste |= MenuItem::new("Paste").show(ui, look.writable);
            menu_divider(ui);
            let inner = egui::Frame::NONE.inner_margin(Margin::symmetric(4, 6));
            if inner
                .show(ui, |ui| terminal_look::controls(ui, Density::Desktop))
                .inner
            {
                theme::keep_terminals(ui.ctx());
            }
        };
        // Split panes silence keyboard input during the press that switches
        // panes. Still arm the targeted cell, even for a fast tap that starts
        // and ends in one frame. A muted release alone cannot send input.
        let mouse = (look.fit
            && self.pointer
            && !wheel.is_history()
            && (!look.quiet || ui.input(|i| i.pointer.primary_pressed())))
        .then_some(wheel);
        let (response, link) = if look.fit {
            let local = self.gestures.begin(ui, room, mouse, wheel);
            let (response, link) =
                draw_interactive_terminal(ui, &grid, selection, &mut menu, local, preview);
            (response, self.gestures.link(link))
        } else {
            let area = egui::ScrollArea::both();
            area.show(ui, |ui| {
                draw_selectable_terminal(ui, &grid, selection, &mut menu)
            })
            .inner
        };
        drop(grid);
        drop(shown);
        if let Some(link) = link {
            if look.away && answers_there(&link) {
                self.note(
                    "Sign in to Codex on the server.",
                    "Press Esc and choose Sign in with Device Code. This browser link needs port forwarding.",
                );
                self.note
                    .iter_mut()
                    .for_each(|note| note.link = Some(link.clone()));
            } else {
                ui.ctx().open_url(egui::OpenUrl::new_tab(link));
            }
        }
        if look.focus {
            response.request_focus();
        }
        let spoken = if look.writable {
            Takes::Line
        } else {
            Takes::Nothing
        };
        takes(ui.ctx(), response.id, spoken);
        let mut touched = Touched {
            words: String::new(),
            turns: String::new(),
            files: None,
            elsewhere: false,
            takes_back: false,
            scroll: 0,
            room,
            rests: false,
            response,
        };
        let swipe = if look.fit {
            self.gestures.update(
                ui,
                &mut touched,
                cell,
                reflow.map(|r| &r.frame).or(self.frame.as_ref()),
                reflow,
                mouse,
            )
        } else {
            0.
        };
        self.turned(ui, look, cell, swipe, reflow, &mut touched);
        paste |= self.follow_paste(ui.input(|input| input.time), look, &mut touched);
        if ui.input(|input| input.pointer.any_pressed()) && ui.rect_contains_pointer(room) {
            self.rest.ends();
        }
        // A key that pressed a control of the pane must not reach the program.
        let typing = !look.focus && !look.quiet && !look.keys_taken && touched.response.has_focus();
        if typing && look.writable {
            let waits = paste
                || self.clip.is_some()
                || look.uploads
                || touched.files.is_some()
                || !self.after.is_empty();
            // Only encode here. Clipboard I/O and sending stay outside the
            // input lock, without cloning a potentially large paste.
            paste = ui.input_mut(|input| {
                self.rest.drop(input);
                let own = program_pastes(cfg!(target_os = "linux"), look.away, input.modifiers);
                if waits {
                    let now = input.time;
                    return !self.wait(&input.events, own, now, &mut touched) && paste;
                }
                self.typed(&input.events, own, input.time, look, &mut touched)
            });
        } else {
            self.composing = false;
        }
        self.compose(ui, look, reflowed, fits, typing, &touched.response);
        if touched.response.has_focus() {
            // What is left of these keys would change the size of the window.
            ui.input_mut(|input| input.events.retain(|event| !zooms(event)));
        }
        if paste {
            self.read_clipboard();
        }
        touched
    }

    /// The input method stays on while this program takes keys, also when it
    /// hides its cursor. `fits` is the room of the drawn screen.
    fn compose(
        &mut self,
        ui: &Ui,
        look: &Look<'_>,
        reflowed: Option<&(canvas::Reflow, TerminalMarks)>,
        fits: Option<Vec2>,
        typing: bool,
        response: &egui::Response,
    ) {
        let older = look.back > 0 || look.shown > 0;
        let takes = look.writable && response.has_focus();
        if !typing || !takes || older || self.rest.why().is_some() {
            self.composed.ends();
        }
        let Some((frame, marks)) = reflowed
            .map(|(reflow, marks)| (&reflow.frame, marks))
            .or_else(|| self.frame.as_ref().map(|frame| (frame, &self.view.marks)))
            .filter(|_| takes)
        else {
            return;
        };
        let grid = Grid {
            frame,
            marks,
            room: fits,
            title: look.title,
            typing: true,
            cursor: self.view.cursor,
        };
        if older {
            // They have no place for a letter. The cursor can still be in view.
            if let Some(at) = frame.cursor {
                canvas::words_at(ui, &grid, response.rect, at);
            }
            return;
        }
        let places = ui.input(|input| {
            let events = if typing { &input.events[..] } else { &[] };
            self.composed.follow(frame, events, input.time)
        });
        let Some(places) = places else { return };
        canvas::words_at(ui, &grid, response.rect, places.list);
        let word = self.composed.word();
        if !word.is_empty() && !secret(frame, places.word) {
            canvas::draw_composed(ui, &grid, response.rect, places.word, word);
        }
    }

    fn wheel(&self, look: &Look<'_>) -> Wheel {
        if look.writable && look.back == 0 {
            self.view.wheel
        } else {
            Wheel::History
        }
    }

    /// The wheel moves through the lines, turns for the program, or changes
    /// the size of the letters.
    fn turned(
        &mut self,
        ui: &mut Ui,
        look: &Look<'_>,
        cell: Vec2,
        swipe: f32,
        reflow: Option<&canvas::Reflow>,
        touched: &mut Touched,
    ) {
        if look.quiet {
            self.turning = Turning::default();
            self.gestures.stop();
            return;
        }
        let room = touched.room;
        let over = ui.rect_contains_pointer(room);
        let mut letters = 0.;
        if over || swipe != 0. {
            let mut turned = if over {
                ui.input(|input| turned(&input.events, cell.y, room.height() / cell.y))
            } else {
                motion::Turned::default()
            };
            turned.rows += swipe / cell.y;
            letters = turned.letters;
            if look.fit {
                if over && self.viewport.right > 0 {
                    let across = ui.input(|input| {
                        motion::across(&input.events, cell.x, room.width() / cell.x)
                    });
                    if self.viewport.pan(across) {
                        ui.ctx().request_repaint();
                    }
                }
                // Nothing around the terminal scrolls with it.
                ui.input_mut(|input| input.smooth_scroll_delta = Vec2::ZERO);
            }
            if look.fit && (turned.saved != 0. || turned.rows != 0.) {
                let at = if swipe != 0. {
                    self.gestures.place()
                } else {
                    ui.input(|input| input.pointer.hover_pos())
                }
                .unwrap_or(room.center());
                let at = (at - touched.response.rect.min) / cell;
                let rows = reflow
                    .map(|r| r.frame.rows.as_slice())
                    .or_else(|| self.frame.as_ref().map(|frame| frame.rows.as_slice()))
                    .unwrap_or(&[][..]);
                let last = (rows.first().map_or(0, Vec::len), rows.len());
                let place = |at: f32, count: usize| at.clamp(0., count.max(1) as f32 - 1.) as u16;
                let at = (place(at.x, last.0), place(at.y, last.1));
                let at = reflow
                    .and_then(|r| r.source_cell(usize::from(at.0), usize::from(at.1)))
                    .unwrap_or(at);
                // Lines that someone looks back at are not the program's.
                let own = self.wheel(look);
                for (wheel, rows) in [(Wheel::History, turned.saved), (own, turned.rows)] {
                    let steps = self.turning.rows(wheel, rows);
                    let rest = self.viewport.vertical(steps, look.back, !wheel.is_history());
                    if rest != steps {
                        ui.ctx().request_repaint();
                    }
                    let steps = rest;
                    if steps == 0 {
                        continue;
                    }
                    match wheel.keys(steps, at) {
                        Some(turns) => touched.turns += &turns,
                        None => touched.scroll = touched.scroll.saturating_add(steps),
                    }
                }
            }
        } else {
            self.turning = Turning::default();
        }
        if look.fit && !look.focus && !look.keys_taken && touched.response.has_focus() {
            // Handle history before the keyboard encoder. Unmodified keys
            // belong to the shell or editor, including in alternate screens.
            let shown = self.frame.as_ref().map_or(0, |frame| frame.rows.len());
            let page = ((room.height() / cell.y) as usize).min(shown).max(2) as i32 - 1;
            let mut moved = false;
            ui.input_mut(|input| {
                input.events.retain(|event| {
                    let Some(amount) = motion::history_key(event, page) else {
                        return true;
                    };
                    let remaining = self.viewport.vertical(amount, look.back, false);
                    moved |= remaining != amount;
                    touched.scroll = touched.scroll.saturating_add(remaining);
                    false
                });
            });
            // Repainting takes the same context lock as editing input.
            if moved {
                ui.ctx().request_repaint();
            }
        }
        if touched.scroll != 0 {
            // No further than the first line and the last one.
            let most = look.above.unwrap_or(u64::MAX).min(HISTORY.into()) as u32;
            let most = most.saturating_sub(look.back).cast_signed();
            touched.scroll = touched.scroll.clamp(-look.back.cast_signed(), most);
            if touched.scroll == 0 {
                self.gestures.stop();
            } else {
                ui.ctx().request_repaint();
            }
        }
        self.letters(
            ui,
            !look.keys_taken && touched.response.has_focus(),
            over,
            letters,
        );
    }

    /// Ctrl with plus, minus, zero or the wheel changes the size of the
    /// letters. The keys are for this terminal when it has the keyboard, or
    /// when nothing else has it and the pointer is here.
    fn letters(&mut self, ui: &mut Ui, focused: bool, over: bool, turn: f32) {
        let ctx = ui.ctx();
        let mut reset = false;
        let mut steps = self.turning.letters(turn);
        if focused || (over && ctx.memory(|memory| memory.focused().is_none())) {
            ctx.input_mut(|input| {
                input.events.retain(|event| {
                    match size_key(event) {
                        None => return true,
                        Some(0) => (reset, steps) = (true, 0),
                        Some(step) => steps = steps.saturating_add(step),
                    }
                    false
                });
            });
        }
        if !reset && steps == 0 {
            return;
        }
        let mut look = TerminalLook::of(ctx);
        if reset {
            look.size = None;
        }
        if steps != 0 {
            look = look.resized(Density::Desktop, steps);
        }
        theme::change_terminals(ctx, look);
    }

    /// The vertical track covers both the PTY's visible lines and scrollback.
    /// The horizontal one only moves the device's own view.
    fn bar(
        &mut self,
        ui: &mut Ui,
        track: Rect,
        look: &Look<'_>,
        touched: &mut Touched,
        across: bool,
        displayed_dims: Option<(u32, u32)>,
    ) {
        let history = look.above.unwrap_or_default().min(HISTORY.into()) as u32;
        let view = &mut self.viewport;
        let rows = self.frame.as_ref().map_or(&[][..], |frame| &frame.rows);
        let (disp_cols, disp_rows) = displayed_dims.unwrap_or_else(|| {
            (
                rows.first().map_or(0, Vec::len) as u32,
                rows.len() as u32,
            )
        });
        let (count, above, mut back, grip, id, label) = if across {
            (
                disp_cols,
                view.right,
                view.right - view.left,
                &mut view.horizontal_grip,
                "terminal-pan",
                "Scroll across the terminal",
            )
        } else {
            (
                disp_rows,
                history + view.bottom,
                look.back.saturating_add_signed(touched.scroll) + view.bottom - view.top,
                &mut self.grip,
                "terminal-scroll",
                "Scroll through the terminal",
            )
        };
        let bar = Bar {
            track: if across {
                track.width()
            } else {
                track.height()
            },
            above,
            shown: count.saturating_sub(if across { view.right } else { view.bottom }),
        };
        if bar.above == 0 || bar.shown == 0 || !bar.movable() {
            *grip = None;
            return;
        }
        let id = ui.id().with(id);
        // The Tab key passes it, because the keyboard belongs to the program.
        let hold = ui.interact(track, id, Sense::CLICK | Sense::DRAG);
        let held = hold.is_pointer_button_down_on();
        if let Some(at) = hold.interact_pointer_pos().filter(|_| held) {
            let at = if across {
                at.x - track.left()
            } else {
                at.y - track.top()
            };
            let handle = bar.handle(back);
            let middle = (handle.end - handle.start) / 2.;
            let grip = *grip.get_or_insert(if handle.contains(&at) {
                at - handle.start
            } else {
                middle
            });
            let wanted = bar.back(at - grip);
            if wanted != back {
                if across {
                    view.left = view.right.saturating_sub(wanted);
                } else {
                    view.top = view.bottom.saturating_sub(wanted);
                    view.set_pinned(wanted == 0);
                    touched.scroll =
                        wanted.saturating_sub(view.bottom).cast_signed() - look.back.cast_signed();
                }
                back = wanted;
                ui.ctx().request_repaint();
            }
        } else {
            *grip = None;
        }
        if hold.clicked() && self.focused.is_some() {
            // The keyboard stays with the program.
            touched.response.request_focus();
        }
        let line = f64::from(bar.above - back.min(bar.above));
        hold.widget_info(|| WidgetInfo::slider(true, line, label));
        let look = TerminalLook::of(ui.ctx());
        let (wide, share) = match (held, hold.hovered()) {
            (true, _) => (7., 0.7),
            (_, true) => (7., 0.55),
            _ => (5., 0.4),
        };
        let handle = bar.handle(back);
        let place = if across {
            Rect::from_x_y_ranges(
                track.left() + handle.start..=track.left() + handle.end,
                track.bottom() - wide..=track.bottom(),
            )
        } else {
            Rect::from_x_y_ranges(
                track.right() - wide..=track.right(),
                track.top() + handle.start..=track.top() + handle.end,
            )
        };
        // The words of some palettes are too faint for a thin line.
        let color = if look.dark(ui.visuals()) {
            Color32::WHITE
        } else {
            Color32::BLACK
        };
        ui.painter()
            .rect_filled(place, wide / 2., color.gamma_multiply(share));
    }

    /// Returns whether a paste came without words. `own` leaves the paste to
    /// the program.
    fn typed(
        &mut self,
        events: &[Event],
        own: bool,
        now: f64,
        look: &Look<'_>,
        touched: &mut Touched,
    ) -> bool {
        let mut empty = false;
        let mut problem = None;
        let mut done = 0;
        for part in
            events.chunk_by(|a, b| !matches!(a, Event::Paste(_)) && !matches!(b, Event::Paste(_)))
        {
            done += part.len();
            if let [Event::Paste(words)] = part {
                if own {
                    touched.words.push('\x16');
                    continue;
                }
                empty = words.is_empty();
                self.paste(words, look, touched);
                if empty || touched.files.is_some() {
                    empty &= !self.wait(&events[done..], own, now, touched);
                    break;
                }
                continue;
            }
            match keyboard::capture(part, &mut self.composing, &mut Default::default()) {
                Ok(words) if touched.words.is_empty() => touched.words = words,
                Ok(words) => touched.words += &words,
                Err(error) => problem = Some(error.to_string()),
            }
        }
        if let Some(problem) = problem {
            self.note("Couldn’t paste.", problem);
        }
        if !touched.words.is_empty() {
            self.selection.clear();
        }
        // With Shift or Alt it begins another line of the message. One that
        // chooses a composed word sends nothing.
        let enter = |event: &Event| {
            matches!(event, Event::Key { key: Key::Enter, pressed: true, modifiers, .. }
                if !modifiers.shift && !modifiers.alt)
        };
        if touched.words.contains('\r') && events.iter().any(enter) {
            self.note.take_if(|note| note.enter);
        }
        empty
    }

    /// The keys after a paste follow it into the program, unless that asks
    /// something by now. Returns whether they hold another paste that only the
    /// clipboard knows.
    fn follow_paste(&mut self, now: f64, look: &Look<'_>, touched: &mut Touched) -> bool {
        if !look.writable {
            self.forget_waiting();
        }
        if self.clip.is_none() {
            // Files can take longer on their way to another computer.
            self.since = now;
        } else if !self.after.is_empty() && now - self.since >= BEHIND {
            // The next line must not wait for it, and a late answer is for
            // nobody.
            self.clip = None;
            self.lose_waiting(SLOW);
        }
        if self.clip.is_some() || look.uploads {
            return false;
        }
        let ended = std::mem::take(&mut self.ended);
        let mut asks = false;
        if !self.after.is_empty() {
            if look.back > 0 || look.shown > 0 {
                // Older lines don't show what the program does.
                if look.back > 0 {
                    touched.scroll = -(look.back as i32);
                }
                self.ended = ended;
                return false;
            }
            if self.asks() {
                self.lose_waiting(ASKS);
                return false;
            }
            let after = std::mem::take(&mut self.after);
            asks = self.typed(&after, false, now, look, touched);
        }
        if asks || touched.files.is_some() || !self.after.is_empty() {
            // Another paste is on its way in front of that Enter.
            self.ended = ended;
        } else if ended && self.note.is_none() {
            // A note about the paste itself says more.
            self.hears(Says::Stands);
        }
        asks
    }

    /// These keys come after a paste that is not in the program yet. An Enter
    /// goes nowhere, because the program can ask something by then. Ctrl+C
    /// goes at once, and takes back all before it, as in any terminal.
    /// Returns whether it did.
    fn wait(&mut self, mut events: &[Event], own: bool, now: f64, touched: &mut Touched) -> bool {
        let interrupt = events.iter().rposition(interrupts);
        // The input method has the keys until its word is there.
        let mut chooses = matches!(self.after.last(), Some(Event::Ime(ImeEvent::Preedit(words)))
            if !words.is_empty());
        if let Some(at) = interrupt {
            self.after.clear();
            self.ended = false;
            self.clip = None;
            touched.files = None;
            touched.takes_back = true;
            chooses = false;
            touched.words.push('\x03');
            events = &events[at + 1..];
        }
        let keys = |event: &&Event| {
            matches!(
                event,
                Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Ime(_)
            )
        };
        let mut events = events.iter().filter(keys).peekable();
        while let Some(event) = events.next() {
            if let Event::Key {
                key: Key::Enter,
                pressed,
                ..
            } = event
            {
                // One beside a composed word chooses that word.
                let next = matches!(events.peek(), Some(Event::Ime(ime)) if written(ime));
                let chosen = std::mem::take(&mut chooses) || next;
                // After Ctrl+C no paste stands in front of it.
                let behind = interrupt.is_none() || !self.after.is_empty();
                self.ended |= *pressed && !chosen && behind;
                continue;
            }
            if let Event::Ime(ime) = event {
                chooses |= written(ime);
                if self.ended && !written(ime) {
                    continue;
                }
            }
            if matches!(event, Event::Key { pressed: false, .. }) {
                continue;
            }
            // Page Up or Escape begins no line.
            if self.ended && line(event) {
                // Without the Enter, both lines would be one.
                self.lose_waiting(SECOND);
                break;
            }
            if self.after.is_empty() {
                self.since = now;
            }
            self.after.push(match event {
                // The program reads the clipboard itself then.
                Event::Paste(_) if own => Event::Key {
                    key: Key::V,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::CTRL,
                },
                event => event.clone(),
            });
        }
        let size = |event: &Event| match event {
            Event::Text(words) | Event::Paste(words) => words.len(),
            _ => 1,
        };
        if self.after.iter().map(size).sum::<usize>() > PASTE {
            self.lose_waiting(TOO_MUCH);
        }
        interrupt.is_some()
    }

    fn paste(&mut self, words: &str, look: &Look<'_>, touched: &mut Touched) {
        if look.away
            && look.files == Some(true)
            && let Some((picture, words)) = clipboard::shown_picture(words)
        {
            touched.files = Some(Files {
                paths: vec![picture],
                words,
                pasted: true,
            });
        } else {
            let pasted = keyboard::paste(words, self.view.pastes);
            if touched.words.is_empty() {
                touched.words = pasted;
            } else {
                touched.words += &pasted;
            }
        }
    }

    fn read_clipboard(&mut self) {
        if self.clip.is_some() {
            return;
        }
        let read =
            togle_native_host::dev_home().and_then(|folder| clipboard::read(folder.join("pasted")));
        match read {
            Ok(reading) => self.clip = Some(reading),
            Err(error) => self.note("Couldn’t paste.", error.to_string()),
        }
    }

    /// Adds what the clipboard held, once it is read.
    fn pasted(&mut self, ctx: &egui::Context, look: &Look<'_>, touched: &mut Touched) {
        let Some(reading) = &self.clip else { return };
        let clip = match reading.try_recv() {
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(40));
                return;
            }
            Err(TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("There was no picture to paste."))
            }
            Ok(clip) => clip,
        };
        self.clip = None;
        match clip {
            Ok(_) if !look.writable => {}
            Ok(Clip::Empty) if !self.after.iter().any(line) => {
                if std::mem::take(&mut self.ended) {
                    self.hears(Says::Again);
                }
            }
            Ok(Clip::Empty) => {}
            Ok(Clip::Words(words)) => self.paste(&words, look, touched),
            Ok(Clip::Files(paths)) => {
                touched.files = Some(Files {
                    paths,
                    pasted: true,
                    ..Files::default()
                });
            }
            Err(error) => self.note("The picture was not pasted.", error.to_string()),
        }
    }

    /// Notes stand over the screen and leave the program its rows. `banner`
    /// says that the connection ended, with a button when it can start again.
    /// Returns whether someone pressed that button.
    pub fn notes(&mut self, ui: &mut Ui, pane: Rect, banner: Option<(&str, Option<&str>)>) -> bool {
        let id = ui.id().with("terminal-notes");
        // The line of the search stays in view.
        let mut room = pane.with_min_y(pane.top() + self.line).shrink(12.);
        let mut again = false;
        if let Some((text, action)) = banner {
            let shown = PaneNote {
                title: None,
                text,
                action,
            }
            .show(ui, id.with("banner"), room);
            again = shown.0 == Some(NoteAction::Act);
            room = shown.1;
        }
        // It says that a click leads into the terminal, and can be gone in the
        // frame of that click.
        let note = self.early_note.take();
        let pressed = ui.input(|input| {
            let at = input
                .pointer
                .interact_pos()
                .filter(|_| input.pointer.any_pressed());
            at.is_some_and(|at| note.is_some_and(|note| note.contains(at)))
        });
        if pressed {
            self.on_note = true;
            self.rest.ends();
        }
        if self.on_note {
            // egui takes the keyboard from the letters for that press.
            self.on_note = ui.input(|input| input.pointer.any_down());
            self.take_keyboard(ui.ctx());
        }
        let early = match self.rest.why() {
            Some(why) => Says::Drops(why),
            None => self.early,
        };
        self.early = Says::Nothing;
        if self.note.as_ref().is_some_and(|note| note.enter) && self.asks() {
            self.note = None;
        }
        // A fresh shell has its prompt where notes stand.
        let prompt = self.below_prompt(ui, pane);
        let below = |room: Rect| room.with_min_y(prompt.map_or(room.top(), |y| y.max(room.top())));
        if !early.once()
            && let Some((title, text)) = early.note()
        {
            room = below(room);
            let shown = PaneNote {
                title: Some(&title),
                text: &text,
                action: None,
            }
            .show(ui, id.with("early"), room);
            self.early_note = Some(room.with_max_y(shown.1.top()));
            room = shown.1;
        }
        if let Some(note) = &self.note {
            room = below(room);
            let left = note
                .until
                .map(|until| until.saturating_duration_since(Instant::now()));
            let shown = PaneNote {
                title: Some(&note.title),
                text: &note.text,
                action: note.link.as_ref().map(|_| "Open anyway"),
            }
            .show(ui, id, room);
            room = shown.1;
            if let Some(left) = left {
                ui.ctx().request_repaint_after(left);
            }
            if shown.0 == Some(NoteAction::Act)
                && let Some(link) = &note.link
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(link));
            }
            if shown.0.is_some() {
                self.take_keyboard(ui.ctx());
            }
            if shown.0.is_some() || left.is_some_and(|left| left.is_zero()) {
                self.note = None;
            }
        }
        self.free = Some((pane, room.top()));
        again
    }
}

/// The keys that egui uses to change the size of the whole window.
fn zooms(event: &Event) -> bool {
    use egui::Key::{Equals, Minus, Num0, Plus};
    matches!(event, Event::Key { key: Plus | Equals | Minus | Num0, modifiers, .. } if modifiers.command)
}

/// A Codex sign-in that returns to a port of the computer it started on.
fn answers_there(link: &str) -> bool {
    let Ok(link) = url::Url::parse(link) else {
        return false;
    };
    let page = link.origin().ascii_serialization() == "https://auth.openai.com"
        && matches!(link.path(), "/oauth/authorize" | "/authorize");
    let back = link
        .query_pairs()
        .find(|(name, _)| name == "redirect_uri")
        .and_then(|(_, back)| url::Url::parse(&back).ok());
    page && back.is_some_and(|back| {
        back.scheme() == "http"
            && matches!(back.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
            && back.port().is_some()
            && back.path() == "/auth/callback"
    })
}

/// Stands over the last rows of a screen that looks back.
pub(crate) fn latest(ui: &mut Ui, pane: Rect, id: Id) -> bool {
    latest_above(ui, pane, id, 0.)
}

/// Stands above any pinned prompt dock at the bottom of the screen.
pub(crate) fn latest_above(ui: &mut Ui, pane: Rect, id: Id, above: f32) -> bool {
    const LABEL: &str = "Jump to latest";
    let colors = palette(ui.visuals());
    let font = egui::FontId::proportional(12.);
    let words = ui.painter().layout_no_wrap(LABEL.into(), font, colors.ink);
    let size = words.size() + vec2(20., 10.);
    let corner = pane.right_bottom() - vec2(12., FOOT + 8. + above);
    let place = Align2::RIGHT_BOTTOM.anchor_size(corner, size);
    let press = ui.interact(place, id, Sense::click());
    press.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, LABEL));
    let fill = if press.hovered() || press.has_focus() {
        colors.raised
    } else {
        colors.surface
    };
    let edge = Stroke::new(1_f32, colors.line);
    ui.painter().rect(place, 8, fill, edge, StrokeKind::Inside);
    let at = place.center() - words.size() / 2.;
    ui.painter().galley(at, words, colors.ink);
    press.clicked()
}

/// Files that someone dropped on this pane.
fn dropped_on(ctx: &egui::Context, pane: Rect) -> Vec<PathBuf> {
    let files: Vec<_> = ctx.input(|input| {
        let files = input.raw.dropped_files.iter();
        files.filter_map(|file| file.path.clone()).collect()
    });
    if files.is_empty() || !drop_point(ctx).is_some_and(|at| pane.contains(at)) {
        return Vec::new();
    }
    files
}

/// The system does not report the pointer while it carries files.
fn drop_point(ctx: &egui::Context) -> Option<Pos2> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
        let mut at = POINT { x: 0, y: 0 };
        let window = ctx.input(|input| input.viewport().inner_rect);
        if let Some(window) = window
            && unsafe { GetCursorPos(&mut at) } != 0
        {
            let scale = ctx.pixels_per_point();
            let at = Pos2::new(at.x as f32 / scale, at.y as f32 / scale);
            return Some(at - window.min.to_vec2());
        }
    }
    ctx.pointer_latest_pos()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{file_dialog::MadeUp, made_up_host::drawn};
    use eframe::egui::{MouseWheelUnit, pos2};
    use togle_native_terminal::{Cell, Rgb};

    fn screen(pastes: bool) -> Screen {
        let cell = Cell {
            text: "x".into(),
            foreground: Rgb(250, 250, 250),
            background: Rgb(20, 20, 20),
            selected: false,
            style: Default::default(),
        };
        let mut screen = Screen::default();
        let frame = Frame {
            rows: vec![vec![cell; 20]; 5],
            background: Rgb(20, 20, 20),
            cursor: Some((0, 0)),
        };
        let view = ScreenView {
            pastes,
            ..Default::default()
        };
        screen.set(frame, view);
        screen
    }

    const LOOK: Look<'static> = Look {
        title: "Terminal",
        fit: true,
        follows: true,
        writable: true,
        back: 0,
        shown: 0,
        above: Some(0),
        focus: false,
        quiet: false,
        keys_taken: false,
        files: Some(true),
        away: false,
        uploads: false,
    };

    /// What a focused screen makes of these events.
    fn typed(screen: &mut Screen, look: &Look<'_>, events: &[Event]) -> Touched {
        let ctx = egui::Context::default();
        let mut touched = None;
        for (focus, events) in [(true, vec![]), (false, events.to_vec())] {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500., 300.))),
                events,
                ..Default::default()
            };
            let look = Look { focus, ..*look };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    touched = Some(screen.show(ui, &look));
                });
            });
        }
        touched.unwrap()
    }

    /// A pane in a window, with the pointer in it and the keyboard on it.
    struct Stage {
        ctx: egui::Context,
        screen: Screen,
        time: f64,
        window: Vec2,
        shapes: Vec<egui::epaint::ClippedShape>,
        /// The corner of its screen, and where the input method has its list.
        corner: Pos2,
        ime: Option<Rect>,
        opened: Vec<String>,
        copied: Vec<String>,
        preview: Option<usize>,
        /// The sizes that its program got.
        told: Vec<(u16, u16)>,
    }

    impl Stage {
        fn new(wheel: Wheel) -> Self {
            let mut stage = Self {
                ctx: egui::Context::default(),
                screen: screen(true),
                time: 0.,
                window: vec2(500., 300.),
                shapes: Vec::new(),
                corner: Pos2::ZERO,
                ime: None,
                opened: Vec::new(),
                copied: Vec::new(),
                preview: None,
                told: Vec::new(),
            };
            stage.screen.view.wheel = wheel;
            let focus = Look {
                focus: true,
                ..LOOK
            };
            stage.frame(&focus, vec![Event::PointerMoved(pos2(50., 50.))]);
            stage.frame(&LOOK, vec![]);
            stage
        }

        fn frame(&mut self, look: &Look<'_>, events: Vec<Event>) -> Touched {
            self.time += 0.02;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.window)),
                time: Some(self.time),
                focused: true,
                events,
                ..Default::default()
            };
            let mut touched = None;
            let output = self.ctx.run(input, |ctx| {
                let page = egui::CentralPanel::default().frame(egui::Frame::NONE);
                page.show(ctx, |ui| {
                    let shown = self.screen.show_with_preview(ui, look, self.preview);
                    if shown.rests {
                        let grid = ui.new_child(
                            UiBuilder::new().max_rect(self.screen.program_room(shown.room)),
                        );
                        self.told.push(canvas::fit(&grid, true));
                        self.told.dedup();
                    }
                    touched = Some(shown);
                });
            });
            self.shapes = output.shapes;
            self.ime = output.platform_output.ime.map(|ime| ime.rect);
            self.opened.extend(
                output
                    .platform_output
                    .commands
                    .into_iter()
                    .filter_map(|command| match command {
                        egui::OutputCommand::OpenUrl(link) => Some(link.url),
                        egui::OutputCommand::CopyText(text) => {
                            self.copied.push(text);
                            None
                        }
                        _ => None,
                    }),
            );
            let touched = touched.unwrap();
            self.corner = touched.response.rect.min;
            touched
        }

        fn shows(&mut self, frame: Frame) {
            let view = self.screen.view.clone();
            self.screen.set(frame, view);
        }

        /// The column and the row of the list of an input method.
        fn list(&self) -> Option<(u16, u16)> {
            self.ime.map(|list| self.cell(list.min))
        }

        /// The same for this word on the screen.
        fn word(&self, word: &str) -> Option<(u16, u16)> {
            let shape = self.shapes.iter().find(|shape| match &shape.shape {
                egui::Shape::Text(text) => text.galley.text() == word,
                _ => false,
            })?;
            Some(self.cell(shape.clip_rect.min))
        }

        fn cell(&self, at: Pos2) -> (u16, u16) {
            let cell = (at - self.corner) / self.ime.unwrap().size();
            (cell.x.round() as u16, cell.y.round() as u16)
        }

        fn rest(&mut self) {
            for _ in 0..12 {
                self.frame(&LOOK, vec![]);
            }
        }

        fn turn(&mut self, look: &Look<'_>, turn: f32, modifiers: Modifiers) -> (i32, String) {
            let event = Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0., turn),
                modifiers,
            };
            let touched = self.frame(look, vec![event]);
            (touched.scroll, touched.turns)
        }

        fn letters(&self) -> f32 {
            TerminalLook::of(&self.ctx).size(Density::Desktop)
        }
    }

    fn button(at: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn key(key: egui::Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// The box of Claude Code below this many rows. It hides the cursor and
    /// draws its own.
    fn claude(above: usize) -> Frame {
        let line = "─".repeat(40);
        let mut rows = vec!["● Works"; above];
        rows.extend([&line, "❯ fix", &line, "  ? for shortcuts"]);
        let mut frame = drawn(&rows);
        frame.rows[above + 1][5].style.flags = togle_session::CellStyle::INVERSE;
        frame
    }

    fn part(word: &str) -> Event {
        Event::Ime(ImeEvent::Preedit(word.into()))
    }

    fn whole(word: &str) -> Event {
        Event::Ime(ImeEvent::Commit(word.into()))
    }

    #[test]
    fn the_input_method_stays_on_while_a_program_hides_its_cursor() {
        // The last one hides the cursor and draws none.
        for (frame, at) in [
            (drawn(&["$ |"]), (2, 0)),
            (claude(1), (5, 2)),
            (drawn(&["$ ", "Works"]), (2, 0)),
        ] {
            let mut stage = Stage::new(Wheel::History);
            stage.shows(drawn(&["$ |"]));
            stage.rest();
            stage.shows(frame);
            stage.rest();
            stage.rest();
            assert_eq!((stage.list(), stage.word("한")), (Some(at), None));
            for event in [Event::Ime(ImeEvent::Enabled), part("ㅎ"), part("한")] {
                assert_eq!(stage.frame(&LOOK, vec![event]).words, "");
                assert_eq!(stage.list(), Some(at));
            }
            // The program doesn't know this word, so it isn't on its screen.
            assert_eq!(stage.word("한"), Some(at));
            assert_eq!(stage.frame(&LOOK, vec![part(""), whole("한")]).words, "한");
            assert_eq!(stage.word("한"), None);
            // The next letter comes behind it.
            assert_eq!(stage.list(), Some((at.0 + 2, at.1)));
        }
    }

    #[test]
    fn a_moving_cursor_leaves_the_list_of_a_composed_word_alone() {
        let mut stage = Stage::new(Wheel::History);
        stage.shows(drawn(&["$ |"]));
        stage.frame(&LOOK, vec![part("に")]);
        let mut screens = Vec::new();
        for step in 0..12 {
            let mut frame = drawn(&["$ ", "Works"]);
            frame.cursor = (step % 3 > 0).then_some((step * 3, step % 5));
            screens.push(frame);
        }
        for frame in screens {
            stage.shows(frame);
            stage.frame(&LOOK, vec![]);
            assert_eq!(
                (stage.list(), stage.word("に")),
                (Some((2, 0)), Some((2, 0)))
            );
        }
        stage.frame(&LOOK, vec![Event::Ime(ImeEvent::Disabled)]);
        assert_eq!((stage.list(), stage.word("に")), (Some((33, 1)), None));

        // An agent that works moves its box. The word goes with it.
        stage.shows(claude(1));
        stage.rest();
        stage.rest();
        stage.frame(&LOOK, vec![part("に")]);
        for above in 2..7 {
            stage.shows(claude(above));
            stage.frame(&LOOK, vec![]);
            assert_eq!(stage.list(), Some((5, 2)));
            assert_eq!(stage.word("に"), Some((5, above as u16 + 1)));
        }
    }

    #[test]
    fn a_terminal_that_takes_no_keys_has_no_input_method() {
        let mut stage = Stage::new(Wheel::History);
        stage.shows(claude(1));
        stage.frame(&LOOK, vec![part("に")]);
        assert!(stage.ime.is_some() && stage.word("に").is_some());
        let locked = Look {
            writable: false,
            ..LOOK
        };
        let older = Look {
            back: 5,
            shown: 5,
            above: Some(100),
            ..LOOK
        };
        for look in [locked, older] {
            stage.frame(&look, vec![]);
            assert_eq!(stage.ime, None);
            stage.frame(&LOOK, vec![]);
            assert!(stage.ime.is_some() && stage.word("に").is_none());
        }
        // A dialog has the keyboard.
        let ctx = stage.ctx.clone();
        for _ in 0..2 {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| stage.screen.show(ui, &LOOK));
                egui::Modal::new("dialog".into()).show(ctx, |ui| ui.label("Sure?"));
            });
            stage.ime = output.platform_output.ime.map(|ime| ime.rect);
        }
        assert_eq!(stage.ime, None);
    }

    #[test]
    fn a_composed_word_stays_off_the_screen_when_it_is_a_secret_or_goes_nowhere() {
        let mut stage = Stage::new(Wheel::History);
        stage.shows(drawn(&["Password: |"]));
        stage.frame(&LOOK, vec![part("に")]);
        assert_eq!((stage.list(), stage.word("に")), (Some((10, 0)), None));
        // The beginning of this line got lost while someone composed a word.
        let mut stage = Stage::new(Wheel::History);
        stage.shows(drawn(&["$ |"]));
        stage.frame(&LOOK, vec![part("に")]);
        assert_eq!(stage.word("に"), Some((2, 0)));
        stage.screen.rest.begins(SLOW);
        stage.frame(&LOOK, vec![part("に")]);
        assert_eq!((stage.list(), stage.word("に")), (Some((2, 0)), None));
    }

    #[test]
    fn the_wheel_moves_through_the_lines_unless_the_program_takes_it() {
        let (none, shift) = (Modifiers::NONE, Modifiers::SHIFT);
        let long = Look {
            above: Some(100),
            ..LOOK
        };
        let lines = |rows| (rows, String::new());
        let mut shell = Stage::new(Wheel::History);
        assert_eq!(shell.turn(&long, 1., none), lines(3));
        assert_eq!(shell.turn(&long, -1., none), lines(0));
        // No further than the last line and the first one.
        let back = |back| Look { back, ..long };
        assert_eq!(shell.turn(&back(2), -1., none), lines(-2));
        assert_eq!(shell.turn(&back(99), 1., none), lines(1));
        assert_eq!(shell.turn(&LOOK, 1., none), lines(0));
        let unknown = Look {
            above: None,
            ..LOOK
        };
        assert_eq!(shell.turn(&unknown, 1., none), lines(3));
        // Nothing around the terminal moves with it.
        assert_eq!(shell.ctx.input(|i| i.smooth_scroll_delta), Vec2::ZERO);

        let mut editor = Stage::new(Wheel::Mouse);
        let turns = |turns: &str| (0, turns.to_owned());
        // The pointer is at 50 by 50, and a cell has 8 by 15.
        assert_eq!(editor.turn(&long, 1., none), turns("\x1b[<64;7;4M"));
        assert_eq!(editor.turn(&long, -1., none), turns("\x1b[<65;7;4M"));
        assert_eq!(editor.turn(&long, 1., shift), lines(3));
        // What someone looks back at is not the program's screen.
        assert_eq!(editor.turn(&back(9), 1., none), lines(3));
        // Someone else types there.
        let locked = Look {
            writable: false,
            ..long
        };
        assert_eq!(editor.turn(&locked, 1., none), lines(3));
        // Past the last cell of a small screen.
        editor.frame(&long, vec![Event::PointerMoved(pos2(450., 200.))]);
        assert_eq!(editor.turn(&long, 1., none), turns("\x1b[<64;20;5M"));
        // Over the button below, the wheel is not for the terminal.
        editor.frame(&long, vec![Event::PointerMoved(pos2(450., 290.))]);
        assert_eq!(editor.turn(&long, 1., none), lines(0));
    }

    #[test]
    fn a_click_beside_the_letters_leaves_the_keyboard_here() {
        // The second one is below the last row.
        let places = [pos2(8., 50.), pos2(50., 150.)];
        for (at, quick) in places.into_iter().flat_map(|at| [(at, false), (at, true)]) {
            let mut stage = Stage::new(Wheel::History);
            stage.screen.pad = vec2(20., 10.);
            stage.ctx.memory_mut(|memory| memory.stop_text_input());
            let [down, up] = [true, false].map(|pressed| button(at, pressed));
            if quick {
                stage.frame(&LOOK, vec![Event::PointerMoved(at), down, up]);
            } else {
                stage.frame(&LOOK, vec![Event::PointerMoved(at), down]);
                stage.frame(&LOOK, vec![up]);
            }
            let touched = stage.frame(&LOOK, vec![Event::Text("ls".into())]);
            assert_eq!(touched.words, "ls");
        }
    }

    #[test]
    fn a_muted_or_changed_terminal_never_inherits_a_partial_wheel_report() {
        let mut stage = Stage::new(Wheel::Mouse);
        let none = Modifiers::NONE;
        let half = |stage: &mut Stage| stage.turn(&LOOK, 0.5, none);
        let no_input = (0, String::new());
        assert_eq!(half(&mut stage), no_input);
        let quiet = Look {
            quiet: true,
            ..LOOK
        };
        assert_eq!(stage.turn(&quiet, 1., none), no_input);
        assert_eq!(half(&mut stage), no_input);
        for wheel in [Wheel::History, Wheel::Mouse] {
            let frame = stage.screen.frame.take().unwrap();
            stage.screen.set(
                frame,
                ScreenView {
                    wheel,
                    ..Default::default()
                },
            );
        }
        assert_eq!(half(&mut stage), no_input);
        assert_eq!(half(&mut stage).1, "\x1b[<64;7;4M");
    }

    #[test]
    fn a_paired_preview_cannot_open_an_unconfirmed_link() {
        let mut stage = Stage::new(Wheel::History);
        let at = pos2(50., 50.);
        let view = Look { away: true, ..LOOK };
        let row = &mut stage.screen.frame.as_mut().unwrap().rows[3];
        for (cell, letter) in row.iter_mut().zip("https://example.test".chars()) {
            cell.text = letter.into();
        }
        stage.preview = Some(3);
        stage.frame(&view, vec![button(at, true), button(at, false)]);
        assert!(stage.opened.is_empty());
        stage.rest();
        stage.rest();
        stage.preview = Some(2);
        stage.frame(&view, vec![button(at, true), button(at, false)]);
        assert_eq!(stage.opened, ["https://example.test/"]);
    }

    #[test]
    fn local_and_paired_link_clicks_open_on_this_device_and_skip_program_mouse_reports() {
        let point = pos2(50., 50.);
        for away in [false, true] {
            let view = Look { away, ..LOOK };
            let mut stage = Stage::new(Wheel::Mouse);
            stage.screen.pointer = true;
            stage
                .screen
                .view
                .marks
                .links
                .push(togle_session::TerminalLink {
                    row: 3,
                    from: 0,
                    to: 20,
                    url: "https://example.test/docs".into(),
                });
            let down = stage.frame(&view, vec![button(point, true)]);
            assert!(down.turns.is_empty() && stage.opened.is_empty());
            let up = stage.frame(&view, vec![button(point, false)]);
            assert!(up.turns.is_empty() && up.words.is_empty());
            assert_eq!(stage.opened, ["https://example.test/docs"]);
            stage.frame(&view, vec![button(point, true)]);
            stage.screen.view.marks.links.clear();
            let up = stage.frame(&view, vec![button(point, false)]);
            assert!(up.turns.is_empty());
            assert_eq!(stage.opened.len(), 1);
            let up = stage.frame(&view, vec![button(point, true), button(point, false)]);
            assert!(
                !up.turns.is_empty(),
                "the next ordinary click reaches the app"
            );
        }
    }

    #[test]
    fn only_an_explicit_live_mouse_mode_gets_a_click_on_a_real_cell() {
        let point = pos2(50., 50.);
        let click = |stage: &mut Stage, look: &Look<'_>, at: Pos2| {
            stage.frame(look, vec![Event::PointerMoved(at)]);
            let down = stage.frame(look, vec![button(at, true)]);
            assert!(down.turns.is_empty());
            stage.frame(look, vec![button(at, false)]).turns
        };
        // Older agent hosts infer a wheel. A click must still be local.
        let mut stage = Stage::new(Wheel::Codex);
        assert_eq!(click(&mut stage, &LOOK, point), "");
        stage.screen.pointer = true;
        let away = Look { away: true, ..LOOK };
        for view in [&LOOK, &away] {
            assert_eq!(click(&mut stage, view, point), "\x1b[<0;7;4M\x1b[<0;7;4m");
        }
        for view in [
            Look { back: 4, ..LOOK },
            Look {
                writable: false,
                ..LOOK
            },
            Look {
                quiet: true,
                ..LOOK
            },
        ] {
            assert_eq!(click(&mut stage, &view, point), "");
        }
        assert_eq!(click(&mut stage, &LOOK, pos2(445., 50.)), "");
        stage.frame(&LOOK, vec![Event::PointerMoved(point), button(point, true)]);
        stage.screen.pointer = false;
        assert!(
            stage
                .frame(&LOOK, vec![button(point, false)])
                .turns
                .is_empty()
        );
    }

    #[test]
    fn a_small_pointer_drift_keeps_the_pressed_cell() {
        for away in [false, true] {
            let look = Look { away, ..LOOK };
            let mut stage = Stage::new(Wheel::Codex);
            stage.screen.pointer = true;
            // The boundary between columns 6 and 7 is at x=48, the one
            // between rows 3 and 4 at y=45.
            let start = pos2(47.5, 44.5);
            let end = pos2(48.5, 45.5);
            for buffered in [false, true] {
                stage.frame(&look, vec![Event::PointerMoved(start)]);
                let mut events = vec![button(start, true)];
                if !buffered {
                    let down = stage.frame(&look, std::mem::take(&mut events));
                    assert!(down.turns.is_empty());
                }
                events.extend([Event::PointerMoved(end), button(end, false)]);
                let up = stage.frame(&look, events);
                assert_eq!(up.turns, "\x1b[<0;6;3M\x1b[<0;6;3m");
                assert!(stage.screen.selection.is_empty());
            }
        }
    }

    #[test]
    fn a_trackpad_wheel_event_that_does_nothing_keeps_the_click() {
        let at = pos2(50., 50.);
        let mut stage = Stage::new(Wheel::Mouse);
        stage.screen.pointer = true;
        for delta in [Vec2::ZERO, vec2(1., 0.), vec2(0., 45.)] {
            stage.frame(&LOOK, vec![button(at, true)]);
            let event = Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta,
                modifiers: Modifiers::NONE,
            };
            let wheel = stage.frame(&LOOK, vec![event]);
            let up = stage.frame(&LOOK, vec![button(at, false)]);
            if delta.y == 0. {
                assert!(wheel.turns.is_empty());
                assert_eq!(up.turns, "\x1b[<0;7;4M\x1b[<0;7;4m");
            } else {
                assert!(!wheel.turns.is_empty());
                assert!(up.turns.is_empty());
            }
        }
    }

    #[test]
    fn unused_space_inside_a_pane_accepts_focus_without_a_program_click() {
        for follows in [false, true] {
            let look = Look { follows, ..LOOK };
            let mut stage = Stage::new(Wheel::Mouse);
            stage.screen.pointer = true;
            for at in [pos2(300., 50.), pos2(50., 120.)] {
                let grid = stage.frame(&look, vec![Event::PointerMoved(at)]);
                assert!(grid.room.contains(at));
                grid.response.surrender_focus();
                let down = stage.frame(&look, vec![button(at, true)]);
                let up = stage.frame(&look, vec![button(at, false)]);
                assert!(down.turns.is_empty() && up.turns.is_empty());
                let typed = stage.frame(&look, vec![Event::Text("k".into())]);
                assert_eq!(typed.words, "k", "click at {at:?}, follows={follows}");
            }
        }
    }

    #[test]
    fn two_desktops_keep_their_own_letters_and_can_read_the_whole_shared_grid() {
        let mut mac = Stage::new(Wheel::Mouse);
        let mut pc = Stage::new(Wheel::Mouse);
        mac.window = vec2(1800., 980.);
        pc.window = vec2(520., 340.);
        let mut frame = mac.screen.frame.take().unwrap();
        frame.rows = vec![vec![frame.rows[0][0].clone(); 205]; 52];
        frame.cursor = Some((204, 51));
        for (stage, away) in [(&mut mac, false), (&mut pc, true)] {
            stage.shows(frame.clone());
            let look = Look { away, ..LOOK };
            let letters = stage.letters();
            let zoom = stage.ctx.zoom_factor();
            stage.frame(&look, vec![]);
            // The old fitter shrank the letters only after the host had
            // kept the other desktop's size for two seconds.
            stage.time += 3.;
            let shown = stage.frame(&look, vec![]);
            let grid = shown.response.rect;
            let cell = vec2(8., 15.);
            assert_eq!(stage.letters(), letters);
            assert_eq!(stage.ctx.zoom_factor(), zoom);
            if !away {
                assert_eq!(grid.size(), vec2(205., 52.) * cell);
                let cursor = grid.max - cell * 0.5;
                assert!(shown.response.interact_rect.contains(cursor));
                assert_eq!(
                    pointer::hit(&frame, shown.room, grid, cell, cursor)
                        .unwrap()
                        .0,
                    (204, 51)
                );
            } else {
                // The narrower desktop reflows lines to its own column width
                // with no horizontal scrollbar.
                assert_eq!(stage.screen.viewport.right, 0);
                assert!(grid.width() <= shown.room.width() + cell.x);
                assert!(stage.screen.viewport.bottom > 0);
                assert!(stage.screen.displayed.is_some());
            }
        }
        assert_eq!((mac.screen.viewport.left, mac.screen.viewport.top), (0, 0));
        assert_eq!(pc.screen.viewport.left, 0);
        assert!(pc.screen.viewport.top > 0);
        let bottom = pc.screen.viewport.bottom;
        let page = pc.frame(&LOOK, vec![key(egui::Key::PageUp, Modifiers::SHIFT)]);
        assert!(pc.screen.viewport.top < bottom);
        assert!(pc.screen.scrolled_away());
        assert_eq!(page.scroll, 0);
        assert!(page.words.is_empty() && page.turns.is_empty());
        // A cursor update or redraw must NOT snap a scrolled-back viewport down.
        let scrolled_top = pc.screen.viewport.top;
        frame.cursor = Some((203, 50));
        pc.shows(frame.clone());
        pc.frame(&LOOK, vec![]);
        assert_eq!(pc.screen.viewport.top, scrolled_top);
        assert!(pc.screen.scrolled_away());
        // Jump to latest returns cleanly to the bottom.
        pc.screen.jump_to_latest();
        let at_bottom = pc.frame(&LOOK, vec![]);
        assert!(!pc.screen.scrolled_away());
        assert_eq!(pc.screen.viewport.top, pc.screen.viewport.bottom);
        let cell = vec2(8., 15.);
        assert!(
            at_bottom
                .response
                .interact_rect
                .contains(at_bottom.response.rect.max - cell * 0.5)
        );
        // Reflowed clicks map back to the exact original PTY coordinate.
        let mut click_frame = pc.screen.frame.clone().unwrap();
        click_frame.rows = vec![vec![click_frame.rows[0][0].clone(); 205]; 52];
        for (i, ch) in "ABCDEFGHIJ".chars().enumerate() {
            click_frame.rows[51][i].text = ch.into();
        }
        click_frame.rows[51][195].text = "Z".into();
        click_frame.cursor = Some((195, 51));
        pc.shows(click_frame);
        let pc_look = Look {
            away: true,
            writable: true,
            ..LOOK
        };
        pc.screen.pointer = true;
        pc.screen.jump_to_latest();
        pc.frame(&pc_look, vec![]);
        let cell = vec2(8., 15.);
        let reflow = canvas::Reflow::fit(pc.screen.frame.as_ref().unwrap(), pc.screen.displayed.as_ref().unwrap().0);
        let (rx, ry) = reflow.cell_of(195, 51).unwrap();
        let shown = pc.frame(&pc_look, vec![]).response;
        let at = shown.rect.min + vec2(f32::from(rx) + 0.5, f32::from(ry) + 0.5) * cell;
        pc.frame(&pc_look, vec![Event::PointerMoved(at), button(at, true)]);
        let up = pc.frame(&pc_look, vec![button(at, false)]);
        assert_eq!(up.turns, "\x1b[<0;196;52M\x1b[<0;196;52m");
        assert_eq!((mac.screen.viewport.left, mac.screen.viewport.top), (0, 0));
    }

    #[test]
    fn search_reaches_offscreen_columns_and_rows_without_typing_or_resizing() {
        let mut pc = Stage::new(Wheel::History);
        togle_native_terminal::theme::apply_desktop_style(&pc.ctx);
        let look = Look { away: true, ..LOOK };
        let mut frame = pc.screen.frame.take().unwrap();
        frame.rows = vec![vec![frame.rows[0][0].clone(); 121]; 39];
        for (i, ch) in "needle".chars().enumerate() {
            frame.rows[37][113 + i].text = ch.into();
        }
        pc.shows(frame);
        pc.rest();
        let before = pc.told.clone();
        assert_eq!((pc.screen.viewport.left, pc.screen.viewport.top), (0, 0));
        pc.screen.look_for_words(0);
        pc.frame(&look, vec![]);
        pc.frame(&look, vec![]);
        let typed = pc.frame(&look, vec![Event::Text("needle".into())]);
        assert!(typed.words.is_empty());
        for _ in 0..20 {
            pc.frame(&look, vec![]);
        }
        let shown = pc.frame(&look, vec![]);
        let cell = vec2(8., 15.);
        let cols = pc.screen.displayed.as_ref().unwrap().0;
        let reflow = canvas::Reflow::fit(pc.screen.frame.as_ref().unwrap(), cols);
        let (rx, ry) = reflow.cell_of(113, 37).unwrap();
        let at = shown.response.rect.min + vec2(f32::from(rx) + 0.5, f32::from(ry) + 0.5) * cell;
        assert!(shown.room.contains(at), "{at:?} not in {:?}", shown.room);
        assert_eq!(pc.screen.viewport.right, 0);
        assert_eq!(pc.told, before);
    }

    #[test]
    fn a_codex_card_keeps_the_editor_size_and_mouse_coordinates_of_every_visible_pixel() {
        let mut stage = Stage::new(Wheel::Mouse);
        stage.screen.pointer = true;
        let cell = vec2(8., 15.);
        let pad = vec2(23., 18.);
        stage.screen.pad = pad;
        // The scrollbar fits inside this pane's right padding.
        stage.window = vec2(89. * cell.x, 30. * cell.y + FOOT) + pad * 2.;
        let frame = stage.screen.frame.as_mut().unwrap();
        let one = frame.rows[0][0].clone();
        frame.rows = vec![vec![one; 89]; 30];
        frame.cursor = Some((2, 25));
        for _ in 0..12 {
            stage.frame(&LOOK, vec![]);
        }
        assert_eq!(stage.told.last(), Some(&(89, 30)));
        stage.told.clear();
        // A large card in a short window leaves eleven rows in view.
        stage.screen.question_height = 19. * cell.y;
        stage.window.y -= stage.screen.question_height;
        stage.time += 3.;
        stage.frame(&LOOK, vec![]);
        let visible = stage.frame(&LOOK, vec![]);
        assert_eq!(stage.told, [(89, 30)]);
        let grid = visible.response.rect;
        let room = visible.room;
        assert_eq!(room.min, egui::Pos2::ZERO + pad);
        assert_eq!(room.size(), cell * vec2(89., 11.));
        let pane = stage.screen.focused_pane.unwrap().0;
        let background = stage
            .ctx
            .read_response(pane.with("terminal-background"))
            .unwrap();
        assert_eq!(
            background.interact_rect,
            Rect::from_min_size(Pos2::ZERO, stage.window - vec2(0., FOOT))
        );
        let frame = stage.screen.frame.as_ref().unwrap();
        for y in 0..165 {
            for x in 0..712 {
                let at = room.min + vec2(x as f32 + 0.5, y as f32 + 0.5);
                assert!(visible.response.interact_rect.contains(at), "{at:?}");
                let (target, rect) = pointer::hit(frame, room, grid, cell, at).unwrap();
                assert!(rect.contains(at));
                assert_eq!(target, (x / 8, y / 15 + 19));
            }
        }
        assert!(pointer::hit(frame, room, grid, cell, room.min - vec2(0., 1.)).is_none());
        for (x, y) in [(0, 0), (33, 6), (44, 7), (88, 10)] {
            let at = room.min + vec2(x as f32 + 0.5, y as f32 + 0.5) * cell;
            stage.frame(&LOOK, vec![Event::PointerMoved(at), button(at, true)]);
            let up = stage.frame(&LOOK, vec![button(at, false)]);
            assert_eq!(up.turns, Wheel::Mouse.click((x, y + 19)).unwrap());
        }
    }

    #[test]
    fn an_empty_scrollbar_gutter_also_accepts_focus() {
        let mut stage = Stage::new(Wheel::Mouse);
        stage.screen.pointer = true;
        let at = pos2(stage.window.x - 1., 95.);
        let grid = stage.frame(&LOOK, vec![Event::PointerMoved(at)]);
        grid.response.surrender_focus();
        stage.frame(&LOOK, vec![button(at, true)]);
        let up = stage.frame(&LOOK, vec![button(at, false)]);
        assert!(up.turns.is_empty());
        let typed = stage.frame(&LOOK, vec![Event::Text("k".into())]);
        assert_eq!(typed.words, "k");
    }

    #[test]
    fn a_click_cannot_cross_a_resize_or_start_in_padding() {
        let mut stage = Stage::new(Wheel::Mouse);
        stage.screen.pointer = true;
        let look = Look {
            follows: false,
            ..LOOK
        };
        let at = pos2(42., 20.);
        stage.frame(&look, vec![Event::PointerMoved(at)]);
        stage.frame(&look, vec![button(at, true)]);
        stage.window.x = 130.;
        let up = stage.frame(&look, vec![button(at, false)]);
        assert!(up.turns.is_empty(), "resized: {:?}", up.turns);

        stage.window.x = 500.;
        // The grid is 160 points wide. A short press in the padding
        // finishing just inside the grid is still a local gesture.
        let empty = pos2(161., 20.);
        let last = pos2(159., 20.);
        stage.frame(&look, vec![Event::PointerMoved(empty)]);
        stage.frame(&look, vec![button(empty, true)]);
        let up = stage.frame(&look, vec![Event::PointerMoved(last), button(last, false)]);
        assert!(up.turns.is_empty(), "padding: {:?}", up.turns);
        let up = stage.frame(&look, vec![button(last, true), button(last, false)]);
        assert_eq!(up.turns, "\x1b[<0;20;2M\x1b[<0;20;2m");
        stage.frame(&look, vec![button(last, true)]);
        let up = stage.frame(
            &look,
            vec![Event::PointerMoved(empty), button(empty, false)],
        );
        assert!(up.turns.is_empty(), "released in padding: {:?}", up.turns);
    }

    #[test]
    fn clicking_the_program_after_selection_restores_terminal_input() {
        let mut stage = Stage::new(Wheel::Mouse);
        stage.screen.pointer = true;
        let select = key(egui::Key::A, Modifiers::CTRL | Modifiers::SHIFT);
        let keys = stage.frame(&LOOK, vec![select]);
        assert!(keys.words.is_empty() && !stage.screen.selection.is_empty());
        let at = pos2(50., 50.);
        stage.frame(&LOOK, vec![button(at, true)]);
        let up = stage.frame(&LOOK, vec![button(at, false)]);
        assert!(!up.turns.is_empty());
        assert!(stage.screen.selection.is_empty());
        assert!(
            stage
                .ctx
                .data(|d| d.get_temp::<eframe::RawControlKeys>(up.response.id))
                .is_some()
        );
    }

    #[test]
    fn split_panes_only_deliver_to_the_cell_that_was_pressed() {
        for away in [false, true] {
            check_split_input(away);
        }
    }

    fn check_split_input(away: bool) {
        let ctx = egui::Context::default();
        let mut panes = [screen(true), screen(true)];
        let mut copies = Vec::new();
        for pane in &mut panes {
            pane.view.wheel = Wheel::Mouse;
            pane.pointer = true;
        }
        let mut draw = |events, initial| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500., 300.))),
                events,
                ..Default::default()
            };
            let mut sent = [String::new(), String::new()];
            let output = ctx.run(input, |ctx| {
                let page = egui::CentralPanel::default().frame(egui::Frame::NONE);
                page.show(ctx, |ui| {
                    let quiet = away
                        && ui.input(|i| {
                            i.pointer.press_origin().is_some() && i.pointer.any_pressed()
                        });
                    let mut keys_taken = false;
                    for (id, pane) in panes.iter_mut().enumerate() {
                        let origin = pos2(250. * id as f32, 0.);
                        let bounds = Rect::from_min_size(origin, vec2(250., 300.));
                        let mut child = ui.new_child(UiBuilder::new().id(id).max_rect(bounds));
                        child.set_clip_rect(bounds);
                        let look = Look {
                            focus: initial && id == 0,
                            quiet,
                            keys_taken,
                            away,
                            ..LOOK
                        };
                        let got = pane.show(&mut child, &look);
                        if got.response.clicked() {
                            got.response.request_focus();
                        }
                        keys_taken |= away && !look.focus && got.response.has_focus();
                        sent[id] = got.words + &got.turns;
                    }
                });
            });
            for command in output.platform_output.commands {
                if let egui::OutputCommand::CopyText(text) = command {
                    copies.push(text);
                }
            }
            sent
        };
        draw(vec![], true);
        for (pane, x) in [(1, 270.), (0, 20.)] {
            let at = pos2(x, 36.);
            draw(vec![Event::PointerMoved(at)], false);
            let wheel = Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0., 1.),
                modifiers: Modifiers::NONE,
            };
            let over = draw(vec![wheel, Event::Text("w".into())], false);
            assert!(
                over[pane].starts_with("\x1b[<64;"),
                "hovered {pane}: {over:?}"
            );
            assert_eq!(over[1 - pane], "w");
            let down = draw(vec![button(at, true)], false);
            assert_eq!(down, ["", ""]);
            let up = draw(vec![button(at, false)], false);
            assert_eq!(up[pane], "\x1b[<0;3;3M\x1b[<0;3;3m");
            assert!(up[1 - pane].is_empty());
            let typed = draw(vec![Event::Text("k".into())], false);
            assert_eq!(typed[pane], "k");
            assert!(typed[1 - pane].is_empty());
        }
        // The first pane renders with the previous focus. Copying a selection
        // in the second one must never send an interrupt to either process.
        let from = pos2(270., 36.);
        let end = pos2(302., 36.);
        for buffered in [false, true] {
            draw(vec![], true);
            draw(vec![Event::PointerMoved(from)], false);
            let mut events = vec![button(from, true)];
            if !buffered {
                assert_eq!(draw(std::mem::take(&mut events), false), ["", ""]);
            }
            events.push(Event::PointerMoved(end));
            if buffered {
                events.push(button(end, false));
            }
            events.push(key(egui::Key::C, Modifiers::CTRL | Modifiers::COMMAND));
            assert_eq!(
                draw(events, false),
                ["", ""],
                "away={away}, buffered={buffered}"
            );
            if !buffered {
                assert_eq!(draw(vec![button(end, false)], false), ["", ""]);
            }
            assert_eq!(draw(vec![Event::Text("k".into())], false), ["", "k"]);
        }
        assert_eq!(copies, ["xxxxx", "xxxxx"]);
    }

    #[test]
    fn double_click_and_copy_in_one_frame_copies_the_word() {
        let mut stage = Stage::new(Wheel::History);
        let at = pos2(50., 50.);
        stage.frame(&LOOK, vec![button(at, true), button(at, false)]);
        let result = stage.frame(
            &LOOK,
            vec![
                button(at, true),
                button(at, false),
                key(egui::Key::C, Modifiers::CTRL | Modifiers::COMMAND),
            ],
        );
        assert!(result.words.is_empty() && result.turns.is_empty());
        assert_eq!(stage.copied, ["xxxxxxxxxxxxxxxxxxxx"]);
    }

    #[test]
    fn mouse_drags_copy_locally_even_when_a_cli_takes_clicks() {
        let from = pos2(50., 50.);
        let to = pos2(82., 50.);
        for wheel in [
            Wheel::History,
            Wheel::Mouse,
            Wheel::MouseBytes,
            Wheel::Codex,
            Wheel::Claude,
        ] {
            for away in [false, true] {
                let look = Look { away, ..LOOK };
                for frames in [3, 2, 1] {
                    let mut stage = Stage::new(wheel);
                    stage.screen.pointer = true;
                    let mut events = vec![button(from, true)];
                    if frames > 1 {
                        let press = stage.frame(&look, std::mem::take(&mut events));
                        assert!(press.turns.is_empty() && press.words.is_empty());
                    }
                    events.push(Event::PointerMoved(to));
                    if frames == 3 {
                        let moved = stage.frame(&look, std::mem::take(&mut events));
                        assert!(moved.turns.is_empty() && moved.words.is_empty());
                        assert!(
                            !stage.screen.selection.is_empty(),
                            "no live marking in {wheel:?}"
                        );
                    }
                    events.push(button(to, false));
                    let up = stage.frame(&look, events);
                    assert!(up.turns.is_empty() && up.words.is_empty());
                    let copied = stage.frame(&look, vec![Event::Copy]);
                    assert!(copied.turns.is_empty() && copied.words.is_empty());
                    assert_eq!(
                        stage.copied,
                        ["xxxxx"],
                        "{wheel:?} away={away} frames={frames}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_drag_over_a_link_and_immediate_ctrl_c_never_reach_the_program() {
        let mut stage = Stage::new(Wheel::Mouse);
        stage.screen.pointer = true;
        stage
            .screen
            .view
            .marks
            .links
            .push(togle_session::TerminalLink {
                row: 3,
                from: 0,
                to: 20,
                url: "https://example.test/docs".into(),
            });
        let at = pos2(50., 50.);
        let end = pos2(18., 50.);
        let copy = key(egui::Key::C, Modifiers::CTRL | Modifiers::COMMAND);
        let up = stage.frame(
            &LOOK,
            vec![
                button(at, true),
                Event::PointerMoved(end),
                button(end, false),
                copy.clone(),
            ],
        );
        assert!(stage.opened.is_empty());
        assert!(up.turns.is_empty() && up.words.is_empty());
        assert_eq!(stage.copied, ["xxxxx"]);
        // After deselection the same key must still interrupt the program.
        stage.frame(&LOOK, vec![button(at, true), button(at, false)]);
        assert_eq!(stage.frame(&LOOK, vec![copy]).words, "\x03");
    }

    #[test]
    fn shift_drag_selects_text_even_if_the_program_owns_clicks() {
        let mut stage = Stage::new(Wheel::Mouse);
        stage.screen.pointer = true;
        let at = pos2(50., 50.);
        let mut down = button(at, true);
        if let Event::PointerButton { modifiers, .. } = &mut down {
            *modifiers = Modifiers::SHIFT;
        }
        stage.frame(&LOOK, vec![down]);
        let end = at + vec2(30., 0.);
        stage.frame(&LOOK, vec![Event::PointerMoved(end)]);
        let moved = stage.frame(&LOOK, vec![button(end, false)]);
        assert!(moved.words.is_empty() && moved.turns.is_empty());
        assert!(!stage.screen.selection.is_empty());
    }

    #[test]
    fn a_touchscreen_swipe_reads_saved_rows_without_marking_or_clicking() {
        let mut stage = Stage::new(Wheel::History);
        let look = Look {
            above: Some(300),
            ..LOOK
        };
        let touch = |phase, pos| Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(1),
            phase,
            pos,
            force: None,
        };
        let at = pos2(50., 18.);
        stage.frame(
            &look,
            vec![
                Event::PointerMoved(at),
                touch(egui::TouchPhase::Start, at),
                button(at, true),
            ],
        );
        let mut rows = 0;
        for i in 1..=4 {
            let p = at + vec2(0., i as f32 * 12.);
            let shown = stage.frame(
                &look,
                vec![touch(egui::TouchPhase::Move, p), Event::PointerMoved(p)],
            );
            assert!(shown.words.is_empty() && shown.turns.is_empty());
            rows += shown.scroll;
        }
        let p = at + vec2(0., 48.);
        stage.frame(
            &look,
            vec![
                touch(egui::TouchPhase::End, p),
                button(p, false),
                Event::PointerGone,
            ],
        );
        assert!(rows >= 2);
        assert!(stage.screen.selection.is_empty());
        stage.screen.view.wheel = Wheel::Arrows;
        let next = stage.frame(&look, vec![]);
        assert!(next.turns.is_empty() && next.words.is_empty());
        assert_eq!(next.scroll, 0);
    }

    #[test]
    fn paging_shortcuts_read_history_and_do_not_reach_the_application() {
        let mut stage = Stage::new(Wheel::Mouse);
        let jump = Modifiers::CTRL | Modifiers::SHIFT;
        let view = Look {
            above: Some(100),
            back: 6,
            writable: false,
            ..LOOK
        };
        for (k, mods, want) in [
            (egui::Key::PageUp, Modifiers::SHIFT, 4),
            (egui::Key::PageDown, Modifiers::SHIFT, -4),
            (egui::Key::Home, jump, 94),
            (egui::Key::End, jump, -6),
        ] {
            for writable in [true, false] {
                let out = stage.frame(&Look { writable, ..view }, vec![key(k, mods)]);
                assert_eq!(out.scroll, want);
                assert!(out.words.is_empty() && out.turns.is_empty());
            }
        }
        let out = stage.frame(&LOOK, vec![key(egui::Key::PageUp, Modifiers::NONE)]);
        assert_eq!((out.scroll, out.words.as_str()), (0, "\x1b[5~"));
    }

    #[test]
    fn a_touchpad_moves_a_terminal_by_small_steps() {
        let look = Look {
            above: Some(100),
            ..LOOK
        };
        let slide = |stage: &mut Stage, up: f32| {
            let event = Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., up),
                modifiers: Modifiers::NONE,
            };
            stage.frame(&look, vec![event]).scroll
        };
        let mut stage = Stage::new(Wheel::History);
        let rows: Vec<_> = (0..8).map(|_| slide(&mut stage, 4.)).collect();
        assert_eq!(rows, [0, 0, 0, 1, 0, 0, 0, 1]);
        assert_eq!(slide(&mut stage, 60.), 4);
        // The letters are larger, so a row takes more.
        let mut stage = Stage::new(Wheel::History);
        TerminalLook::read("togle app 24").set(&stage.ctx);
        assert_eq!(slide(&mut stage, 60.), 2);
    }

    #[test]
    fn a_scrollbar_too_short_to_drag_cannot_jump_to_the_first_line() {
        let mut stage = Stage::new(Wheel::History);
        stage.window.y = 24.;
        let look = Look {
            above: Some(700),
            back: 45,
            ..LOOK
        };
        let point = pos2(stage.window.x - 5., 12.);
        stage.frame(&look, vec![Event::PointerMoved(point)]);
        assert_eq!(stage.frame(&look, vec![button(point, true)]).scroll, 0);
    }

    #[test]
    fn someone_can_drag_the_handle_through_the_lines() {
        let mut stage = Stage::new(Wheel::Mouse);
        let look = |back| Look {
            above: Some(95),
            back,
            ..LOOK
        };
        // Five rows of a hundred leave a handle of the least height, at the
        // end of a track that is 261 high.
        let at = |y| pos2(496., y);
        stage.frame(&look(0), vec![Event::PointerMoved(at(260.))]);
        let pressed = stage.frame(&look(0), vec![button(at(260.), true)]);
        assert_eq!(pressed.scroll, 0);
        let half = stage.frame(&look(0), vec![Event::PointerMoved(at(260. - 116.5))]);
        assert_eq!(half.scroll, 48);
        // The pane looks back now, and the handle stays under the pointer.
        assert_eq!(stage.frame(&look(48), vec![]).scroll, 0);
        let top = stage.frame(&look(48), vec![Event::PointerMoved(at(-40.))]);
        assert_eq!(top.scroll, 47);
        let after = stage.frame(&look(95), vec![button(at(-40.), false)]);
        assert_eq!((after.scroll, after.turns.as_str()), (0, ""));

        // A press beside the handle brings it there. The keys still go to the
        // program afterwards.
        stage.frame(&look(95), vec![Event::PointerMoved(at(130.5))]);
        let there = stage.frame(&look(95), vec![button(at(130.5), true)]);
        assert_eq!(there.scroll, -47);
        stage.frame(&look(48), vec![button(at(130.5), false)]);
        let typed = stage.frame(&look(48), vec![Event::Text("a".into())]);
        assert_eq!(typed.words, "a");
        // Without lines above there is nothing to drag.
        stage.frame(&LOOK, vec![]);
        let none = stage.frame(&LOOK, vec![button(at(20.), true)]);
        assert_eq!(none.scroll, 0);
    }

    #[test]
    fn ctrl_changes_the_letters_and_the_program_gets_one_size() {
        let mut stage = Stage::new(Wheel::Mouse);
        let first = stage.told.clone();
        assert_eq!(first.len(), 1);
        for step in 1..=5 {
            assert_eq!(
                stage.turn(&LOOK, 1., Modifiers::COMMAND),
                (0, String::new())
            );
            assert_eq!(stage.letters(), 13. + step as f32);
        }
        assert_eq!(stage.told, first);
        stage.rest();
        assert_eq!(stage.told.len(), 2, "{:?}", stage.told);
        assert!(stage.told[1].0 < first[0].0 && stage.told[1].1 < first[0].1);

        // Someone drags the edge of the pane.
        stage.told.clear();
        stage.frame(&LOOK, vec![button(pos2(50., 50.), true)]);
        stage.told.clear();
        for step in 1..30 {
            stage.window.x = 500. + step as f32 * 7.;
            stage.frame(&LOOK, vec![]);
        }
        assert_eq!(stage.told, []);
        stage.frame(&LOOK, vec![button(pos2(50., 50.), false)]);
        stage.rest();
        assert_eq!(stage.told.len(), 1, "{:?}", stage.told);
    }

    #[test]
    fn ctrl_with_plus_and_minus_is_for_the_terminal_with_the_keyboard() {
        use egui::Key::{Minus, Num0, Plus};
        let (ctrl, shift) = (Modifiers::COMMAND, Modifiers::SHIFT);
        let mut stage = Stage::new(Wheel::History);
        for (pressed, modifiers, size) in [
            (Plus, ctrl, 14.),
            (Plus, ctrl | shift, 15.),
            (Minus, ctrl, 14.),
            (Minus, ctrl | shift, 14.),
            (Num0, ctrl, 13.),
        ] {
            let touched = stage.frame(&LOOK, vec![key(pressed, modifiers)]);
            assert_eq!(touched.words, "", "{pressed:?}");
            assert_eq!(stage.letters(), size, "{pressed:?} {modifiers:?}");
        }
        assert_eq!(TerminalLook::of(&stage.ctx).size, None);
        stage.frame(&LOOK, vec![]);
        assert_eq!(stage.ctx.zoom_factor(), 1.);

        // Someone types in another box, so the keys are for the whole app.
        let other = Id::new("another box");
        stage.ctx.memory_mut(|memory| memory.request_focus(other));
        stage.frame(&LOOK, vec![key(Plus, ctrl)]);
        stage.frame(&LOOK, vec![]);
        assert_eq!(stage.letters(), 13.);
        assert!(stage.ctx.zoom_factor() > 1.);
    }

    #[test]
    fn a_pane_has_one_background_from_edge_to_edge() {
        let mut stage = Stage::new(Wheel::History);
        let pane = Rect::from_min_size(Pos2::ZERO, stage.window);
        for look in [
            "togle light",
            "togle dark",
            "solarized light",
            "gruvbox dark",
        ] {
            let look = TerminalLook::read(look);
            look.set(&stage.ctx);
            stage.frame(&LOOK, vec![]);
            let ground = look.palette(&stage.ctx.style().visuals).background;
            let mut large = stage.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(part) if part.rect.width() > 200. => Some(part),
                _ => None,
            });
            assert!(large.clone().any(|part| part.rect.contains_rect(pane)));
            let other = large.find(|part| part.fill != ground && part.fill.a() > 0);
            assert!(other.is_none(), "{look:?}: {other:?}");
        }
    }

    fn picture() -> &'static str {
        if cfg!(windows) {
            "C:\\Togle data\\pictures\\show-2026-12-23T04-05-06-789Z.png"
        } else {
            "/togle data/pictures/show-2026-12-23T04-05-06-789Z.png"
        }
    }

    #[test]
    fn keys_and_pasted_lines_keep_their_order() {
        let events = [
            Event::Text("a".into()),
            Event::Paste("one\r\ntwo".into()),
            Event::Text("b".into()),
        ];
        let whole = typed(&mut screen(true), &LOOK, &events);
        assert_eq!(whole.words, "a\x1b[200~one\rtwo\x1b[201~b");
        let plain = typed(&mut screen(false), &LOOK, &events);
        assert_eq!((plain.words.as_str(), plain.files), ("aone twob", None));
        let locked = Look {
            writable: false,
            ..LOOK
        };
        assert_eq!(typed(&mut screen(true), &locked, &events).words, "");
        let quiet = Look {
            quiet: true,
            ..LOOK
        };
        assert_eq!(typed(&mut screen(true), &quiet, &events).words, "");
    }

    #[test]
    fn keys_after_a_paste_wait_for_its_words_or_files() {
        let text = |words: &str| Event::Text(words.into());
        let enter = || key(Key::Enter, Modifiers::NONE);
        let words = |stage: &mut Stage, look: &Look<'_>, events: Vec<Event>| {
            stage.frame(look, events).words
        };
        // Only the clipboard knows what this paste holds.
        let pastes = |then: Vec<Event>| {
            let mut stage = Stage::new(Wheel::History);
            let mut touched = stage.frame(&LOOK, vec![]);
            let events = [vec![text("a"), Event::Paste(String::new())], then].concat();
            let now = stage.time;
            let asks = stage.screen.typed(&events, false, now, &LOOK, &mut touched);
            let (send, read) = std::sync::mpsc::sync_channel(1);
            stage.screen.clip = asks.then_some(read);
            (stage, touched.words, send)
        };
        let clip = |clip| anyhow::Ok(clip);

        let (mut stage, first, send) = pastes(vec![text("b")]);
        assert_eq!(first, "a");
        assert_eq!(words(&mut stage, &LOOK, vec![text("c")]), "");
        send.send(clip(Clip::Words("one".into()))).unwrap();
        let got = [vec![text("d")], vec![], vec![text("e")]]
            .map(|events| words(&mut stage, &LOOK, events));
        assert_eq!(got.concat(), "\x1b[200~one\x1b[201~bcde");
        // An Enter from now goes to a prompt that someone sees.
        assert_eq!(words(&mut stage, &LOOK, vec![enter()]), "\r");

        let (mut stage, _, send) = pastes(vec![text("b")]);
        send.send(clip(Clip::Files(vec!["a.png".into()]))).unwrap();
        let touched = stage.frame(&LOOK, vec![]);
        assert!(touched.files.is_some() && touched.words.is_empty());
        // The other computer gets the files first.
        let uploads = Look {
            uploads: true,
            ..LOOK
        };
        assert_eq!(words(&mut stage, &uploads, vec![text("c")]), "");
        assert_eq!(words(&mut stage, &LOOK, vec![text("d")]), "bcd");

        // Nothing was in the clipboard.
        let (mut stage, _, send) = pastes(vec![text("b")]);
        drop(send);
        stage.frame(&LOOK, vec![]);
        assert_eq!(words(&mut stage, &LOOK, vec![]), "b");
        // The Enter behind it did nothing, and the terminal says so. The key of
        // the paste comes up in between.
        let (mut stage, _, send) = pastes(vec![]);
        let up = Event::Key {
            key: Key::V,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::CTRL,
        };
        assert_eq!(words(&mut stage, &LOOK, vec![up, enter()]), "");
        send.send(clip(Clip::Empty)).unwrap();
        for _ in 0..2 {
            assert_eq!(words(&mut stage, &LOOK, vec![]), "");
        }
        let note = stage.screen.note.as_ref().expect("the note");
        assert_eq!(note.title, "The terminal was not ready for your Enter.");
        assert_eq!(words(&mut stage, &LOOK, vec![enter()]), "\r");
        assert!(stage.screen.note.is_none());
    }

    /// The keys that come while files are on their way to another computer.
    fn behind_a_paste(waits: &[Vec<Event>]) -> Stage {
        let uploads = Look {
            uploads: true,
            ..LOOK
        };
        let mut stage = Stage::new(Wheel::History);
        for events in waits {
            assert_eq!(stage.frame(&uploads, events.clone()).words, "");
        }
        stage
    }

    fn says(words: &str) -> Frame {
        let mut frame = screen(true).frame.unwrap();
        let blank = togle_native_terminal::Cell {
            text: String::new(),
            ..frame.rows[0][0].clone()
        };
        frame.rows = vec![vec![blank.clone(); 40]; 5];
        for (cell, letter) in frame.rows[1].iter_mut().zip(words.chars()) {
            cell.text = letter.into();
        }
        frame.cursor = Some((words.chars().count() as u16, 1));
        frame
    }

    #[test]
    fn an_enter_behind_a_paste_is_never_sent() {
        let text = |words: &str| Event::Text(words.into());
        let enter = || key(Key::Enter, Modifiers::NONE);
        let title = |stage: &Stage| stage.screen.note.as_ref().map(|note| note.title.clone());
        for waits in [
            vec![vec![enter()]],
            vec![vec![text("hi")], vec![enter()]],
            vec![vec![text("hi"), enter()]],
        ] {
            let expected = if waits.concat().len() > 1 { "hi" } else { "" };
            let mut stage = behind_a_paste(&waits);
            assert_eq!(title(&stage), None);
            assert_eq!(stage.frame(&LOOK, vec![]).words, expected);
            let said = title(&stage).unwrap();
            assert_eq!(said, "Your words are at the prompt.");
            // This begins another line of the message.
            let next = key(Key::Enter, Modifiers::SHIFT);
            assert_eq!(stage.frame(&LOOK, vec![next]).words, "\x1b\r");
            assert_eq!(title(&stage), Some(said));
            // The note must not ask for one more, which could be an answer.
            assert_eq!(stage.frame(&LOOK, vec![enter()]).words, "\r");
            assert_eq!(title(&stage), None);
        }
        // Without the Enter, the second line would join the first.
        let mut stage = behind_a_paste(&[vec![text("cd a"), enter()], vec![text("rm")]]);
        assert_eq!(stage.screen.rest.why(), Some(SECOND));
        for events in [vec![text(" b")], vec![enter()]] {
            assert_eq!(stage.frame(&LOOK, events).words, "");
        }
        assert_eq!(stage.frame(&LOOK, vec![text("ls")]).words, "ls");
        // An arrow changes the line. These two keys only go behind it.
        let press = |which| vec![key(which, Modifiers::NONE)];
        let stage = behind_a_paste(&[vec![text("hi"), enter()], press(Key::ArrowUp)]);
        assert_eq!(stage.screen.rest.why(), Some(SECOND));
        let keys = [Key::PageUp, Key::Escape].map(press);
        let mut stage = behind_a_paste(&[vec![text("hi"), enter()], keys.concat()]);
        assert_eq!(stage.screen.rest.why(), None);
        assert_eq!(stage.frame(&LOOK, vec![]).words, "hi\x1b[5~\x1b");
        // This one chooses a word. The next one ends the line.
        let word = || Event::Ime(ImeEvent::Commit("한".into()));
        let stage = behind_a_paste(&[vec![word(), enter()]]);
        assert!(!stage.screen.ended);
        let stage = behind_a_paste(&[vec![word()], vec![enter()]]);
        assert!(stage.screen.ended);
    }

    #[test]
    fn keys_behind_a_paste_never_answer_a_question() {
        let text = |words: &str| Event::Text(words.into());
        let mut stage = behind_a_paste(&[vec![text("y")]]);
        let view = stage.screen.view.clone();
        stage.screen.set(says("Overwrite the file (y/n)? "), view);
        assert_eq!(stage.frame(&LOOK, vec![]).words, "");
        assert_eq!(stage.screen.rest.why(), Some(ASKS));
        // The rest of the line is no answer either.
        assert_eq!(stage.frame(&LOOK, vec![text("es")]).words, "");
        for pressed in [true, false] {
            stage.frame(&LOOK, vec![button(pos2(50., 150.), pressed)]);
        }
        assert_eq!(stage.frame(&LOOK, vec![text("n")]).words, "n");
    }

    #[test]
    fn keys_behind_a_paste_wait_only_so_long_and_for_the_newest_lines() {
        let text = |words: &str| Event::Text(words.into());
        let uploads = Look {
            uploads: true,
            ..LOOK
        };
        let mut stage = Stage::new(Wheel::History);
        let (send, read) = std::sync::mpsc::sync_channel(1);
        stage.screen.clip = Some(read);
        stage.frame(&LOOK, vec![text("hi")]);
        assert_eq!(stage.screen.rest.why(), None);
        stage.time += BEHIND;
        stage.frame(&LOOK, vec![]);
        assert_eq!(stage.screen.rest.why(), Some(SLOW));
        assert_eq!(stage.frame(&LOOK, vec![text("s")]).words, "");
        // The next line does not wait for that clipboard.
        let enter = key(Key::Enter, Modifiers::NONE);
        assert_eq!(stage.frame(&LOOK, vec![enter]).words, "");
        assert_eq!(stage.frame(&LOOK, vec![text("ls")]).words, "ls");
        // Its late answer goes nowhere.
        assert!(send.send(Ok(Clip::Words("late".into()))).is_err());
        assert_eq!(stage.frame(&LOOK, vec![]).words, "");

        // Large files can take longer to the other computer.
        let mut stage = behind_a_paste(&[vec![text("hi")]]);
        stage.time += BEHIND * 3.;
        assert_eq!(stage.frame(&uploads, vec![text("!")]).words, "");
        // The clipboard has its own time after that.
        let (send, read) = std::sync::mpsc::sync_channel(1);
        stage.screen.clip = Some(read);
        assert_eq!(stage.frame(&uploads, vec![]).words, "");
        send.send(Ok(Clip::Empty)).unwrap();
        stage.frame(&uploads, vec![]);
        assert_eq!(stage.frame(&LOOK, vec![]).words, "hi!");

        // Older lines don't show what the program asks.
        let mut stage = behind_a_paste(&[vec![text("hi")]]);
        let back = Look {
            back: 3,
            shown: 3,
            ..LOOK
        };
        let touched = stage.frame(&back, vec![]);
        assert_eq!((touched.words.as_str(), touched.scroll), ("", -3));
        assert_eq!(stage.frame(&LOOK, vec![]).words, "hi");
    }

    /// Draws the screen with its notes. Returns where the note about early
    /// words begins, where the notes end, and the end of the cursor's row.
    fn noted(stage: &mut Stage, early: Says) -> (Option<f32>, f32, f32) {
        let ctx = stage.ctx.clone();
        let mut end = None;
        stage.time += 0.02;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, stage.window)),
            time: Some(stage.time),
            focused: true,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            let page = egui::CentralPanel::default().frame(egui::Frame::NONE);
            page.show(ctx, |ui| {
                let pane = ui.available_rect_before_wrap();
                stage.screen.show(ui, &LOOK);
                stage.screen.hears(early);
                stage.screen.notes(ui, pane, None);
                end = stage.screen.cursor_end(ui);
            });
        });
        let early = stage.screen.early_note.map(|note| note.top());
        (early, stage.screen.free.unwrap().1, end.unwrap())
    }

    #[test]
    fn a_note_leaves_the_first_prompt_in_sight() {
        let mut stage = Stage::new(Wheel::History);
        theme::apply_desktop(&stage.ctx);
        let at = |stage: &mut Stage, row| {
            stage.screen.frame.as_mut().unwrap().cursor = Some((0, row));
        };
        let mut ends = Vec::new();
        for row in [0, FIRST_ROWS - 1, FIRST_ROWS] {
            at(&mut stage, row);
            // Without a note, nothing below it moves.
            stage.screen.note = None;
            assert_eq!(noted(&mut stage, Says::Nothing).1, 12.);
            let (top, _, end) = noted(&mut stage, Says::Waits(3));
            assert_eq!(top.unwrap() > end, row < FIRST_ROWS, "{row}");
            let (_, under, _) = noted(&mut stage, Says::Lost(SLOW));
            ends.push(under);
        }
        assert!(ends[0] < ends[1] && ends[2] < ends[0], "{ends:?}");
        // A low pane has no other place for it.
        stage.window.y = 100.;
        at(&mut stage, FIRST_ROWS - 1);
        assert_eq!(noted(&mut stage, Says::Waits(3)).0, Some(12.));
    }

    #[test]
    fn a_question_takes_the_place_of_a_note_that_asks_for_an_enter() {
        let mut stage = Stage::new(Wheel::History);
        theme::apply_desktop(&stage.ctx);
        for (says_it, stays) in [
            (Says::Stands, false),
            (Says::Again, false),
            (Says::Lost(SLOW), true),
        ] {
            let view = stage.screen.view.clone();
            stage.screen.set(says("$ "), view.clone());
            noted(&mut stage, says_it);
            assert!(stage.screen.note.is_some());
            stage.screen.set(says("Overwrite the file (y/n)? "), view);
            noted(&mut stage, Says::Nothing);
            assert_eq!(stage.screen.note.is_some(), stays, "{says_it:?}");
        }
    }

    /// A page can send a letter before it draws the terminal. Not one that
    /// belongs to a lost line.
    #[test]
    fn the_rest_of_a_lost_line_takes_no_shortcut() {
        let settled = |stage: &mut Stage| {
            let ctx = stage.ctx.clone();
            stage.time += 0.02;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, stage.window)),
                time: Some(stage.time),
                focused: true,
                ..Default::default()
            };
            let mut found = None;
            let _ = ctx.run(input, |ctx| {
                let page = egui::CentralPanel::default().frame(egui::Frame::NONE);
                page.show(ctx, |ui| {
                    found = stage.screen.settled_focus(ui);
                    stage.screen.show(ui, &LOOK);
                });
            });
            found.is_some()
        };
        let enter = |pressed| Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let mut stage = Stage::new(Wheel::History);
        stage.rest();
        assert!(settled(&mut stage));
        stage.screen.rest.begins(SLOW);
        assert!(!settled(&mut stage));
        // The Enter that ends the line is still down.
        stage.frame(&LOOK, vec![enter(true)]);
        assert_eq!(stage.screen.rest.why(), None);
        assert!(!settled(&mut stage));
        stage.frame(&LOOK, vec![enter(false)]);
        assert!(settled(&mut stage));
    }

    #[test]
    fn an_interrupt_does_not_wait_and_takes_back_what_does() {
        let text = |words: &str| Event::Text(words.into());
        let interrupt = key(Key::C, Modifiers::CTRL);
        let mut stage = Stage::new(Wheel::History);
        let (_send, read) = std::sync::mpsc::sync_channel(1);
        stage.screen.clip = Some(read);
        stage.frame(&LOOK, vec![text("rm")]);
        let events = vec![text(" a"), interrupt, text("ls")];
        let touched = stage.frame(&LOOK, events);
        assert_eq!(touched.words, "\x03");
        assert!(touched.takes_back);
        assert_eq!(stage.frame(&LOOK, vec![]).words, "ls");
        assert!(!stage.screen.busy());

        // The terminal is out of sight, or its program ended.
        let locked = Look {
            writable: false,
            ..LOOK
        };
        let ways: [fn(&mut Stage, &Look<'_>); 2] = [
            |stage, _| stage.screen.forget_waiting(),
            |stage, locked| drop(stage.frame(locked, vec![])),
        ];
        for leaves in ways {
            let uploads = Look {
                uploads: true,
                ..LOOK
            };
            stage.frame(&uploads, vec![text("rm")]);
            leaves(&mut stage, &locked);
            assert_eq!(stage.frame(&LOOK, vec![]).words, "");
        }
    }

    #[test]
    fn a_shown_picture_goes_along_only_to_another_computer() {
        let events = [Event::Paste(format!("\"{}\" What is this?", picture()))];
        let away = Look { away: true, ..LOOK };
        let sent = typed(&mut screen(true), &away, &events);
        let files = Files {
            paths: vec![picture().into()],
            words: "What is this?".into(),
            pasted: true,
        };
        assert_eq!((sent.words.as_str(), sent.files), ("", Some(files)));
        let here = typed(&mut screen(false), &LOOK, &events);
        assert!(here.files.is_none() && here.words.ends_with("What is this?"));
        // A device that takes no files gets the words.
        let old = Look {
            files: Some(false),
            ..away
        };
        assert!(typed(&mut screen(true), &old, &events).files.is_none());
        for other in ["show-1.png", "/tmp/a.png", "What is this?", ""] {
            assert_eq!(clipboard::shown_picture(other), None);
        }
    }

    #[test]
    fn paths_follow_their_words_on_one_line() {
        let mut files = Files {
            paths: vec!["/tmp/my file.png".into(), "/tmp/b.txt".into()],
            words: " Read\nthese \x1b ".into(),
            pasted: false,
        };
        let line = files.line().unwrap();
        assert_eq!(line, "Read these \"/tmp/my file.png\" /tmp/b.txt ");
        files.words.clear();
        files.pasted = true;
        let line = files.line().unwrap();
        assert_eq!(line, "\"/tmp/my file.png\" /tmp/b.txt");
        files.paths.push("/tmp/a\nb".into());
        assert!(files.line().is_err());
    }

    #[test]
    fn ctrl_v_belongs_to_a_program_on_this_linux_computer() {
        let ctrl = egui::Modifiers::CTRL;
        assert!(program_pastes(true, false, ctrl));
        assert!(!program_pastes(true, false, ctrl | egui::Modifiers::SHIFT));
        assert!(!program_pastes(true, true, ctrl));
        assert!(!program_pastes(false, false, ctrl));
    }

    #[test]
    fn a_sign_in_that_returns_to_the_server_explains_itself() {
        let page = "https://auth.openai.com/oauth/authorize?client_id=a&redirect_uri=";
        let back = "http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback";
        assert!(answers_there(&format!("{page}{back}")));
        let elsewhere = "https%3A%2F%2Fexample.test%2Fauth%2Fcallback";
        assert!(!answers_there(&format!("{page}{elsewhere}")));
        assert!(!answers_there("https://example.test/"));
    }

    #[test]
    fn chosen_files_come_to_the_terminal_that_asked_after_someone_went_to_another() {
        let mut stage = Stage::new(Wheel::History);
        let dialog = MadeUp::over(&stage.ctx);
        let mut other = screen(true);
        stage.screen.wants_files = true;
        assert!(stage.frame(&LOOK, vec![]).files.is_none());
        assert!(stage.screen.chooses() && !other.chooses());
        // The terminal goes on while the dialog is open.
        let typed = stage.frame(&LOOK, vec![Event::Text("a".into())]);
        assert_eq!(typed.words, "a");
        assert!(typed.files.is_none());

        // Another one shows in its place, and asks for files too.
        std::mem::swap(&mut stage.screen, &mut other);
        stage.screen.wants_files = true;
        stage.frame(&LOOK, vec![]);
        dialog.choose(["plan.txt", "notes.txt"]);
        assert!(stage.frame(&LOOK, vec![]).files.is_none());
        assert!(!stage.screen.chooses() && other.chooses());

        std::mem::swap(&mut stage.screen, &mut other);
        let touched = stage.frame(&LOOK, vec![]);
        assert!(!touched.elsewhere);
        let files = touched.files.expect("the files");
        assert_eq!(files.paths, ["plan.txt", "notes.txt"].map(PathBuf::from));
        assert!(stage.frame(&LOOK, vec![]).files.is_none());
        assert_eq!(dialog.asked().len(), 1);
    }

    #[test]
    fn files_that_nobody_chose_and_files_that_come_late_change_nothing_else() {
        let mut stage = Stage::new(Wheel::History);
        let dialog = MadeUp::over(&stage.ctx);
        let ask = |stage: &mut Stage| {
            stage.screen.wants_files = true;
            stage.frame(&LOOK, vec![]);
        };
        ask(&mut stage);
        dialog.cancel();
        let touched = stage.frame(&LOOK, vec![]);
        assert!(touched.files.is_none() && touched.words.is_empty());
        assert!(!stage.screen.chooses() && stage.screen.note.is_none());

        // Someone writes in another field by now.
        ask(&mut stage);
        dialog.choose(["plan.txt"]);
        let field = Id::new("another field");
        stage.ctx.memory_mut(|memory| memory.request_focus(field));
        let touched = stage.frame(&LOOK, vec![]);
        assert!(touched.files.is_some() && touched.elsewhere);

        // The program ended by now.
        ask(&mut stage);
        dialog.choose(["plan.txt"]);
        let ended = Look {
            files: None,
            ..LOOK
        };
        assert!(stage.frame(&ended, vec![]).files.is_none());
        let note = stage.screen.note.as_ref().expect("the note");
        assert_eq!(note.title, NOT_ATTACHED);
        assert!(!stage.screen.chooses());
    }

    #[test]
    fn a_note_about_work_ends_with_the_work() {
        let mut screen = Screen::default();
        screen.told("The queue is full. Try again.");
        screen.progress_over();
        let note = screen.note.as_ref().unwrap();
        assert_eq!(
            (note.title.as_str(), note.text.as_str()),
            ("The queue is full.", "Try again.")
        );
        screen.progress("Uploading files…", "Wait.");
        assert!(screen.note.as_ref().unwrap().until.is_none());
        screen.progress_over();
        assert!(screen.note.is_none());
        screen.told("Update Togle.");
        assert_eq!(screen.note.unwrap().title, "Update Togle.");
    }

    #[test]
    fn scrolling_down_from_history_into_oversized_viewport_is_continuous_without_jumping() {
        let mut stage = Stage::new(Wheel::History);
        stage.window = vec2(520., 340.);
        let mut frame = stage.screen.frame.take().unwrap();
        frame.rows = vec![vec![frame.rows[0][0].clone(); 60]; 50];
        frame.cursor = Some((0, 49));
        stage.shows(frame);
        let at_history = Look {
            back: 5,
            shown: 5,
            above: Some(200),
            ..LOOK
        };
        stage.frame(&at_history, vec![]);
        // While looking back at history, viewport.top starts at 0.
        let saved_top = stage.screen.viewport.top;
        assert_eq!(saved_top, 0);
        assert!(stage.screen.viewport.bottom > 3);
        // Scroll down 8 rows: 5 exit history and 3 advance the viewport smoothly.
        let wheel_down = Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0., -8. / 3.),
            modifiers: Modifiers::NONE,
        };
        let moved = stage.frame(&at_history, vec![wheel_down]);
        assert_eq!(moved.scroll, -5);
        assert_eq!(stage.screen.viewport.top, 3);
        // Transitioning back to history == 0 must keep viewport.top instead of
        // teleporting to the bottom.
        let live = Look {
            back: 0,
            shown: 0,
            above: Some(200),
            ..LOOK
        };
        stage.frame(&live, vec![]);
        assert_eq!(stage.screen.viewport.top, 3);
        assert!(stage.screen.scrolled_away());
    }

    #[test]
    fn mouse_wheel_program_scrolls_directly_when_at_bottom_of_oversized_viewport() {
        for wheel in [Wheel::Codex, Wheel::Mouse] {
            let mut stage = Stage::new(wheel);
            stage.window = vec2(520., 340.);
            let mut frame = stage.screen.frame.take().unwrap();
            frame.rows = vec![vec![frame.rows[0][0].clone(); 50]; 50];
            frame.cursor = Some((0, 49));
            stage.shows(frame);
            stage.frame(&LOOK, vec![]);
            assert!(stage.screen.viewport.bottom > 0);
            let bottom = stage.screen.viewport.bottom;
            assert_eq!(stage.screen.viewport.top, bottom);
            // Scrolling up forwards directly to the program while keeping the prompt visible.
            let up = Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0., 1.),
                modifiers: Modifiers::NONE,
            };
            let out = stage.frame(&LOOK, vec![up]);
            assert!(!out.turns.is_empty());
            assert_eq!(stage.screen.viewport.top, bottom);
            assert!(!stage.screen.scrolled_away());
            // Shift+wheel still pans the local viewport independently.
            let shift_up = Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0., 1.),
                modifiers: Modifiers::SHIFT,
            };
            let shifted = stage.frame(&LOOK, vec![shift_up]);
            assert!(shifted.turns.is_empty());
            assert!(stage.screen.viewport.top < bottom);
            assert!(stage.screen.scrolled_away());
        }
    }

    #[test]
    fn copy_from_reflowed_desktop_screen_unwraps_soft_wrapped_lines() {
        let mut pc = Stage::new(Wheel::History);
        pc.window = vec2(260., 220.);
        let text = "alpha beta gamma delta epsilon zeta";
        let blank = Cell {
            text: " ".into(),
            foreground: Rgb(250, 250, 250),
            background: Rgb(20, 20, 20),
            selected: false,
            style: Default::default(),
        };
        let mut row = vec![blank; 80];
        for (i, ch) in text.chars().enumerate() {
            row[i].text = ch.into();
        }
        let frame = Frame {
            rows: vec![row],
            background: Rgb(20, 20, 20),
            cursor: Some((0, 0)),
        };
        pc.shows(frame);
        let look = Look { away: true, ..LOOK };
        pc.frame(&look, vec![]);
        assert!(pc.screen.displayed.is_some());
        pc.frame(&look, vec![key(Key::A, Modifiers::MAC_CMD)]);
        pc.frame(&look, vec![Event::Copy]);
        assert_eq!(pc.copied.last().map(String::as_str), Some(text));
    }

    #[test]
    fn pinned_viewport_shows_footer_rows_below_cursor_without_jump_to_latest() {
        let mut stage = Stage::new(Wheel::History);
        stage.window = vec2(520., 340.);
        let cell = stage.screen.frame.as_ref().unwrap().rows[0][0].clone();
        let make = |rows, cursor_y| Frame {
            rows: vec![vec![cell.clone(); 50]; rows],
            background: Rgb(20, 20, 20),
            cursor: Some((2, cursor_y)),
        };
        // Prompt sits 2 rows above footer lines (like AGY / Codex / Claude).
        stage.shows(make(40, 37));
        stage.frame(&LOOK, vec![]);
        assert!(stage.screen.viewport.bottom > 0);
        assert_eq!(stage.screen.viewport.top, stage.screen.viewport.bottom);
        assert!(!stage.screen.scrolled_away());
        // Growing the screen keeps the viewport pinned to the bottom footer.
        stage.shows(make(42, 39));
        stage.frame(&LOOK, vec![]);
        assert_eq!(stage.screen.viewport.top, stage.screen.viewport.bottom);
        assert!(!stage.screen.scrolled_away());
        // Scrolling up 3 lines unpins, shows Jump to latest, and stays put on redraws.
        let bottom = stage.screen.viewport.bottom;
        let up = Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0., 1.),
            modifiers: Modifiers::NONE,
        };
        stage.frame(&LOOK, vec![up]);
        assert_eq!(stage.screen.viewport.top, bottom - 3);
        assert!(stage.screen.scrolled_away());
        stage.shows(make(42, 38));
        stage.frame(&LOOK, vec![]);
        assert_eq!(stage.screen.viewport.top, bottom - 3);
        assert!(stage.screen.scrolled_away());
        // Jump to latest restores pinning at the very bottom.
        stage.screen.jump_to_latest();
        stage.frame(&LOOK, vec![]);
        assert_eq!(stage.screen.viewport.top, stage.screen.viewport.bottom);
        assert!(!stage.screen.scrolled_away());
        // A fresh shell with cursor at row 0 stays at top 0 without Jump to latest.
        let mut fresh = Stage::new(Wheel::History);
        fresh.window = vec2(520., 340.);
        fresh.shows(make(40, 0));
        fresh.frame(&LOOK, vec![]);
        assert_eq!(fresh.screen.viewport.top, 0);
        assert!(!fresh.screen.scrolled_away());
    }

    #[test]
    fn scrolling_up_pins_the_bottom_prompt_dock_and_clicking_it_returns_to_latest() {
        let mut stage = Stage::new(Wheel::History);
        stage.window = vec2(520., 340.);
        let blank = Cell {
            text: " ".into(),
            foreground: Rgb(230, 230, 230),
            background: Rgb(20, 20, 20),
            selected: false,
            style: Default::default(),
        };
        let make = |lines: &[String], cols: usize, cursor: Option<(u16, u16)>| Frame {
            rows: lines
                .iter()
                .map(|line| {
                    let mut row = vec![blank.clone(); cols];
                    for (i, ch) in line.chars().enumerate().take(cols) {
                        row[i].text = ch.to_string();
                    }
                    row
                })
                .collect(),
            background: Rgb(20, 20, 20),
            cursor,
        };
        let rule = "─".repeat(40);
        let mut live_lines: Vec<String> = (0..10).map(|i| format!("output {i}")).collect();
        live_lines.extend([
            rule,
            "> ask agy".into(),
            "─".repeat(40),
            "? for shortcuts".into(),
        ]);
        stage.shows(make(&live_lines, 40, Some((9, 11))));
        stage.frame(&LOOK, vec![]);
        assert_eq!(stage.screen.dock.height(), 4);
        assert_eq!(stage.screen.dock_height(), 0.);

        let hist_lines: Vec<String> = (0..14).map(|i| format!("hist {i}")).collect();
        stage.shows(make(&hist_lines, 40, None));
        let scrolled = Look {
            back: 10,
            shown: 10,
            above: Some(100),
            ..LOOK
        };
        let touched = stage.frame(&scrolled, vec![]);
        assert!(stage.screen.dock_height() > 0.);
        let drawn: String = stage
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(drawn.contains("hist 0"));
        assert!(drawn.contains("> ask agy"));
        assert!(drawn.contains("? for shortcuts"));
        assert!(!drawn.contains("hist 13"));

        let click_at = pos2(
            touched.response.rect.center().x,
            touched.response.rect.bottom() - 2.,
        );
        let press = Event::PointerButton {
            pos: click_at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        };
        let release = Event::PointerButton {
            pos: click_at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        };
        stage.frame(&scrolled, vec![Event::PointerMoved(click_at), press]);
        let clicked = stage.frame(&scrolled, vec![release]);
        assert_eq!(clicked.scroll, -10);
        assert!(!stage.screen.scrolled_away());
    }

    #[test]
    fn scrolling_up_in_reflowed_multi_device_viewport_keeps_prompt_dock_pinned() {
        let mut stage = Stage::new(Wheel::History);
        stage.window = vec2(320., 220.);
        let blank = Cell {
            text: " ".into(),
            foreground: Rgb(230, 230, 230),
            background: Rgb(20, 20, 20),
            selected: false,
            style: Default::default(),
        };
        let rule = "─".repeat(80);
        let mut lines: Vec<String> = (0..20).map(|i| format!("line {i}")).collect();
        lines.extend([
            rule.clone(),
            "> multi".into(),
            rule,
            "esc to cancel".into(),
        ]);
        let frame = Frame {
            rows: lines
                .iter()
                .map(|line| {
                    let mut row = vec![blank.clone(); 80];
                    for (i, ch) in line.chars().enumerate().take(80) {
                        row[i].text = ch.to_string();
                    }
                    row
                })
                .collect(),
            background: Rgb(20, 20, 20),
            cursor: Some((7, 21)),
        };
        stage.shows(frame);
        let away = Look { away: true, ..LOOK };
        stage.frame(&away, vec![]);
        assert!(stage.screen.displayed.is_some());
        assert!(stage.screen.viewport.bottom > 0);
        assert_eq!(stage.screen.dock.height(), 4);
        assert_eq!(stage.screen.dock_height(), 0.);

        let up = Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0., 2.),
            modifiers: Modifiers::NONE,
        };
        stage.frame(&away, vec![up]);
        let scrolled = stage.frame(&away, vec![]);
        assert!(stage.screen.scrolled_away());
        assert!(stage.screen.dock_height() > 0.);
        let drawn: String = stage
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(drawn.contains("> multi"));
        assert!(drawn.contains("esc to cancel"));

        let click_at = pos2(scrolled.room.center().x, scrolled.room.bottom() - 2.);
        let press = Event::PointerButton {
            pos: click_at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        };
        let release = Event::PointerButton {
            pos: click_at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        };
        stage.frame(&away, vec![Event::PointerMoved(click_at), press]);
        stage.frame(&away, vec![release]);
        assert!(!stage.screen.scrolled_away());
        assert_eq!(stage.screen.viewport.top, stage.screen.viewport.bottom);
    }

    #[test]
    fn alt_screen_and_solid_canvas_tuis_render_intact_without_reflow() {
        let blank = |bg, source| Cell {
            text: " ".into(),
            foreground: Rgb(230, 230, 230),
            background: bg,
            selected: false,
            style: togle_session::CellStyle {
                background: source,
                ..Default::default()
            },
        };
        let make = |bg, source| Frame {
            rows: vec![vec![blank(bg, source); 140]; 20],
            background: Rgb(20, 20, 20),
            cursor: Some((2, 18)),
        };

        // Primary-screen linear stream (including mouse-tracking CLIs like
        // Codex/Claude/AGY) reflows cleanly to fit the narrower desktop pane.
        for wheel in [Wheel::History, Wheel::Mouse] {
            let mut primary = Stage::new(wheel);
            primary.window = vec2(320., 220.);
            primary.shows(make(Rgb(20, 20, 20), togle_session::ColorSource::Default));
            primary.frame(&LOOK, vec![]);
            assert!(primary.screen.displayed.is_some());
            assert_eq!(primary.screen.viewport.right, 0);
        }

        // VT100 alternate screen stays 1:1 intact (no reflow, horizontal pan available).
        let mut alt = Stage::new(Wheel::History);
        alt.window = vec2(320., 220.);
        alt.screen.view.alt_screen = true;
        alt.shows(make(Rgb(20, 20, 20), togle_session::ColorSource::Default));
        alt.frame(&LOOK, vec![]);
        assert!(alt.screen.displayed.is_none());
        assert!(alt.screen.viewport.right > 0);

        // Full-canvas direct-colored 2D TUI (e.g. Grok) stays 1:1 intact (no zebra-stripe reflow).
        let mut solid = Stage::new(Wheel::History);
        solid.window = vec2(320., 220.);
        solid.shows(make(Rgb(12, 12, 12), togle_session::ColorSource::Direct));
        solid.frame(&LOOK, vec![]);
        assert!(solid.screen.displayed.is_none());
        assert!(solid.screen.viewport.right > 0);
    }
}
