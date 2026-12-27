//! Someone opens a terminal and types on at once, without a look at the screen.
use super::*;
use eframe::egui::{
    self, CentralPanel, Event, EventFilter, ImeEvent, Key, Modifiers, PointerButton, RawInput,
    Sense, TextEdit, pos2, vec2,
};
use togle_native_terminal::keyboard::{Held, capture};

const PAGE: Rect = Rect::from_min_max(pos2(100., 0.), pos2(500., 300.));
const FIELD: Rect = Rect::from_min_max(pos2(0., 0.), pos2(90., 24.));

/// A window with a field in its list and the page of one terminal beside it.
struct Desk {
    ctx: Context,
    time: f64,
    wish: Wish,
    /// The terminal on the page.
    terminal: u64,
    first: First,
    most: f64,
    /// The page shows the terminal, and not something else.
    there: bool,
    /// The terminal takes the keyboard in the next frame that has a screen.
    focus: bool,
    keyboard: Option<Id>,
    composing: bool,
    held: Held,
    /// What each terminal got.
    got: Vec<(u64, String)>,
    field: String,
    said: Vec<&'static str>,
}

impl Desk {
    /// Someone just opened terminal 1.
    fn open() -> Self {
        let mut desk = Self {
            ctx: Context::default(),
            time: 0.,
            wish: Wish::default(),
            terminal: 0,
            first: First::Takes,
            most: OPENING,
            there: true,
            focus: false,
            keyboard: None,
            composing: false,
            held: Held::default(),
            got: Vec::new(),
            field: String::new(),
            said: Vec::new(),
        };
        desk.frame(Vec::new());
        desk.opens(1, Vec::new());
        desk
    }

    /// The press on this terminal in the list comes with these keys.
    fn opens(&mut self, terminal: u64, events: Vec<Event>) {
        self.draw(events, Some(terminal));
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.draw(events, None);
    }

    fn draw(&mut self, events: Vec<Event>, mut opens: Option<u64>) {
        self.time += 0.02;
        let input = RawInput {
            time: Some(self.time),
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(500., 300.))),
            events,
            ..RawInput::default()
        };
        let ctx = self.ctx.clone();
        let _ = ctx.run(input, |ctx| {
            if let Some(terminal) = opens.take() {
                (self.terminal, self.first, self.keyboard) = (terminal, First::Opens, None);
                self.wish = Wish::new(ctx);
            }
            CentralPanel::default().show(ctx, |ui| {
                let field = TextEdit::singleline(&mut self.field).id(Id::new("field"));
                ui.put(FIELD, field);
                if self.there {
                    self.page(ui);
                }
            });
        });
    }

    fn page(&mut self, ui: &mut egui::Ui) {
        self.focus |= self.wish.come(ui.ctx());
        let place = Place {
            terminal: Id::new(self.terminal),
            page: PAGE,
            keyboard: self.keyboard.take(),
            settled: !self.focus,
            first: self.first,
            most: self.most,
        };
        self.said.extend(self.wish.follow(ui.ctx(), &place));
        if matches!(self.first, First::Opens | First::Never) {
            return;
        }
        let id = Id::new(("terminal", self.terminal));
        let response = ui.interact(PAGE, id, Sense::click());
        if std::mem::take(&mut self.focus) {
            response.request_focus();
        } else if response.has_focus() {
            let events = ui.input(|input| input.events.clone());
            let words = capture(&events, &mut self.composing, &mut self.held).unwrap();
            match self.got.last_mut() {
                Some((terminal, got)) if *terminal == self.terminal => got.push_str(&words),
                _ if words.is_empty() => {}
                _ => self.got.push((self.terminal, words)),
            }
        }
        if response.has_focus() {
            let filter = EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
            self.keyboard = Some(id);
        }
    }

    /// One frame for each letter, as someone types them.
    fn types(&mut self, words: &str) {
        for letter in words.chars() {
            let key = Key::from_name(&letter.to_uppercase().to_string()).unwrap_or(Key::Space);
            let mut events = press(key);
            events.insert(1, Event::Text(letter.into()));
            self.frame(events);
        }
    }

    fn waits(&mut self, seconds: f64) {
        self.time += seconds;
        self.frame(Vec::new());
    }

    /// The program is ready, and the page has drawn it a few times.
    fn ready(&mut self) {
        self.first = First::Takes;
        for _ in 0..4 {
            self.frame(Vec::new());
        }
    }

    fn got(&self) -> Vec<(u64, &str)> {
        self.got
            .iter()
            .map(|(to, got)| (*to, got.as_str()))
            .collect()
    }
}

