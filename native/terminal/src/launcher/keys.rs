//! The keys that work everywhere in the window. They come before anything is
//! drawn, so a key that the window takes reaches nothing else. A terminal
//! keeps its keys, except the ones for Geni, for its commands and for the
//! focus mode.
mod held;

use super::{Launcher, Page};
use eframe::egui::{
    Context, Event, InputState, Key, Modifiers, Popup, RawInput, Rect, text_edit::TextEditState,
};
use held::Held;
use std::time::{Duration, Instant};
use togle_native_terminal::{pages::frame::Tab, ui::typing::cursor, view};

/// Who gets what someone types.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Holder {
    #[default]
    Nobody,
    Field,
    Terminal,
}

impl Holder {
    fn of(ctx: &Context) -> Self {
        match cursor(ctx) {
            None => Self::Nobody,
            Some((id, _)) if TextEditState::load(ctx, id).is_some() => Self::Field,
            Some(_) => Self::Terminal,
        }
    }
}

/// Whether what someone types goes into a terminal.
pub(super) fn terminal_types(ctx: &Context) -> bool {
    Holder::of(ctx) == Holder::Terminal
}

#[derive(Default)]
pub(super) struct Keys {
    /// The one that had the keyboard before this frame.
    before: Holder,
    /// Where that was.
    place: Option<Rect>,
    /// Escape can close something of the window in this frame.
    leaves: bool,
    /// What went up in the input of this frame.
    up: Vec<Key>,
    /// A frame failed, and since then someone types on without a break. This
    /// is the last time.
    types_on: Option<Instant>,
    held: Held,
}

/// So long without a key ends a sentence that began before a failure.
const BREAK: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    Jump,
    Geni,
    /// Gives the terminal the whole page, or ends that.
    Focus,
    Go(Tab),
}

impl Keys {
    /// Runs first in a frame. False when its events wait for the next frame,
    /// because the one before failed.
    pub fn begin(&mut self, input: &mut RawInput) -> bool {
        let comes = self.held.begin(input);
        self.note(input);
        comes
    }

    /// Egui has the input of this frame. Returns whether the next one has to
    /// come soon.
    pub fn arrived(&mut self) -> bool {
        self.held.arrived()
    }

    /// Runs after a frame that failed. `in_a_row` counts from 1.
    pub fn frame_failed(&mut self, ctx: &Context, in_a_row: u32, now: Instant) {
        self.let_go(ctx);
        self.failed(now);
        self.held.failed(in_a_row);
    }

    /// Another page opens in place of the one that failed.
    pub fn leave_page(&mut self) {
        self.held.leave_page();
    }

    /// Egui sees the input only later, and a frame that fails before that would
    /// lose the keys that went up.
    fn note(&mut self, input: &RawInput) {
        self.up.clear();
        for event in &input.events {
            match event {
                Event::Key { key, pressed, .. } => {
                    self.up.retain(|up| up != key);
                    if !pressed {
                        self.up.push(*key);
                    }
                }
                // Egui counts all keys as up then.
                Event::WindowFocused(false) => self.up.extend(Key::ALL),
                _ => {}
            }
        }
    }

    /// A key that someone still holds stays down, or its next repeat would
    /// count as another press.
    fn let_go(&self, ctx: &Context) {
        ctx.input_mut(|input| input.keys_down.retain(|key| !self.up.contains(key)));
    }

    /// Runs before egui sees the input, because Escape takes the cursor out of
    /// a text field there.
    pub fn watch(&mut self, ctx: &Context, input: &RawInput) {
        let typed =
            |event: &Event| matches!(event, Event::Key { pressed: true, .. } | Event::Text(_));
        let typed = input.events.iter().any(typed);
        self.wait_for_break(input, typed, Instant::now());
        if typed {
            self.before = Holder::of(ctx);
            let focused = ctx.memory(|memory| memory.focused());
            let known = focused.and_then(|id| ctx.read_response(id));
            self.place = known.map(|known| known.rect);
        }
    }

