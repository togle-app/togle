//! Someone opens a terminal and types on at once, without a look at the screen.
use super::early::{CHANGED, ELSEWHERE, GONE, SOON, TOO_LONG};
use super::*;
use eframe::egui::{
    self, CentralPanel, Event, EventFilter, ImeEvent, Key, Modifiers, PointerButton, RawInput,
    Sense, TextEdit, pos2, vec2,
};
use togle_native_terminal::keyboard::{Held, capture};

const PAGE: Rect = Rect::from_min_max(pos2(100., 0.), pos2(500., 300.));
/// The terminal on the page, below its line.
const PANE: Rect = Rect::from_min_max(pos2(100., 40.), pos2(500., 300.));
const FIELD: Rect = Rect::from_min_max(pos2(0., 0.), pos2(90., 24.));

/// A window with a field in its list and the page of one terminal beside it.
struct Desk {
    ctx: Context,
    time: f64,
    wish: Wish,
    /// The terminal on the page.
    terminal: u64,
    first: First,
    /// The row of the cursor, and whether its picture is an old one.
    row: Option<&'static str>,
    old: bool,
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
    /// What the terminal says in this frame, and why words went nowhere.
    says: Says,
    said: Vec<&'static str>,
    /// How often it said that the words are at the prompt, and that an Enter
    /// came too early.
    stands: usize,
    again: usize,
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
            row: None,
            old: false,
            most: OPENING,
            there: true,
            focus: false,
            keyboard: None,
            composing: false,
            held: Held::default(),
            got: Vec::new(),
            field: String::new(),
            says: Says::Nothing,
            said: Vec::new(),
            stands: 0,
            again: 0,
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
        let shows = !matches!(self.first, First::Opens | First::Never);
        let place = Place {
            terminal: Id::new(self.terminal),
            page: PAGE,
            pane: Some(PANE),
            keyboard: self.keyboard.take(),
            settled: !self.focus,
            first: self.first,
            shows,
            old: self.old,
            row: self.row.map(str::to_owned),
            most: self.most,
        };
        self.says = self.wish.follow(ui.ctx(), &place);
        match self.says {
            Says::Drops(why) | Says::Lost(why) if self.said.last() != Some(&why) => {
                self.said.push(why);
            }
            Says::Stands => self.stands += 1,
            Says::Again => self.again += 1,
            _ => {}
        }
        if !shows {
            return;
        }
        let id = Id::new(("terminal", self.terminal));
        let response = ui.interact(PANE, id, Sense::click());
        // A key can click too, such as Enter. It still goes to the terminal.
        let clicked = response.clicked_by(PointerButton::Primary);
        if std::mem::take(&mut self.focus) || clicked {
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

    fn enters(&mut self) {
        self.frame(press(Key::Enter));
    }

    fn clicks(&mut self, at: egui::Pos2) {
        self.frame(click(at));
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
    assert_eq!(desk.stands, 0, "nobody pressed Enter");
}

#[test]
fn an_enter_before_the_prompt_is_never_sent() {
    let mut desk = Desk::open();
    desk.types("go");
    desk.enters();
    desk.ready();
    desk.waits(5.);
    assert_eq!(desk.got(), [(1, "go")]);
    // The terminal says once that they still have to press it.
    assert_eq!((desk.stands, desk.said.len()), (1, 0));
    desk.enters();
    assert_eq!(desk.got(), [(1, "go\r")]);

    assert_eq!(desk.again, 0);
}

/// It would only answer something else. The terminal asks for it once more.
#[test]
fn an_enter_without_words_is_no_silent_loss() {
    let mut desk = Desk::open();
    desk.enters();
    desk.ready();
    desk.waits(1.);
    assert!(desk.got.is_empty());
    assert_eq!((desk.again, desk.stands), (1, 0));
    desk.enters();
    assert_eq!(desk.got(), [(1, "\r")]);

    // The first screen can say "Press Enter" itself.
    let mut desk = Desk::open();
    desk.enters();
    desk.first = First::Unclear;
    desk.frame(Vec::new());
    desk.waits(SOON);
    assert_eq!((desk.says, desk.again), (Says::Unclear(0), 0));
    desk.waits(OPENING);
    assert_eq!(desk.again, 1);
    desk.enters();
    assert_eq!(desk.got(), [(1, "\r")]);

    // Nobody should answer a question only because of this note.
    let mut desk = Desk::open();
    desk.enters();
    desk.first = First::Asks;
    desk.waits(1.);
    assert_eq!(desk.again, 0);
    // The words after it need another Enter anyway.
    let mut desk = Desk::open();
    desk.enters();
    desk.types("go");
    desk.ready();
    assert_eq!(desk.got(), [(1, "go")]);
    assert_eq!((desk.again, desk.stands), (0, 0));
}

#[test]
fn an_enter_that_someone_still_holds_stays_out_of_the_terminal() {
    // The window marks what comes again while the key is down.
    let down = || vec![key(Key::Enter, true, Modifiers::NONE)];
    let mut desk = Desk::open();
    desk.types("go");
    desk.frame(down());
    desk.first = First::Takes;
    for _ in 0..8 {
        desk.frame(down());
    }
    assert_eq!(desk.got(), [(1, "go")]);
    desk.frame(vec![key(Key::Enter, false, Modifiers::NONE)]);
    desk.enters();
    assert_eq!(desk.got(), [(1, "go\r")]);
}

#[test]
fn a_second_line_takes_back_both() {
    let mut desk = Desk::open();
    desk.types("cd old");
    desk.enters();
    // Without the Enter they would be one command.
    desk.types("rm a");
    assert_eq!(desk.said, [SECOND]);
    desk.ready();
    desk.types("bc");
    desk.enters();
    assert!(desk.got.is_empty());
    desk.types("ls");
    desk.enters();
    assert_eq!(desk.got(), [(1, "ls\r")]);
}

#[test]
fn letters_never_reach_another_terminal() {
    let mut desk = Desk::open();
    desk.types("rm");
    desk.opens(2, Vec::new());
    desk.ready();
    desk.types("ls");
    assert_eq!(desk.got(), [(2, "ls")]);
    assert!(desk.said.is_empty(), "they opened it themselves");
    // The page shows another one without a press on it in the list.
    let mut desk = Desk::open();
    desk.types("rm");
    desk.terminal = 2;
    desk.ready();
    desk.types(" old");
    assert!(desk.got.is_empty());
    assert_eq!(desk.said, [CHANGED]);
    desk.enters();
    desk.types("ls");
    assert_eq!(desk.got(), [(2, "ls")]);
}

#[test]
fn letters_never_reach_another_process_in_the_same_terminal() {
    let mut desk = Desk::open();
    desk.types("rm");
    desk.wish.replaced();
    desk.types(" old");
    assert_eq!(desk.said, [CHANGED]);
    // The next line waits for the new one.
    desk.enters();
    desk.types("ls");
    assert!(desk.got.is_empty());
    desk.ready();
    assert_eq!(desk.got(), [(1, "ls")]);
}

#[test]
fn letters_end_when_someone_goes_to_another_page_or_field() {
    let ways: [fn(&mut Desk); 3] = [
        |desk| {
            desk.there = false;
            desk.frame(Vec::new());
            desk.there = true;
        },
        |desk| desk.frame(click(FIELD.center())),
        |desk| desk.frame(click(pos2(50., 200.))),
    ];
    for (way, goes) in ways.into_iter().enumerate() {
        let mut desk = Desk::open();
        desk.types("rm");
        goes(&mut desk);
        assert!(!desk.wish.waits(&desk.ctx), "{way}");
        desk.ready();
        assert!(desk.got.is_empty() && desk.said.is_empty(), "{way}");
    }
}

#[test]
fn a_field_that_takes_the_keyboard_says_what_became_of_the_words() {
    let mut desk = Desk::open();
    desk.types("rm");
    let field = Id::new("field");
    desk.ctx.memory_mut(|memory| memory.request_focus(field));
    desk.types("menus");
    assert_eq!(desk.field, "menus");
    assert!(!desk.wish.waits(&desk.ctx));
    assert_eq!(desk.said, [ELSEWHERE]);
    desk.ready();
    assert!(desk.got.is_empty());
}

#[test]
fn nothing_is_sent_when_the_terminal_does_not_open() {
    let mut desk = Desk::open();
    desk.types("make");
    desk.first = First::Never;
    // The rest of the sentence goes nowhere either.
    desk.types(" clean");
    assert_eq!(desk.said, [GONE]);
    assert_eq!(desk.says, Says::Nothing, "the page says why");
    desk.ready();
    assert!(desk.got.is_empty());
    desk.enters();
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

/// Alone it could be another command.
#[test]
fn the_rest_of_a_lost_line_goes_nowhere_either() {
    let lost = || {
        let mut desk = Desk::open();
        desk.most = 1.;
        desk.types("echo ");
        desk.waits(1.);
        assert_eq!(desk.said, [TOO_LONG]);
        desk.types("rm a");
        desk.ready();
        // It says so for as long as that lasts.
        desk.waits(60.);
        assert_eq!(desk.says, Says::Drops(TOO_LONG));
        desk.types("bc");
        desk
    };
    let mut desk = lost();
    desk.enters();
    assert!(desk.got.is_empty());
    desk.types("ls");
    assert_eq!(desk.got(), [(1, "ls")]);
    // Someone clicks the terminal and types something new.
    let mut desk = lost();
    desk.clicks(PANE.center());
    desk.types("ls");
    assert_eq!(desk.got(), [(1, "ls")]);
    // A button on the page above it is no such click.
    let mut desk = lost();
    desk.clicks(pos2(200., 20.));
    desk.types("ls");
    assert!(desk.got.is_empty());
    assert_eq!(desk.says, Says::Drops(TOO_LONG));
    // Ctrl+C leaves the line as well. The window calls that a copy until the
    // terminal has the keyboard.
    let interrupt = [true, false].map(|pressed| key(Key::C, pressed, Modifiers::CTRL));
    let mut desk = lost();
    desk.frame(interrupt.to_vec());
    desk.types("ls");
    assert_eq!(desk.got(), [(1, "\x03ls")]);

    let mut desk = lost();
    desk.frame(vec![Event::Copy]);
    desk.types("ls");
    if cfg!(target_os = "macos") {
        // Cmd+C copies a selection. It does not interrupt the lost line.
        assert!(desk.got.is_empty());
        assert_eq!(desk.says, Says::Drops(TOO_LONG));
    } else {
        assert_eq!(desk.got(), [(1, "ls")]);
    }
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
        desk.enters();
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
    desk.types(" 1");
    desk.enters();
    assert!(desk.got.is_empty());
    // Someone reads it and answers.
    desk.types("1");
    desk.enters();
    assert_eq!(desk.got(), [(1, "1\r")]);
}

#[test]
fn an_unclear_first_screen_gets_nothing() {
    // It can ask something in the next moment.
    let unclear = || {
        let mut desk = Desk::open();
        desk.types("2 menus");
        desk.first = First::Unclear;
        desk.frame(Vec::new());
        desk.waits(SOON * 3.);
        assert!(desk.got.is_empty() && desk.said.is_empty());
        assert_eq!(desk.says, Says::Unclear(7));
        desk
    };
    let mut desk = unclear();
    desk.first = First::Asks;
    desk.frame(Vec::new());
    assert_eq!(desk.said, [ASKS]);
    let mut desk = unclear();
    desk.ready();
    assert_eq!(desk.got(), [(1, "2 menus")]);
    let mut desk = unclear();
    desk.waits(OPENING);
    assert_eq!(desk.said, [TOO_LONG]);
    // With an Enter they begin a new line for the screen that they see.
    desk.types("no");
    desk.enters();
    assert!(desk.got.is_empty());
    desk.types("y");
    assert_eq!(desk.got(), [(1, "y")]);
    // Someone looks at it and types for it now.
    let mut desk = unclear();
    desk.clicks(PANE.center());
    desk.types("y");
    assert_eq!(desk.got(), [(1, "y")]);

    // The program was there before someone came.
    let mut desk = Desk::open();
    desk.first = First::Unclear;
    for _ in 0..3 {
        desk.frame(Vec::new());
    }
    desk.types("hi");
    assert_eq!(desk.got(), [(1, "hi")]);
}

/// An editor or `less` can be in it by now. Its screen looks like no question.
#[test]
fn a_shell_that_opens_again_gets_letters_only_in_the_same_row() {
    let again = |row| {
        let mut desk = Desk::open();
        (desk.old, desk.row) = (true, Some("$"));
        desk.types("dd");
        (desk.old, desk.row) = (false, row);
        desk.ready();
        desk
    };
    let desk = again(Some("$"));
    assert_eq!(desk.got(), [(1, "dd")]);
    for other in [Some("menu.txt"), Some(""), None] {
        let desk = again(other);
        assert!(desk.got.is_empty(), "{other:?}");
        assert_eq!(desk.said, [CHANGED]);
    }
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
    desk.waits(1.);
    assert_eq!(desk.got(), [(1, "a")]);
    assert!(desk.said.is_empty() && desk.stands == 0 && desk.again == 0);
}

#[test]
fn escape_and_commands_take_back_what_waits() {
    let ctrl = |which| {
        [true, false]
            .map(|pressed| key(which, pressed, Modifiers::CTRL))
            .to_vec()
    };
    let interrupt = if cfg!(target_os = "macos") {
        ctrl(Key::C)
    } else {
        vec![Event::Copy]
    };
    for way in [press(Key::Escape), ctrl(Key::U), interrupt] {
        let mut desk = Desk::open();
        desk.types("old");
        desk.frame(way);
        desk.types("new");
        desk.ready();
        assert_eq!(desk.got(), [(1, "new")]);
        assert!(desk.said.is_empty());
    }
}

#[test]
fn the_enter_that_chooses_a_word_ends_no_line() {
    let part = |words: &str| Event::Ime(ImeEvent::Preedit(words.into()));
    let word = |words: &str| Event::Ime(ImeEvent::Commit(words.into()));
    let mut desk = Desk::open();
    desk.frame(vec![Event::Ime(ImeEvent::Enabled)]);
    desk.frame(vec![part("한")]);
    let mut chosen = vec![word("한")];
    chosen.extend(press(Key::Enter));
    desk.frame(chosen);
    desk.types("a");
    desk.ready();
    assert_eq!(desk.got(), [(1, "한a")]);
    assert!(desk.said.is_empty() && desk.stands == 0);

    let mut desk = Desk::open();
    desk.frame(vec![part("한")]);
    desk.frame(vec![word("한")]);
    desk.enters();
    desk.ready();
    assert_eq!(desk.got(), [(1, "한")]);
    assert_eq!(desk.stands, 1);
}

#[test]
fn a_note_says_how_many_letters_wait_and_not_which() {
    let mut desk = Desk::open();
    desk.types("secrets");
    desk.frame(press(Key::Backspace));
    assert_eq!(desk.says, Says::Waits(6));
    assert_eq!(desk.says.waiting().unwrap(), "6 letters wait.");
    let (title, text) = desk.says.note().unwrap();
    assert!(!format!("{title} {text}").contains("secret"));
    // A terminal in sight says it only when that takes longer.
    let mut desk = Desk::open();
    desk.frame(Vec::new());
    desk.first = First::Unclear;
    desk.types("a");
    assert_eq!(desk.says, Says::Nothing);
    desk.waits(SOON);
    assert_eq!(desk.says, Says::Unclear(1));
}
