//! Looks for words in a terminal. The nearest place counts first, from the
//! last line up, and the pane looks back for the ones that scrolled out. The
//! program hears nothing of it, and its half typed line stays.
use super::{HISTORY, Look};
use eframe::egui::{Context, Key, Modifiers, Ui};
use std::{borrow::Cow, ops::Range};
use togle_native_terminal::{
    Frame,
    canvas::search,
    pages::find::{FindLine, FindPress, FindState, find_line},
    theme::palette,
    view,
};
use togle_session::ScreenView;

/// Someone types several letters. Look back only once they rest.
const TYPES: f64 = 0.35;

/// A line of the terminal, counted from its first one, and a column.
type Place = (u64, usize);

#[derive(Default)]
pub(super) struct Find {
    words: String,
    places: Vec<Range<usize>>,
    /// Where someone is among the places.
    here: Option<Place>,
    seek: Option<Seek>,
    nothing: bool,
    /// Takes the keyboard once.
    enters: bool,
    /// The keyboard was here. The window takes it away with Escape, before
    /// anything is drawn.
    typing: bool,
    /// When someone changed the words last.
    changed: f64,
    /// How far back the pane was when someone began.
    home: u32,
}

struct Seek {
    later: bool,
    /// The lines below this view are still to be read.
    home: bool,
}

/// What the line of the search needs from its pane.
#[derive(Default)]
pub(super) struct Wants {
    pub closes: bool,
    /// Rows to look further back, or forward below zero.
    pub scroll: i32,
}

impl Find {
    pub fn open(back: u32) -> Self {
        Self {
            enters: true,
            home: back,
            ..Self::default()
        }
    }

    /// Draws the line and does what someone pressed on it.
    pub fn show(&mut self, ui: &mut Ui) -> bool {
        let id = ui.id().with("terminal-find");
        let ctx = ui.ctx().clone();
        let mut press = None;
        if std::mem::take(&mut self.typing) || ctx.memory(|memory| memory.has_focus(id)) {
            press = ctx.input_mut(|input| {
                // The keys belong to the search, and Enter keeps the cursor.
                if input.consume_key(Modifiers::NONE, Key::Escape) {
                    Some(FindPress::Close)
                } else if input.consume_key(Modifiers::SHIFT, Key::Enter) {
                    Some(FindPress::Later)
                } else if input.consume_key(Modifiers::NONE, Key::Enter) {
                    Some(FindPress::Earlier)
                } else {
                    None
                }
            });
        }
        let before = self.words.clone();
        let line = FindLine {
            id,
            words: &mut self.words,
            state: match &self.seek {
                Some(_) => FindState::Searches,
                None if self.nothing => FindState::Nothing,
                None => FindState::Rests,
            },
            touch: false,
        };
        let seen = view::show_flow(ui, find_line(palette(ui.visuals()), line));
        press = press.or(seen.actions.first().copied());
        if std::mem::take(&mut self.enters) {
            ctx.memory_mut(|memory| memory.request_focus(id));
        }
        self.typing = ctx.memory(|memory| memory.has_focus(id));
        if self.words != before {
            self.changed = ctx.input(|input| input.time);
            self.here = None;
            self.nothing = false;
            let some = !self.words.trim().is_empty();
            self.seek = some.then_some(Seek {
                later: false,
                home: true,
            });
        }
        match press {
            Some(FindPress::Close) => return true,
            Some(press) if !self.words.trim().is_empty() => {
                self.changed = f64::NEG_INFINITY;
                self.nothing = false;
                self.seek = Some(Seek {
                    later: press == FindPress::Later,
                    home: false,
                });
            }
            _ => {}
        }
        false
    }