    /// The field where someone was typing can be gone now. The rest of the
    /// sentence is no shortcut.
    fn failed(&mut self, now: Instant) {
        self.types_on = Some(now);
    }

    fn wait_for_break(&mut self, input: &RawInput, typed: bool, now: Instant) {
        let Some(last) = &mut self.types_on else {
            return;
        };
        let pressed = |event: &Event| matches!(event, Event::PointerButton { pressed: true, .. });
        if input.events.iter().any(pressed) || now.saturating_duration_since(*last) >= BREAK {
            self.types_on = None;
        } else if typed {
            *last = now;
        }
    }

    /// The key of the window that this frame brings. It is out of the input
    /// then. A dialog keeps all keys. `waits` says that a terminal opens, and
    /// what someone types is for that one.
    fn take(&mut self, ctx: &Context, waits: bool) -> Option<Press> {
        self.leaves = false;
        if ctx.memory(|memory| memory.top_modal_layer().is_some()) {
            return None;
        }
        let holder = self.before;
        self.leaves = holder != Holder::Terminal && !Popup::is_any_open(ctx);
        ctx.input_mut(|input| {
            let command = Modifiers::COMMAND;
            if holder != Holder::Terminal && taken(input, command, Key::K)
                || taken(input, command | Modifiers::SHIFT, Key::P)
            {
                return Some(Press::Jump);
            }
            if taken(input, Modifiers::ALT, Key::G) {
                return Some(Press::Geni);
            }
            if taken(input, command | Modifiers::SHIFT, Key::M) {
                return Some(Press::Focus);
            }
            if holder == Holder::Nobody {
                let tab = Tab::ALL.into_iter().zip(NUMBERS);
                let mut tab = tab.filter(|(_, key)| taken(input, Modifiers::ALT, *key));
                if let Some((tab, _)) = tab.next() {
                    return Some(Press::Go(tab));
                }
                let plain = !input.modifiers.command && !input.modifiers.ctrl;
                let plain = plain && self.types_on.is_none() && !waits;
                if plain && slash(input) {
                    return Some(Press::Jump);
                }
            }
            None
        })
    }

    /// Whether Escape is left for the window. Everything that uses it takes it
    /// out of the input, so this comes last in a frame.
    fn escape(&mut self, ctx: &Context) -> bool {
        std::mem::take(&mut self.leaves)
            && ctx.input_mut(|input| taken(input, Modifiers::NONE, Key::Escape))
    }
}

const NUMBERS: [Key; 7] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
];

/// Takes a key out of the input, with the text that it types. A key that is
/// held down counts once. Some keyboards have the numbers on another level, so
/// the place of a key counts too.
pub(crate) fn taken(input: &mut InputState, modifiers: Modifiers, wanted: Key) -> bool {
    let (mut found, mut text) = (false, false);
    input.events.retain(|event| match event {
        Event::Key {
            key,
            physical_key,
            pressed: true,
            repeat,
            modifiers: held,
        } => {
            let number = NUMBERS.contains(&wanted) && *physical_key == Some(wanted);
            text = held.matches_exact(modifiers) && (*key == wanted || number);
            found |= text && !repeat;
            !text
        }
        Event::Text(_) => !std::mem::take(&mut text),
        _ => {
            text = false;
            true
        }
    });
    found
}

fn slash(input: &mut InputState) -> bool {
    let before = input.events.len();
    let typed = |event: &Event| matches!(event, Event::Text(text) if text == "/");
    input.events.retain(|event| !typed(event));
    input.events.len() < before
}

impl Launcher {
    pub(super) fn press_keys(&mut self, ctx: &Context) {
        let waits = self.desk.expects_words(ctx) || self.paired.expects_words(ctx);
        let Some(press) = self.keys.take(ctx, waits) else {
            return;
        };
        match press {
            Press::Jump => self.open_jump(ctx),
            Press::Geni => self.call_geni(ctx),
            Press::Focus => self.toggle_focus(ctx),
            Press::Go(tab) => self.go(ctx, tab),
        }
        ctx.request_repaint();
    }