fn key(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    }
}

fn press(which: Key) -> Vec<Event> {
    [true, false]
        .map(|pressed| key(which, pressed, Modifiers::NONE))
        .into()
}

fn click(at: egui::Pos2) -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        })
        .into()
}

#[test]
fn letters_wait_for_the_first_screen_and_keep_their_order() {
    let mut desk = Desk::open();
    desk.types("fix");
    desk.first = First::Blank;
    desk.types(" the");
    assert!(desk.got.is_empty() && desk.wish.waits(&desk.ctx));
    desk.first = First::Takes;
    desk.types(" menu");
    desk.ready();
    assert_eq!(desk.got(), [(1, "fix the menu")]);
    assert!(!desk.wish.waits(&desk.ctx));
    desk.types(" now");
    assert_eq!(desk.got(), [(1, "fix the menu now")]);
    assert!(desk.said.is_empty() && desk.field.is_empty());
}

#[test]
fn an_enter_follows_its_letters_after_a_moment() {
    let mut desk = Desk::open();
    desk.types("go");
    desk.frame(press(Key::Enter));
    desk.types("on");
    desk.ready();
    // Codex takes an Enter right behind letters for a part of a paste.
    assert_eq!(desk.got(), [(1, "go")]);
    // Letters of now come after the ones that wait.
    desk.types("ly");
    assert_eq!(desk.got(), [(1, "go")]);
    desk.waits(0.2);
    assert_eq!(desk.got(), [(1, "go\r")]);
    desk.waits(0.2);
    assert_eq!(desk.got(), [(1, "go\ronly")]);
    assert!(!desk.wish.waits(&desk.ctx));
}

#[test]
fn letters_never_reach_another_terminal() {
    let mut desk = Desk::open();
    desk.types("rm");
    desk.opens(2, Vec::new());
    desk.ready();
    desk.types("ls");
    assert_eq!(desk.got(), [(2, "ls")]);
    // The page shows another one without a press on it in the list.
    let mut desk = Desk::open();
    desk.types("rm");
    desk.terminal = 2;
    desk.ready();
    desk.types("ls");
    assert_eq!(desk.got(), [(2, "ls")]);
}

#[test]
fn letters_end_when_someone_goes_to_another_page_or_field() {
    let ways: [fn(&mut Desk); 4] = [
        |desk| {
            desk.there = false;
            desk.frame(Vec::new());
            desk.there = true;
        },
        |desk| desk.frame(click(FIELD.center())),
        |desk| desk.frame(click(pos2(50., 200.))),
        |desk| {
            let field = Id::new("field");
            desk.ctx.memory_mut(|memory| memory.request_focus(field));
            desk.types("menu");
            assert_eq!(desk.field, "menu");
        },
    ];
    for (way, goes) in ways.into_iter().enumerate() {
        let mut desk = Desk::open();
        desk.types("rm");
        goes(&mut desk);
        assert!(!desk.wish.waits(&desk.ctx), "{way}");
        desk.ready();
        assert!(desk.got.is_empty(), "{way}");
    }
}

#[test]
fn nothing_is_sent_when_the_terminal_does_not_open() {
    let mut desk = Desk::open();
    desk.types("make");
    desk.first = First::Never;
    // The rest of the sentence goes nowhere either.
    desk.types(" clean");
    desk.ready();
    assert!(desk.got.is_empty() && desk.said.is_empty());
    desk.waits(PAUSE);
    desk.types("ls");
    assert_eq!(desk.got(), [(1, "ls")]);
}