    /// Goes on with the search over the screen that is there now. Returns the
    /// rows to look further back, or forward below zero.
    pub fn seek(
        &mut self,
        ctx: &Context,
        frame: &Frame,
        view: &ScreenView,
        look: &Look<'_>,
    ) -> i32 {
        let marks = &view.marks;
        let goes_on = |row: usize| marks.wrapped.contains(&(row as u16));
        self.places = search::find(frame, &self.words, goes_on);
        let Some(seek) = &mut self.seek else {
            return 0;
        };
        ctx.request_repaint();
        if look.shown != look.back {
            // The lines that it asked for are still on their way.
            return 0;
        }
        let cols = frame.rows.first().map_or(0, Vec::len).max(1);
        let top = view.scrolled.saturating_sub(look.shown.into());
        let places = self.places.iter().map(|cells| cells.start);
        let mut places = places.map(|at| (top + (at / cols) as u64, at % cols));
        let next = match (self.here, seek.later) {
            (None, _) => places.next_back(),
            (Some(here), false) => places.rfind(|place| *place < here),
            (Some(here), true) => places.find(|place| *place > here),
        };
        if next.is_some() {
            self.here = next;
            self.seek = None;
            return 0;
        }
        let since = ctx.input(|input| input.time) - self.changed;
        if since < TYPES {
            return 0;
        }
        if std::mem::take(&mut seek.home) && look.back != self.home {
            // Other words brought the pane here.
            return self.home.cast_signed() - look.back.cast_signed();
        }
        // The next view shares a row with this one, for a place on both.
        let page = (frame.rows.len() as u32).saturating_sub(1).max(1);
        let above = look.above.unwrap_or_default().min(HISTORY.into()) as u32;
        let turn = match seek.later {
            false => page.min(above.saturating_sub(look.back)).cast_signed(),
            true => -page.min(look.back).cast_signed(),
        };
        if turn == 0 {
            self.seek = None;
            if self.here.is_none() {
                self.nothing = true;
                return self.home.cast_signed() - look.back.cast_signed();
            }
            // Someone stays at the last place that there was. The pane can
            // have looked further for another one.
            let here = self.here.map_or(0, |(line, _)| line);
            let back = view.scrolled.saturating_sub(here).min(above.into()) as u32;
            let inside = (top..top + frame.rows.len() as u64).contains(&here);
            return if inside {
                0
            } else {
                back.cast_signed() - look.back.cast_signed()
            };
        }
        turn
    }