    /// Escape closes one thing at a time: the linked agent in a Geni session,
    /// that session, the panel of Geni, the focus mode, and then the terminal
    /// in front of its list.
    pub(super) fn press_escape(&mut self, ctx: &Context) {
        if !self.keys.escape(ctx) {
            return;
        }
        let beside = self.geni.dock_width(ctx);
        let edge = ctx.content_rect().right() - beside;
        let geni = self.keys.place.is_some_and(|place| place.center().x > edge);
        let covers = self.geni.open && beside <= 0.;
        if !geni && !covers && !self.focused() && self.leave_linked(ctx) {
            // The Geni session shows again.
        } else if !geni && !covers && self.over().is_some() {
            self.close_over(ctx);
        } else if self.geni.open {
            self.toggle_geni(ctx);
        } else if self.focused() {
            self.leave_focus();
        } else if self.tasks.managing && self.page == Page::Tasks {
            self.tasks.managing = false;
        } else if self.keys.before == Holder::Nobody && view::narrow(ctx) {
            // A narrow window has a list and its entries in the same place.
            match self.page {
                Page::Agents => self.browse_sessions(ctx),
                page if page.has_list() => view::go_back(ctx),
                _ => {}
            }
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{
        CentralPanel, EventFilter, Id, PointerButton, Rect, Sense, TextEdit, pos2, vec2,
    };
    use togle_native_terminal::{
        theme,
        ui::typing::{Takes, takes},
        view::{Dialog, dialog, para},
    };

    #[derive(Default)]
    struct Window {
        ctx: Context,
        keys: Keys,
        text: String,
        dialog: bool,
        /// The page has something of its own to close.
        menu: bool,
        /// A terminal opens.
        waits: bool,
    }

    #[derive(Debug, Default, PartialEq)]
    struct Frame {
        press: Option<Press>,
        /// What the terminal gets to see.
        left: Vec<Key>,
        /// Someone clicked on the terminal.
        clicked: bool,
        /// Escape closes something of the window.
        closes: bool,
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn released(released: Key, modifiers: Modifiers) -> Event {
        let mut event = key(released, modifiers);
        if let Event::Key { pressed, .. } = &mut event {
            *pressed = false;
        }
        event
    }

    fn button(pressed: bool) -> Event {
        Event::PointerButton {
            pos: pos2(400., 400.),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn input(events: Vec<Event>) -> RawInput {
        let modifiers = events.iter().find_map(|event| match event {
            Event::Key { modifiers, .. } => Some(*modifiers),
            _ => None,
        });
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(900., 700.))),
            modifiers: modifiers.unwrap_or_default(),
            focused: true,
            events,
            ..Default::default()
        }
    }

    impl Window {
        fn new(holder: Holder) -> Self {
            let mut window = Self::default();
            theme::apply_desktop(&window.ctx);
            window.frame(vec![]);
            let id = match holder {
                Holder::Nobody => return window,
                Holder::Field => Id::new("field"),
                Holder::Terminal => Id::new("terminal"),
            };
            window.ctx.memory_mut(|memory| memory.request_focus(id));
            window.frame(vec![]);
            assert_eq!(Holder::of(&window.ctx), holder);
            window
        }

        fn frame(&mut self, events: Vec<Event>) -> Frame {
            let mut input = input(events);
            self.keys.begin(&mut input);
            self.keys.watch(&self.ctx, &input);
            let mut frame = Frame::default();
            let _ = self.ctx.run(input, |ctx| {
                self.keys.arrived();
                frame.press = self.keys.take(ctx, self.waits);
                frame.left = ctx.input(|input| {
                    let keys = input.events.iter().filter_map(|event| match event {
                        Event::Key { key, .. } => Some(*key),
                        _ => None,
                    });
                    keys.collect()
                });
                CentralPanel::default().show(ctx, |ui| {
                    ui.add(TextEdit::singleline(&mut self.text).id(Id::new("field")));
                    let id = Id::new("terminal");
                    let terminal = ui.interact(ui.max_rect(), id, Sense::click());
                    frame.clicked = terminal.clicked();
                    takes(ctx, id, Takes::Words);
                    // A terminal keeps Escape and the arrows for itself.
                    let all = EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    };
                    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, all));
                });
                let menu = std::mem::take(&mut self.menu);
                if menu {
                    ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
                }
                if self.dialog {
                    let one = Dialog {
                        title: "One".into(),
                        width: 300.,
                        body: para("Words"),
                        footer: vec![],
                        close: (),
                    };
                    dialog(ctx, Id::new("one"), false, one);
                }
                frame.closes = self.keys.escape(ctx);
            });
            frame
        }