#[test]
fn letters_wait_only_so_long() {
    let mut desk = Desk::open();
    desk.most = 2.;
    desk.types("make");
    desk.waits(1.);
    assert!(desk.said.is_empty());
    desk.waits(1.);
    assert_eq!(desk.said, [TOO_LONG]);
    desk.ready();
    assert!(desk.got.is_empty());
}

#[test]
fn only_so_much_waits() {
    for much in [
        Event::Text("a".repeat(togle_session::INPUT_BYTES + 1)),
        Event::Paste("a".repeat(crate::terminal_pane::PASTE + 1)),
    ] {
        let mut desk = Desk::open();
        desk.types("cat ");
        desk.frame(vec![much]);
        assert_eq!(desk.said, [TOO_MUCH]);
        desk.frame(press(Key::Enter));
        desk.ready();
        assert!(desk.got.is_empty());
    }
}

#[test]
fn a_question_that_nobody_has_seen_gets_no_answer() {
    let mut desk = Desk::open();
    desk.types("2 menus");
    desk.first = First::Asks;
    desk.frame(Vec::new());
    assert_eq!(desk.said, [ASKS]);
    desk.frame(press(Key::Enter));
    assert!(desk.got.is_empty());
    // Someone reads it and answers.
    desk.waits(PAUSE);
    desk.types("1");
    desk.frame(press(Key::Enter));
    assert_eq!(desk.got(), [(1, "1\r")]);
}

#[test]
fn an_unclear_screen_gets_the_letters_when_it_stays() {
    let mut desk = Desk::open();
    desk.types("hi");
    desk.first = First::Unclear;
    desk.frame(Vec::new());
    desk.waits(SOON / 2.);
    assert!(desk.got.is_empty());
    desk.waits(SOON / 2.);
    desk.frame(Vec::new());
    assert_eq!(desk.got(), [(1, "hi")]);
}

#[test]
fn the_enter_that_opened_the_terminal_stays_out_of_it() {
    let mut desk = Desk::open();
    desk.opens(1, vec![key(Key::Enter, true, Modifiers::NONE)]);
    // Someone still holds it.
    for _ in 0..3 {
        desk.frame(vec![key(Key::Enter, true, Modifiers::NONE)]);
    }
    desk.types("a");
    desk.frame(vec![key(Key::Enter, true, Modifiers::NONE)]);
    desk.frame(vec![key(Key::Enter, false, Modifiers::NONE)]);
    desk.ready();
    desk.waits(BEHIND);
    assert_eq!(desk.got(), [(1, "a")]);
    // One without words would only answer something else.
    let mut desk = Desk::open();
    desk.frame(press(Key::Enter));
    desk.ready();
    desk.waits(BEHIND);
    assert!(desk.got.is_empty());
}

#[test]
fn escape_and_commands_take_back_what_waits() {
    let ctrl = |which| {
        [true, false]
            .map(|pressed| key(which, pressed, Modifiers::CTRL))
            .to_vec()
    };
    for way in [press(Key::Escape), ctrl(Key::U), vec![Event::Copy]] {
        let mut desk = Desk::open();
        desk.types("old");
        desk.frame(way);
        desk.types("new");
        desk.ready();
        assert_eq!(desk.got(), [(1, "new")]);
    }
}

#[test]
fn the_enter_that_chooses_a_word_sends_nothing() {
    let mut desk = Desk::open();
    desk.frame(vec![Event::Ime(ImeEvent::Enabled)]);
    desk.frame(vec![Event::Ime(ImeEvent::Preedit("한".into()))]);
    let mut chosen = vec![Event::Ime(ImeEvent::Commit("한".into()))];
    chosen.extend(press(Key::Enter));
    desk.frame(chosen);
    desk.ready();
    desk.waits(BEHIND);
    assert_eq!(desk.got(), [(1, "한")]);

    let mut desk = Desk::open();
    desk.frame(vec![Event::Ime(ImeEvent::Preedit("한".into()))]);
    desk.frame(vec![Event::Ime(ImeEvent::Commit("한".into()))]);
    desk.frame(press(Key::Enter));
    desk.ready();
    desk.waits(BEHIND);
    assert_eq!(desk.got(), [(1, "한\r")]);
}