    /// The screen as someone sees it, with every place marked.
    pub fn marked<'a>(&self, frame: &'a Frame, view: &ScreenView, shown: u32) -> Cow<'a, Frame> {
        if self.places.is_empty() {
            return Cow::Borrowed(frame);
        }
        let here = self.at(frame, view, shown);
        let places = self.places.iter().cloned();
        let places = places.map(|cells| (cells.clone(), here == Some(cells.start)));
        Cow::Owned(search::marked(frame, places))
    }

    /// The cell of this screen where someone is among the places.
    pub(super) fn at(&self, frame: &Frame, view: &ScreenView, shown: u32) -> Option<usize> {
        let (line, col) = self.here?;
        let top = view.scrolled.saturating_sub(shown.into());
        let row = usize::try_from(line.checked_sub(top)?).ok()?;
        let cols = frame.rows.first().map_or(0, Vec::len);
        (row < frame.rows.len()).then_some(row * cols + col)
    }

    /// The row of that cell, which has to be in view.
    pub fn row(&self, frame: &Frame, view: &ScreenView, shown: u32) -> Option<usize> {
        let cols = frame.rows.first().map_or(0, Vec::len).max(1);
        self.at(frame, view, shown).map(|at| at / cols)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Screen;
    use super::*;
    use eframe::egui::{
        CentralPanel, Event, Frame as Around, Pos2, RawInput, Rect, UiBuilder, vec2,
    };
    use togle_native_terminal::{Cell, Rgb, canvas};

    const ROWS: usize = 5;

    /// A program that printed these lines, in a pane of a window.
    struct Desk {
        ctx: Context,
        lines: Vec<String>,
        screen: Screen,
        back: u32,
        time: f64,
        /// What the program got, and the sizes of its screen.
        typed: String,
        told: Vec<(u16, u16)>,
        focus: bool,
    }

    impl Desk {
        fn new(lines: usize, needles: &[usize]) -> Self {
            let line = |at: usize| match needles.contains(&at) {
                true => format!("line {at} Needle"),
                false => format!("line {at}"),
            };
            let ctx = Context::default();
            togle_native_terminal::theme::apply_desktop(&ctx);
            let mut desk = Self {
                ctx,
                lines: (0..lines).map(line).collect(),
                screen: Screen::default(),
                back: 0,
                time: 0.,
                typed: String::new(),
                told: Vec::new(),
                focus: true,
            };
            desk.receive();
            desk.frames(3);
            desk
        }

        fn above(&self) -> usize {
            self.lines.len() - ROWS
        }

        /// The host sends the screen that the pane asked for.
        fn receive(&mut self) {
            let top = self.above() - self.back as usize;
            let cell = |letter: char| Cell {
                text: letter.into(),
                foreground: Rgb(250, 250, 250),
                background: Rgb(20, 20, 20),
                selected: false,
                style: Default::default(),
            };
            let row = |line: &String| format!("{line:<24}").chars().map(cell).collect();
            let frame = Frame {
                rows: self.lines[top..top + ROWS].iter().map(row).collect(),
                background: Rgb(20, 20, 20),
                cursor: (self.back == 0).then_some((0, 4)),
            };
            let view = ScreenView {
                scrolled: self.above() as u64,
                ..Default::default()
            };
            self.screen.set(frame, view);
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 0.05;
            let look = Look {
                title: "Terminal",
                fit: true,
                follows: true,
                writable: true,
                back: self.back,
                shown: self.back,
                above: Some(self.above() as u64),
                focus: std::mem::take(&mut self.focus),
                quiet: false,
                keys_taken: false,
                files: Some(true),
                away: false,
                uploads: false,
            };
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500., 300.))),
                time: Some(self.time),
                focused: true,
                events,
                ..Default::default()
            };
            let mut scroll = 0;
            let _ = self.ctx.clone().run(input, |ctx| {
                CentralPanel::default().frame(Around::NONE).show(ctx, |ui| {
                    let touched = self.screen.show(ui, &look);
                    self.typed += &touched.words;
                    scroll = touched.scroll;
                    if touched.rests {
                        let room = ui.new_child(UiBuilder::new().max_rect(touched.room));
                        self.told.push(canvas::fit(&room, true));
                        self.told.dedup();
                    }
                });
            });
            if scroll != 0 {
                self.back = self
                    .back
                    .checked_add_signed(scroll)
                    .expect("a line of the program");
                assert!(self.back as usize <= self.above());
                self.receive();
            }
        }

        fn frames(&mut self, count: usize) {
            for _ in 0..count {
                self.frame(Vec::new());
            }
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            let event = |pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            };
            self.frame(vec![event(true), event(false)]);
            self.frames(30);
        }

        fn search(&mut self, words: &str) {
            self.screen.look_for_words(self.back);
            self.frames(2);
            self.frame(vec![Event::Text(words.into())]);
            self.frames(40);
        }

        fn find(&self) -> &Find {
            self.screen.find.as_ref().expect("the search")
        }

        /// The line where someone is, and whether the pane shows it.
        fn here(&self) -> (u64, bool) {
            let (line, _) = self.find().here.expect("a place");
            let top = self.above() as u64 - u64::from(self.back);
            (line, (top..top + ROWS as u64).contains(&line))
        }
    }

    #[test]
    fn the_nearest_place_counts_first_and_the_pane_looks_back_for_others() {
        let mut desk = Desk::new(60, &[3, 30, 57]);
        desk.search("needle");
        assert_eq!((desk.here(), desk.back), ((57, true), 0));
        desk.key(Key::Enter, Modifiers::NONE);
        assert_eq!(desk.here(), (30, true));
        desk.key(Key::Enter, Modifiers::NONE);
        assert_eq!(desk.here(), (3, true));
        // There is none before it, and someone stays where they are.
        desk.key(Key::Enter, Modifiers::NONE);
        assert_eq!(desk.here(), (3, true));
        desk.key(Key::Enter, Modifiers::SHIFT);
        assert_eq!(desk.here(), (30, true));
        desk.key(Key::Enter, Modifiers::SHIFT);
        desk.key(Key::Enter, Modifiers::SHIFT);
        assert_eq!(desk.here(), (57, true));
        assert!(!desk.find().nothing && desk.find().seek.is_none());
        assert!(desk.typed.is_empty(), "{:?}", desk.typed);
    }

    #[test]
    fn a_place_that_scrolled_out_comes_into_view_by_itself() {
        let mut desk = Desk::new(80, &[12]);
        desk.search("Needle");
        assert_eq!(desk.here(), (12, true));
        assert!(desk.back > 0);
    }

    #[test]
    fn words_that_are_nowhere_leave_the_pane_where_it_was() {
        let mut desk = Desk::new(60, &[3]);
        desk.back = 7;
        desk.receive();
        desk.search("missing");
        assert!(desk.find().nothing && desk.find().here.is_none());
        assert_eq!(desk.back, 7);
    }

    #[test]
    fn the_keyboard_comes_back_and_the_program_noticed_nothing() {
        let mut desk = Desk::new(60, &[57]);
        desk.frames(12);
        let told = desk.told.clone();
        desk.frame(vec![Event::Text("half a ".into())]);
        desk.search("needle");
        desk.key(Key::Escape, Modifiers::NONE);
        assert!(!desk.screen.finds_words());
        desk.frame(vec![Event::Text("line".into())]);
        assert_eq!(desk.typed, "half a line");
        assert_eq!(desk.told, told, "the program drew everything anew");
    }
}