        /// A frame that fails before it draws anything. When it isn't `seen`,
        /// egui doesn't even get its input.
        fn fails(&mut self, events: Vec<Event>, seen: bool, in_a_row: u32) {
            let mut input = input(events);
            self.keys.begin(&mut input);
            if seen {
                let _ = self.ctx.run(input, |ctx| {
                    self.keys.arrived();
                    // Our eframe leaves the keyboard where it is, like this.
                    if let Some(focused) = ctx.memory(|memory| memory.focused()) {
                        ctx.check_for_id_clash(focused, Rect::ZERO, "");
                    }
                });
            }
            self.keys.frame_failed(&self.ctx, in_a_row, Instant::now());
        }

        fn escape(&mut self) -> bool {
            let frame = self.frame(vec![key(Key::Escape, Modifiers::NONE)]);
            self.frame(vec![released(Key::Escape, Modifiers::NONE)]);
            assert_eq!(frame.press, None);
            frame.closes
        }

        fn press(&mut self, wanted: Key, modifiers: Modifiers) -> Option<Press> {
            let press = self.frame(vec![key(wanted, modifiers)]).press;
            self.frame(vec![released(wanted, modifiers)]);
            press
        }
    }

    const COMMAND: Modifiers = Modifiers {
        ctrl: true,
        ..Modifiers::COMMAND
    };

    #[test]
    fn a_free_keyboard_reaches_every_place_of_the_window() {
        let mut window = Window::new(Holder::Nobody);
        assert_eq!(window.press(Key::K, COMMAND), Some(Press::Jump));
        let commands = COMMAND | Modifiers::SHIFT;
        assert_eq!(window.press(Key::P, commands), Some(Press::Jump));
        assert_eq!(window.press(Key::G, Modifiers::ALT), Some(Press::Geni));
        for (key, tab) in NUMBERS.into_iter().zip(Tab::ALL) {
            assert_eq!(window.press(key, Modifiers::ALT), Some(Press::Go(tab)));
            assert_eq!(window.press(key, Modifiers::NONE), None);
        }
        assert!(window.escape());
        let slash = vec![key(Key::Slash, Modifiers::NONE), Event::Text("/".into())];
        assert_eq!(window.frame(slash).press, Some(Press::Jump));
        // A terminal opens. The path that someone types is for that one.
        window.waits = true;
        let slash = vec![key(Key::Slash, Modifiers::NONE), Event::Text("/".into())];
        let frame = window.frame(slash);
        assert_eq!((frame.press, frame.left), (None, vec![Key::Slash]));
        assert_eq!(window.press(Key::K, COMMAND), Some(Press::Jump));
        window.waits = false;
        // AltGr is Ctrl and Alt, and types letters.
        let other = Modifiers::CTRL | Modifiers::ALT;
        assert_eq!(window.press(Key::G, other), None);
        assert_eq!(window.press(Key::K, other), None);
        assert_eq!(window.press(Key::K, commands), None);
    }

    /// The field is gone after a failure, and someone types on without looking.
    /// A command with Ctrl is no part of a sentence.
    #[test]
    fn the_rest_of_a_sentence_is_no_shortcut_after_a_failure() {
        let slash = || vec![Event::Text("/".into())];
        let mut window = Window::new(Holder::Nobody);
        window.keys.failed(Instant::now());
        assert_eq!(window.frame(slash()).press, None);
        assert_eq!(window.press(Key::K, COMMAND), Some(Press::Jump));
        window
            .keys
            .failed(Instant::now().checked_sub(BREAK).unwrap());
        assert_eq!(window.frame(slash()).press, Some(Press::Jump));
        // Someone who clicks looks at the window.
        window.keys.failed(Instant::now());
        let click = Event::PointerButton {
            pos: pos2(5., 5.),
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        };
        window.frame(vec![click]);
        window.ctx.memory_mut(|memory| memory.stop_text_input());
        assert_eq!(window.frame(slash()).press, Some(Press::Jump));
        // Each letter counts as typing on.
        let start = Instant::now();
        let mut keys = Keys::default();
        keys.failed(start);
        let input = RawInput::default();
        let at = |part: u32| start + BREAK / 4 * part;
        keys.wait_for_break(&input, true, at(3));
        keys.wait_for_break(&input, false, at(6));
        assert!(keys.types_on.is_some());
        keys.wait_for_break(&input, false, at(7));
        assert!(keys.types_on.is_none());
    }

    #[test]
    fn a_terminal_keeps_its_keys_except_the_ones_for_geni_commands_and_focus() {
        let mut window = Window::new(Holder::Terminal);
        for (wanted, modifiers) in [
            (Key::K, COMMAND),
            (Key::Num2, Modifiers::ALT),
            (Key::Escape, Modifiers::NONE),
            (Key::Slash, Modifiers::NONE),
        ] {
            let mut events = vec![key(wanted, modifiers)];
            if wanted == Key::Slash {
                events.push(Event::Text("/".into()));
            }
            let frame = window.frame(events);
            assert_eq!(frame.press, None, "{wanted:?}");
            assert_eq!(frame.left, [wanted]);
            assert!(!frame.closes);
        }
        let commands = COMMAND | Modifiers::SHIFT;
        for (wanted, modifiers, press) in [
            (Key::P, commands, Press::Jump),
            (Key::G, Modifiers::ALT, Press::Geni),
            (Key::M, commands, Press::Focus),
        ] {
            let frame = window.frame(vec![key(wanted, modifiers)]);
            assert_eq!(frame.press, Some(press));
            assert!(frame.left.is_empty(), "the terminal never sees it");
        }
    }

    #[test]
    fn a_text_field_keeps_what_it_types_and_escape_still_closes_something() {
        let mut window = Window::new(Holder::Field);
        let slash = vec![key(Key::Slash, Modifiers::NONE), Event::Text("/".into())];
        assert_eq!(window.frame(slash).press, None);
        assert_eq!(window.text, "/");
        assert_eq!(window.press(Key::Num3, Modifiers::ALT), None);
        let geni = vec![key(Key::G, Modifiers::ALT), Event::Text("g".into())];
        assert_eq!(window.frame(geni).press, Some(Press::Geni));
        assert_eq!(window.text, "/", "the letter goes with its key");
        assert!(window.escape());
        assert_eq!(Holder::of(&window.ctx), Holder::Nobody);
        let mut window = Window::new(Holder::Field);
        assert_eq!(window.press(Key::K, COMMAND), Some(Press::Jump));
    }

    #[test]
    fn a_failed_frame_lets_go_of_the_keys_that_went_up_and_of_no_other() {
        // The frame fails before egui has the input, or while it draws.
        for seen in [false, true] {
            let mut window = Window::new(Holder::Nobody);
            let press = |window: &mut Window| {
                let press = window.frame(vec![key(Key::K, COMMAND)]).press;
                // Right after a failure it counts one frame later.
                press.or(window.frame(vec![]).press)
            };
            assert_eq!(press(&mut window), Some(Press::Jump));
            // Someone still holds it, and it repeats.
            window.fails(vec![], seen, 1);
            assert_eq!(press(&mut window), None, "{seen}");
            window.fails(vec![key(Key::K, COMMAND)], seen, 1);
            assert_eq!(press(&mut window), None, "{seen}");
            let up = released(Key::K, COMMAND);
            window.fails(vec![up.clone(), key(Key::K, COMMAND)], seen, 1);
            assert_eq!(press(&mut window), None, "{seen}");

            for up in [up, Event::WindowFocused(false)] {
                window.fails(vec![up.clone()], seen, 1);
                assert_eq!(press(&mut window), Some(Press::Jump), "{seen}");
                // It goes up while the events wait, and the frame fails again.
                window.fails(vec![], seen, 1);
                window.fails(vec![up.clone()], seen, 2);
                assert_eq!(press(&mut window), Some(Press::Jump), "{seen}");
            }
        }
    }

    #[test]
    fn a_mouse_button_that_goes_up_around_a_failed_frame_is_up() {
        for seen in [false, true] {
            let mut window = Window::new(Holder::Nobody);
            let down = |window: &Window| window.ctx.input(|input| input.pointer.any_down());
            window.frame(vec![button(true)]);
            assert!(down(&window));
            window.fails(vec![button(false)], seen, 1);
            window.frame(vec![]);
            window.frame(vec![]);
            assert!(!down(&window), "{seen}");

            window.frame(vec![button(true)]);
            window.fails(vec![], seen, 1);
            window.fails(vec![button(false)], seen, 2);
            window.fails(vec![], seen, 3);
            window.frame(vec![]);
            window.frame(vec![]);
            assert!(!down(&window), "{seen}");
        }
    }

    /// Someone presses Enter in a dialog. It must not run a command in the
    /// terminal below it.
    #[test]
    fn what_someone_types_after_a_failed_frame_goes_into_the_dialog() {
        let mut window = Window::new(Holder::Terminal);
        window.dialog = true;
        window.fails(vec![], true, 1);
        let enter = vec![key(Key::Enter, Modifiers::NONE)];
        let frame = window.frame(enter);
        assert!(frame.left.is_empty(), "the terminal still has the keyboard");
        assert!(!terminal_types(&window.ctx));
        assert_eq!(window.frame(vec![]).left, [Key::Enter]);
    }

    /// Nothing can be clicked in the frame after a failed one.
    #[test]
    fn a_click_after_a_failed_frame_still_counts() {
        for dialog in [false, true] {
            let mut window = Window::new(Holder::Nobody);
            window.dialog = dialog;
            window.frame(vec![]);
            window.fails(vec![], true, 1);
            let first = window.frame(vec![button(true), button(false)]);
            assert!(!first.clicked);
            // A dialog covers the terminal.
            assert_eq!(window.frame(vec![]).clicked, !dialog);
        }
    }

    #[test]
    fn what_a_page_closes_with_escape_comes_first() {
        let mut window = Window::new(Holder::Field);
        window.menu = true;
        assert!(!window.escape());
        assert!(window.escape());
    }

    #[test]
    fn a_dialog_has_all_keys_and_a_held_key_counts_once() {
        let mut window = Window::new(Holder::Nobody);
        window.dialog = true;
        for _ in 0..3 {
            window.frame(vec![]);
        }
        assert_eq!(window.press(Key::K, COMMAND), None);
        assert_eq!(window.press(Key::G, Modifiers::ALT), None);
        assert!(!window.escape(), "it closes the dialog");
        let mut window = Window::new(Holder::Nobody);
        let held = || vec![key(Key::G, Modifiers::ALT)];
        assert_eq!(window.frame(held()).press, Some(Press::Geni));
        assert_eq!(window.frame(held()), Frame::default());
    }

    #[test]
    fn numbers_count_by_their_place_on_the_keyboard() {
        let mut window = Window::new(Holder::Nobody);
        let french = Event::Key {
            key: Key::Quote,
            physical_key: Some(Key::Num3),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::ALT,
        };
        let frame = window.frame(vec![french]);
        assert_eq!(frame.press, Some(Press::Go(Tab::Sessions)));
    }
}
