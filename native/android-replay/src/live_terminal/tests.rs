//! The page of a terminal with made-up screens, and the test in the place of
//! its worker.
use super::{
    commands::Delivery,
    panes::{Lines, Rendered},
    *,
};
use eframe::egui::{Event, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
use serde_json::{Value, json};
use togle_native_reach::TerminalPlace;
use togle_native_terminal::{Cell, Frame, Rgb, canvas::ScreenPlace, pages::terminal::STRIP};
use togle_session::{PaneOffer, Provider, SharedTerminalPane, TerminalLink, TerminalMarks, Wheel};

#[path = "tests/asks.rs"]
mod asks;
#[path = "tests/shells.rs"]
mod shells;

const COLUMNS: usize = 40;
const ROWS: usize = 50;
const HEIGHT: f32 = 560.;

fn pane(letter: &str) -> String {
    format!("pane/{}", letter.repeat(22))
}

/// An agent with two shells beside it.
fn agent(extra: Value) -> DeviceTask {
    let shell = |letter| json!({"id": pane(letter), "label": "Shell"});
    let mut row = json!({
        "key": "7", "title": "Checkout", "folder": "shop", "state": "idle", "agent": "Claude",
        "canRead": true, "mine": true, "remoteTerminal": true,
        "nativePanes": [shell("a"), shell("b")],
    });
    let fields = extra.as_object().unwrap().clone();
    row.as_object_mut().unwrap().extend(fields);
    serde_json::from_value(row).unwrap()
}

fn offer(letters: &[&str]) -> PaneOffer {
    let shell = |letter: &&str| SharedTerminalPane {
        id: pane(letter),
        label: "Shell".into(),
    };
    PaneOffer {
        master_ended: false,
        token: "t".repeat(22),
        panes: letters.iter().map(shell).collect(),
    }
}

/// Every row says which line it is.
fn screen(first: u64) -> Frame {
    let cell = |letter: char| Cell {
        style: Default::default(),
        text: letter.into(),
        foreground: Rgb(20, 20, 20),
        background: Rgb(255, 255, 255),
        selected: false,
    };
    let row = |number: u64| {
        let words = format!("line {number}");
        format!("{words:<COLUMNS$}").chars().map(cell).collect()
    };
    Frame {
        cursor: Some((0, ROWS as u16 - 1)),
        background: Rgb(255, 255, 255),
        rows: (first..first + ROWS as u64).map(row).collect(),
    }
}

/// A shell with these words on its first line, and the cursor after them.
fn shell(words: &str) -> Frame {
    let mut frame = screen(0);
    for (y, row) in frame.rows.iter_mut().enumerate() {
        let mut letters = words.chars().filter(|_| y == 0);
        for cell in row {
            cell.text = letters.next().map(String::from).unwrap_or_default();
        }
    }
    frame.cursor = Some((words.len() as u16, 0));
    frame
}

fn link(url: &str) -> TerminalMarks {
    TerminalMarks {
        links: vec![TerminalLink {
            row: 0,
            from: 0,
            to: 4,
            url: url.into(),
        }],
        ..Default::default()
    }
}

fn place(back: u32, wheel: Wheel) -> Option<ScreenPlace> {
    Some(ScreenPlace {
        scrolled: 1_000,
        kept: 1_000,
        back,
        wheel,
        ..ScreenPlace::default()
    })
}

/// What the app knows of the terminal, without a task or Geni beside it.
fn around(focus: Option<bool>) -> Around<'static> {
    Around {
        host: SessionHost {
            name: "Studio PC",
            server: false,
            names: None,
        },
        below: Below::Agents,
        geni: None,
        focus,
        task: None,
        ready: true,
    }
}

struct Page {
    ctx: egui::Context,
    time: f64,
    kept: KeptScreens,
    page: LiveTerminal,
    commands: Option<Receiver<Delivery>>,
    /// Someone types this with the next frame.
    keys: String,
    /// What the last frame showed.
    seen: Vec<String>,
    /// URLs handed to the platform, without starting a browser.
    opened: Vec<String>,
}

impl Page {
    fn open(kept: &KeptScreens, task: DeviceTask, pane: Option<String>) -> Self {
        let ctx = egui::Context::default();
        togle_native_terminal::theme::apply(&ctx);
        ctx.enable_accesskit();
        let page = LiveTerminal::new(kept.clone(), ctx.clone(), "pc".into(), task, pane);
        let mut page = Self {
            ctx,
            time: 0.,
            kept: kept.clone(),
            page,
            commands: None,
            keys: String::new(),
            seen: Vec::new(),
            opened: Vec::new(),
        };
        page.draw(Vec::new());
        page
    }

    /// Its device answered, and this test is the worker.
    fn connect(&mut self) {
        self.commands = self.page.input.take();
    }

    fn connected(kept: &KeptScreens) -> Self {
        let mut page = Self::open(kept, agent(json!({})), None);
        page.connect();
        page.live(1_000, place(0, Wheel::History));
        page
    }

    fn live(&mut self, first: u64, place: Option<ScreenPlace>) {
        self.answer(first, place, 0, offer(&["a", "b"]));
    }

    fn answer(&mut self, first: u64, place: Option<ScreenPlace>, history: u32, offer: PaneOffer) {
        self.page.shared.mailbox().result = Some(Ok(Rendered {
            pane: self.page.selected_pane(),
            frame: Some(screen(first)),
            marks: Default::default(),
            place,
            frame_taken: None,
            taken: None,
            instant: false,
            helps: false,
            history,
            yolo: None,
            usage: None,
            offer: Some(offer),
            agent_status: None,
        }));
        self.draw(Vec::new());
    }

    /// The shell shows these words, and has read so many of the typed bytes.
    fn prints(&mut self, words: &str, taken: u64) {
        self.page.shared.mailbox().result = Some(Ok(Rendered {
            pane: self.page.selected_pane(),
            frame: Some(shell(words)),
            marks: Default::default(),
            place: place(0, Wheel::History),
            frame_taken: Some(taken),
            taken: Some(taken),
            instant: true,
            helps: false,
            history: 0,
            yolo: None,
            usage: None,
            offer: Some(offer(&["a", "b"])),
            agent_status: None,
        }));
        self.draw(Vec::new());
    }

    /// A program that takes mouse clicks, with one line at the top.
    fn line(&mut self, text: &str, marks: TerminalMarks) {
        let mut frame = shell(text);
        frame.rows.truncate(1);
        self.page.shared.mailbox().publish(Rendered {
            pane: None,
            frame: Some(frame),
            marks,
            place: Some(ScreenPlace {
                wheel: Wheel::Mouse,
                mouse: Some(Wheel::Mouse),
                ..Default::default()
            }),
            frame_taken: None,
            taken: None,
            instant: true,
            helps: false,
            history: 0,
            yolo: None,
            usage: None,
            offer: self.page.offer.clone(),
            agent_status: None,
        });
        self.draw(Vec::new());
    }

    fn types(&mut self, keys: &str) {
        self.keys = keys.into();
        self.draw(Vec::new());
    }

    /// A shell that showed one letter. The next one shows before its answer.
    fn typing(kept: &KeptScreens) -> Self {
        let mut page = Self::connected(kept);
        page.prints("$ ", 0);
        page.types("l");
        page.prints("$ l", 1);
        page.types("s");
        assert!(page.shows("$ ls"), "{:?}", page.seen);
        page
    }

    /// Returns whether someone tapped the terminal.
    fn draw(&mut self, events: Vec<Event>) -> bool {
        self.time += 1. / 60.;
        assert!(!self.page.receive_screen());
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(390., HEIGHT))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (page, keys) = (&mut self.page, &mut self.keys);
        let mut tapped = false;
        let output = self.ctx.run(input, |ctx| {
            let panel = egui::CentralPanel::default().frame(egui::Frame::NONE);
            panel.show(ctx, |ui| {
                if page.requested_pane.is_some() {
                    page.select_requested_pane(ui);
                }
                let writable = page.writable();
                tapped |= page.terminal(ui, HEIGHT, writable);
                page.queue_input(&std::mem::take(keys));
                page.flush_input(ui, false);
            });
        });
        for command in output.platform_output.commands {
            if let egui::OutputCommand::OpenUrl(url) = command {
                self.opened.push(url.url);
            }
        }
        let update = output.platform_output.accesskit_update.unwrap();
        let words = |(_, node): &(_, egui::accesskit::Node)| {
            let words = node.label().or_else(|| node.value())?;
            Some(words.trim_end().to_owned())
        };
        self.seen = update.nodes.iter().filter_map(words).collect();
        tapped
    }

    fn shows(&self, words: &str) -> bool {
        self.seen.iter().any(|row| row == words)
    }

    fn touch(&mut self, at: Pos2, pressed: bool) -> bool {
        self.draw(vec![
            Event::PointerMoved(at),
            Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            },
        ])
    }

    fn tap(&mut self, at: Pos2) -> bool {
        let down = self.touch(at, true);
        self.touch(at, false) || down
    }

    /// A finger goes down by this much, or up below zero, and rests there.
    fn swipe(&mut self, by: f32) {
        let from = pos2(200., HEIGHT / 2. - by / 2.);
        self.touch(from, true);
        for step in 1..=10 {
            let at = from + vec2(0., by * step as f32 / 10.);
            self.draw(vec![Event::PointerMoved(at)]);
        }
        for _ in 0..20 {
            self.draw(Vec::new());
        }
        self.touch(from + vec2(0., by), false);
    }

    /// What the worker got since the last time. It is done with it at once.
    fn commands(&self) -> Vec<Message> {
        let commands = self.commands.as_ref().unwrap().try_iter();
        commands.map(|(message, _)| message).collect()
    }

    /// Takes the keys that went out. They have no answer as long as someone
    /// holds on to them.
    fn sent(&self) -> Vec<(String, Delivery)> {
        let commands = self.commands.as_ref().unwrap().try_iter();
        let keys = commands.map(|delivery| match &delivery.0 {
            Message::Keys { bytes, .. } => (bytes.clone(), delivery),
            _ => panic!("only keys"),
        });
        keys.collect()
    }

    fn put_away(self) -> KeptScreens {
        self.page.put_away();
        self.kept
    }

    /// The last screen of this terminal of the agent, if the phone has it.
    fn keeps(kept: &KeptScreens, pane: Option<String>) -> bool {
        let page = Self::open(kept, agent(json!({})), pane);
        !page.page.screen.is_empty()
    }
}

#[cfg(target_os = "android")]
mod hardware {
    use super::*;
    use egui::{Key, Modifiers};

    fn press(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// One frame of the whole page, with the header over it.
    struct Whole {
        nodes: Vec<egui::accesskit::Node>,
        action: Option<ViewAction>,
        /// The keyboard of the phone is open.
        types: bool,
    }

    impl Whole {
        fn draw(page: &mut Page, width: f32, focused: bool, events: Vec<Event>) -> Self {
            let android = winit::platform::android::activity::AndroidApp::default();
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, HEIGHT))),
                focused: true,
                events,
                ..Default::default()
            };
            let around = around(Some(focused));
            let mut action = None;
            let output = page.ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        action = page.page.show(ui, Clipboard(&android), &around);
                    });
            });
            let update = output.platform_output.accesskit_update.unwrap();
            Self {
                nodes: update.nodes.into_iter().map(|(_, node)| node).collect(),
                action,
                types: output.platform_output.ime.is_some(),
            }
        }

        /// Where the things with this name are.
        fn places(&self, name: &str) -> impl Iterator<Item = Rect> {
            let named = move |node: &&egui::accesskit::Node| {
                node.label() == Some(name) || node.value() == Some(name)
            };
            let places = self.nodes.iter().filter(named);
            places.filter_map(|node| node.bounds()).map(|at| {
                let from = pos2(at.x0 as f32, at.y0 as f32);
                Rect::from_min_max(from, pos2(at.x1 as f32, at.y1 as f32))
            })
        }

        fn place(&self, name: &str) -> Option<Rect> {
            self.places(name).next()
        }

        /// A finger presses the first thing with this name.
        fn press(page: &mut Page, name: &str) -> Self {
            Self::draw(page, 390., false, Vec::new());
            let whole = Self::draw(page, 390., false, Vec::new());
            let at = whole.place(name).unwrap_or_else(|| panic!("no {name}"));
            let button = |pressed| Event::PointerButton {
                pos: at.center(),
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let down = vec![Event::PointerMoved(at.center()), button(true)];
            Self::draw(page, 390., false, down);
            let up = vec![button(false), Event::PointerGone];
            let action = Self::draw(page, 390., false, up).action;
            Self {
                action,
                ..Self::draw(page, 390., false, Vec::new())
            }
        }
    }

    /// As in the design: the terminals stand over the screen, and YOLO below
    /// it with what a finger needs. Nothing stands between the header and them.
    #[test]
    fn the_terminals_stand_over_the_screen_and_the_tools_below_it() {
        for width in [320., 360., 390., 412.] {
            let mut page = Page::connected(&KeptScreens::default());
            for focused in [false, true] {
                Whole::draw(&mut page, width, focused, Vec::new());
                let whole = Whole::draw(&mut page, width, focused, Vec::new());
                let place = |name: &str| {
                    let place = whole.place(name);
                    place.unwrap_or_else(|| panic!("{name} at {width}"))
                };
                let header = place("Back to list").bottom();
                // The header has the name of the agent as well.
                let below = |name: &str| {
                    let mut places = whole.places(name);
                    let tab = places.find(|place| place.top() >= header - 1.);
                    tab.unwrap_or_else(|| panic!("{name} at {width}"))
                };
                for name in ["Claude Code", "New shell tab", "Find in terminal"] {
                    let tab = below(name);
                    assert!(tab.bottom() <= header + 20. + STRIP, "{name}: {tab:?}");
                    assert!(tab.right() <= width, "{width}: {name} {tab:?}");
                }
                let row = [
                    "Connected",
                    "YOLO off",
                    "Chat",
                    "Select",
                    "Paste",
                    "Open keyboard",
                ];
                let row = row.map(place);
                for tool in &row {
                    assert!(tool.top() >= HEIGHT - FOOT - 5., "{width}: {tool:?}");
                    assert!(tool.right() <= width, "{width}: {tool:?}");
                }
                for (before, after) in row.iter().zip(&row[1..]) {
                    assert!(before.right() <= after.left() + 0.5, "{width}: {row:?}");
                }
            }
        }
    }

    #[test]
    fn the_keys_take_the_place_of_the_line_and_bring_paste_along() {
        let mut page = Page::connected(&KeptScreens::default());
        let whole = Whole::press(&mut page, "Open keyboard");
        assert!(whole.types && page.page.keys.active);
        for gone in ["Open keyboard", "YOLO off", "Select"] {
            assert!(whole.place(gone).is_none(), "{gone}");
        }
        assert!(whole.place("Claude Code").is_some());
        for there in ["Escape", "Paste", "Stop typing"] {
            let place = whole.place(there).unwrap_or_else(|| panic!("no {there}"));
            assert!(place.top() >= HEIGHT - FOOT - 1., "{there}: {place:?}");
        }
        let whole = Whole::press(&mut page, "Stop typing");
        assert!(!whole.types && whole.place("YOLO off").is_some());
        assert!(page.commands().is_empty());
    }

    #[test]
    fn select_offers_copy_and_cancel_until_it_ends() {
        let mut page = Page::connected(&KeptScreens::default());
        let whole = Whole::press(&mut page, "Select");
        assert!(page.page.marking.is_some());
        assert!(whole.place("Copy").is_some() && whole.place("YOLO off").is_none());
        let whole = Whole::press(&mut page, "Cancel");
        assert!(page.page.marking.is_none() && whole.place("YOLO off").is_some());
    }

    #[test]
    fn chat_opens_from_the_line_below_the_terminal() {
        let mut page = Page::connected(&KeptScreens::default());
        let whole = Whole::press(&mut page, "Chat");
        assert!(matches!(whole.action, Some(ViewAction::Chat)));
    }

    #[test]
    fn a_shell_closes_from_its_own_tab_while_another_one_shows() {
        let mut page = Page::connected(&KeptScreens::default());
        Whole::press(&mut page, "Close Shell");
        assert!(matches!(page.commands().as_slice(),
            [Message::Edit { pane: None, close: Some(id), .. }] if id == &pane("a")));
        // Its computer has not answered, so nothing else changes meanwhile.
        assert!(page.page.editing);
        Whole::press(&mut page, "Shell");
        Whole::press(&mut page, "New shell tab");
        assert!(page.commands().is_empty() && page.page.selected == 0);
    }

    #[test]
    fn a_shell_has_no_yolo_and_an_open_question_closes_with_it() {
        let mut page = Page::connected(&KeptScreens::default());
        let whole = Whole::press(&mut page, "YOLO off");
        assert!(page.page.yolo_control.is_open() && whole.place("YOLO mode").is_some());
        page.page.requested_pane = Some(Some(pane("a")));
        Whole::draw(&mut page, 390., false, Vec::new());
        assert!(!page.page.yolo_control.is_open());
        page.live(2_000, None);
        let whole = Whole::draw(&mut page, 390., false, Vec::new());
        assert!(whole.place("YOLO off").is_none() && whole.place("Connected").is_some());
    }

    fn letter() -> Vec<Event> {
        vec![press(Key::A, Modifiers::NONE), Event::Text("a".into())]
    }

    // Exercise the same keyboard, focus, tab and delivery code as the page.
    // No Android activity is available in a standalone test executable.
    fn input(page: &mut Page, events: Vec<Event>) -> bool {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(390., HEIGHT))),
            events,
            ..Default::default()
        };
        let output = page.ctx.run(input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let p = &mut page.page;
                    p.tabs(ui);
                    let tap = p.terminal(ui, HEIGHT - STRIP - FOOT, p.writable());
                    p.wants_keys |= tap;
                    p.keyboard(ui, false, || panic!("unexpected paste"));
                    p.flush_input(ui, false);
                });
        });
        output.platform_output.ime.is_some()
    }

    #[test]
    fn first_physical_keys_reach_the_agent_once_without_the_screen_keyboard() {
        let mut page = Page::connected(&KeptScreens::default());
        assert!(!input(&mut page, letter()));
        assert!(!page.page.keys.active);
        assert!(matches!(page.commands().as_slice(),
            [Message::Keys { pane: None, bytes }] if bytes == "a"));
        assert!(!input(&mut page, Vec::new()));
        assert!(page.commands().is_empty());
        let keys = vec![
            press(Key::ArrowLeft, Modifiers::NONE),
            press(Key::C, Modifiers::CTRL),
            press(Key::Tab, Modifiers::SHIFT),
            press(Key::Enter, Modifiers::NONE),
        ];
        assert!(!input(&mut page, keys));
        assert!(matches!(page.commands().as_slice(),
            [Message::Keys { pane: None, bytes }] if bytes == "\x1b[D\x03\x1b[Z\r"));

        let at = pos2(90., 180.);
        let touch = |pressed| {
            vec![
                Event::PointerMoved(at),
                Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        assert!(!input(&mut page, touch(true)));
        assert!(input(&mut page, touch(false)));
        assert!(page.page.keys.active);
        assert!(input(&mut page, letter()));
        assert!(matches!(page.commands().as_slice(),
            [Message::Keys { pane: None, bytes }] if bytes == "a"));
        assert!(input(&mut page, vec![Event::Text("語".into())]));
        assert!(matches!(page.commands().as_slice(),
            [Message::Keys { pane: None, bytes }] if bytes == "語"));
    }

    /// The focus button takes away what stands around the terminal, and the
    /// same button brings it back. Someone who types goes on typing.
    #[test]
    fn the_focus_button_leaves_the_keyboard_open() {
        let mut page = Page::connected(&KeptScreens::default());
        page.page.keys.active = true;
        let mut focused = false;
        // Returns where the button is, whether the keyboard is open and
        // whether someone pressed the button.
        let show = |page: &mut Page, focused: bool, events: Vec<Event>| {
            let whole = Whole::draw(page, 390., focused, events);
            let name = ["Focus terminal", "Leave focus mode"][usize::from(focused)];
            let at = whole.place(name).unwrap().center();
            let pressed = matches!(whole.action, Some(ViewAction::Leave(Press::Focus)));
            (at, whole.types, pressed)
        };
        for turn in 0..2 {
            show(&mut page, focused, Vec::new());
            let (at, open, _) = show(&mut page, focused, letter());
            assert!(open && page.commands().len() == 1, "before press {turn}");
            for down in [true, false] {
                let press = Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed: down,
                    modifiers: Modifiers::NONE,
                };
                let events = vec![Event::PointerMoved(at), press];
                let (_, open, pressed) = show(&mut page, focused, events);
                assert_eq!((open, pressed), (true, !down), "press {turn}");
            }
            focused = !focused;
            let (_, open, _) = show(&mut page, focused, vec![Event::PointerGone]);
            assert!(open && page.commands().is_empty(), "after press {turn}");
            show(&mut page, focused, letter());
            assert!(matches!(page.commands().as_slice(),
                [Message::Keys { pane: None, bytes }] if bytes == "a"));
        }
    }

    #[test]
    fn an_editor_a_sheet_and_a_pane_switch_never_leak_input_into_the_terminal() {
        let mut page = Page::connected(&KeptScreens::default());
        input(
            &mut page,
            vec![
                Event::Text("other editor".into()),
                Event::Paste("paste".into()),
            ],
        );
        let other = egui::Id::new("chat composer");
        page.ctx.memory_mut(|memory| memory.request_focus(other));
        input(&mut page, letter());
        page.ctx.memory_mut(|memory| memory.surrender_focus(other));
        page.page.details = true;
        input(&mut page, letter());
        page.page.details = false;
        page.page.task.remote_terminal = false;
        input(&mut page, letter());
        page.page.task.remote_terminal = true;
        page.page.history = 8;
        input(&mut page, letter());
        page.page.history = 0;
        page.page.editing = true;
        input(&mut page, letter());
        page.page.editing = false;
        page.page.requested_pane = Some(Some(pane("b")));
        input(&mut page, letter());
        assert!(page.commands().is_empty());

        page.draw(Vec::new());
        assert!(matches!(page.commands().as_slice(),
            [Message::Select(Some(id))] if id == &pane("b")));
        input(&mut page, letter());
        assert!(page.commands().is_empty(), "the split has not answered yet");
        page.live(2_000, None);
        input(&mut page, letter());
        assert!(matches!(page.commands().as_slice(),
            [Message::Keys { pane: Some(id), bytes }] if id == &pane("b") && bytes == "a"));
        page.page.failed("Disconnected".into());
        input(&mut page, letter());
        assert!(page.commands().is_empty());
    }

    #[test]
    fn an_open_popup_blocks_the_hardware_keyboard_even_after_a_tap() {
        let mut page = Page::connected(&KeptScreens::default());
        page.page.wants_keys = true;
        assert!(input(&mut page, Vec::new()));
        egui::Popup::open_id(&page.ctx, egui::Id::new("options"));
        assert!(!input(&mut page, letter()));
        assert!(!page.page.keys.active);
        assert!(page.commands().is_empty());
    }

    /// The frame after the sheet failed before it drew the sheet again.
    #[test]
    fn letters_after_a_failed_frame_stay_out_of_the_terminal_below_a_sheet() {
        use togle_native_terminal::view::{pass_begins, pass_is_whole};

        let mut page = Page::connected(&KeptScreens::default());
        page.page.wants_keys = true;
        assert!(input(&mut page, Vec::new()));
        let ctx = page.ctx.clone();
        let _ = ctx.run(RawInput::default(), |ctx| {
            let sheet = egui::Modal::new(egui::Id::new("a sheet"));
            sheet.show(ctx, |ui| ui.allocate_space(vec2(9., 9.)));
        });
        pass_begins(&ctx);
        let _ = ctx.run(RawInput::default(), |_| {});
        assert!(!input(&mut page, letter()));
        assert!(!page.page.keys.active && page.commands().is_empty());
        pass_is_whole(&ctx);
        input(&mut page, letter());
        assert_eq!(page.commands().len(), 1);
    }

    #[test]
    fn typing_during_navigation_does_not_write_to_either_tab() {
        let mut page = Page::connected(&KeptScreens::default());
        input(&mut page, Vec::new());
        for pressed in [true, false] {
            let mut events = letter();
            events.push(Event::PointerButton {
                pos: pos2(130., STRIP / 2.),
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            input(&mut page, events);
        }
        assert_eq!(page.page.requested_pane, Some(Some(pane("a"))));
        assert!(
            !page
                .commands()
                .iter()
                .any(|m| matches!(m, Message::Keys { .. }))
        );
    }
}

#[test]
fn the_last_screen_is_there_until_the_live_one_comes() {
    let kept = KeptScreens::default();
    let first = Page::open(&kept, agent(json!({})), None);
    assert!(first.shows("Opening terminal…"));
    assert!(first.page.waits() && !first.page.writable());
    drop(first);

    let page = Page::connected(&kept);
    assert!(page.shows("line 1049") && page.page.writable());
    let kept = page.put_away();

    let mut page = Page::open(&kept, agent(json!({})), None);
    assert!(page.shows("line 1049"), "without a word from its device");
    assert!(!page.shows("Opening terminal…"));
    assert!(page.page.waits() && !page.page.writable());
    page.swipe(100.);
    assert!(page.page.worker.idle(), "nothing goes to the host");
    page.connect();
    assert!(!page.page.writable(), "the host did not answer yet");
    page.live(1_010, place(0, Wheel::History));
    assert!(page.page.writable());
}

#[test]
fn a_new_connection_moves_nobody_who_reads_further_up() {
    let kept = KeptScreens::default();
    let mut page = Page::connected(&kept);
    page.swipe(200.);
    let reads = |page: &Page| page.shows("line 1015") && !page.shows("line 1049");
    assert!(reads(&page), "{:?}", page.seen);
    page.page.failed("The connection closed.".into());
    page.page.stay();
    let kept = page.put_away();

    let mut page = Page::open(&kept, agent(json!({})), None);
    assert!(reads(&page), "{:?}", page.seen);
    page.connect();
    page.live(1_000, place(0, Wheel::History));
    assert!(page.page.writable());
    assert!(reads(&page), "{:?}", page.seen);
}

#[test]
fn another_tab_is_there_at_once() {
    let mut page = Page::connected(&KeptScreens::default());
    page.page.requested_pane = Some(Some(pane("b")));
    page.draw(Vec::new());
    assert!(matches!(
        page.commands().as_slice(),
        [Message::Select(Some(id))] if *id == pane("b")
    ));
    assert_eq!(page.page.selected, 2);
    assert!(page.shows("Opening terminal…") && !page.page.writable());
    page.live(2_000, None);
    assert!(page.shows("line 2049") && page.page.writable());

    page.page.requested_pane = Some(None);
    page.draw(Vec::new());
    assert!(page.shows("line 1049"), "the last screen of the agent");
    assert!(!page.page.writable(), "its keys would go to the shell");
    page.page.requested_pane = Some(Some(pane("b")));
    page.draw(Vec::new());
    assert!(page.shows("line 2049"));
}

#[test]
fn a_page_without_a_connection_still_shows_every_last_screen() {
    let mut page = Page::connected(&KeptScreens::default());
    page.page.requested_pane = Some(Some(pane("a")));
    page.draw(Vec::new());
    page.live(2_000, None);
    page.commands();
    page.page.shared.mailbox().result = Some(Err("The device is offline.".into()));
    page.draw(Vec::new());
    assert!(page.shows("line 2049") && !page.page.writable());
    page.page.requested_pane = Some(None);
    page.draw(Vec::new());
    assert!(page.shows("line 1049"));
    assert!(page.commands().is_empty());
    assert_eq!(page.page.error.as_deref(), Some("The device is offline."));
    assert!(!page.page.matches("pc", "7"), "the next tap connects again");
}

#[test]
fn a_terminal_that_is_not_shared_any_more_is_forgotten() {
    let mut page = Page::connected(&KeptScreens::default());
    page.page.requested_pane = Some(Some(pane("a")));
    page.draw(Vec::new());
    page.live(2_000, None);
    let mut mailbox = page.page.shared.mailbox();
    mailbox.denied = true;
    mailbox.result = Some(Err("This phone may not open the terminal.".into()));
    drop(mailbox);
    page.draw(Vec::new());
    assert!(page.page.screen.is_empty());
    assert!(!page.shows("line 2049") && !page.shows("Opening terminal…"));
    let kept = page.put_away();
    assert!(!Page::keeps(&kept, None) && !Page::keeps(&kept, Some(pane("a"))));
}

#[test]
fn withdrawal_while_hidden_or_after_close_cannot_restore_any_cached_pane() {
    for already_closed in [false, true] {
        let kept = KeptScreens::default();
        let mut page = Page::connected(&kept);
        page.page.requested_pane = Some(Some(pane("a")));
        page.draw(Vec::new());
        page.live(2_000, None);
        page.page.hide();
        let worker = page.page.shared.clone();
        let mut hidden = Some(page);
        if already_closed {
            hidden.take().unwrap().put_away();
        }
        worker.withdraw(&kept, "pc", "7", Some("No longer shared.".into()));
        // No intervening UI pass to consume the worker's final mailbox.
        drop(hidden);
        assert!(!Page::keeps(&kept, None));
        assert!(!Page::keeps(&kept, Some(pane("a"))));
    }
}

#[test]
fn a_late_denial_blanks_an_already_reopened_page_until_its_own_host_answers() {
    let kept = KeptScreens::default();
    let first = Page::connected(&kept);
    let worker = first.page.shared.clone();
    first.put_away();
    let mut waiting = Page::open(&kept, agent(json!({})), None);
    assert!(waiting.shows("line 1049"));
    worker.withdraw(&kept, "pc", "7", Some("No longer shared.".into()));
    waiting.draw(Vec::new());
    assert!(!waiting.shows("line 1049"));
    assert!(waiting.page.screen.is_empty() && !waiting.page.writable());
    waiting.connect();
    waiting.live(2_000, None);
    assert!(waiting.shows("line 2049") && waiting.page.writable());
    assert!(Page::keeps(&waiting.put_away(), None));
}

#[test]
fn a_hidden_terminal_forgets_a_denial_before_a_reopen_and_keeps_chat_online() {
    let mut page = Page::typing(&KeptScreens::default());
    page.page.hide();
    page.page.shared.mailbox().lines = Some(Lines {
        pane: None,
        page: place(24, Wheel::History).map(|at| (screen(976), at, Default::default())),
    });
    page.page
        .shared
        .withdraw(&page.kept, "pc", "7", Some("No longer shared.".into()));
    assert!(!page.page.receive_hidden());
    assert!(page.page.shared.mailbox().lines.is_none());
    assert!(page.page.screen.is_empty());
    assert!(!page.page.writable());
    assert!(page.page.take_status().is_none());
    assert!(!Page::keeps(&page.put_away(), None));
}

#[test]
fn chat_follows_a_hidden_agent_without_consuming_its_new_screen() {
    use togle_session::AgentStatus;
    let mut page = Page::connected(&KeptScreens::default());
    page.page.hide();
    let frame = screen(2_000);
    let pixels = frame.rows[0].as_ptr();
    page.page.shared.mailbox().publish(Rendered {
        pane: None,
        frame: Some(frame),
        marks: Default::default(),
        place: None,
        frame_taken: None,
        taken: None,
        instant: true,
        helps: false,
        history: 0,
        yolo: None,
        usage: None,
        offer: Some(offer(&["a", "b"])),
        agent_status: Some(AgentStatus::Working),
    });
    assert!(!page.page.receive_hidden());
    assert_eq!(page.page.take_status(), Some(AgentStatus::Working));
    assert!(!page.page.receive_hidden());
    assert_eq!(page.page.take_status(), None);
    page.page.keep_view(true);
    page.draw(Vec::new());
    assert_eq!(
        page.page.screen.received().unwrap().rows[0].as_ptr(),
        pixels
    );
    assert!(page.shows("line 2049"));
    assert_eq!(page.page.take_status(), None);
    page.page.hide();
    page.page.shared.withdraw(&page.kept, "pc", "7", None);
    assert!(page.page.receive_hidden());
    assert_eq!(page.page.take_status(), Some(AgentStatus::Stopped));
    assert!(!Page::keeps(&page.put_away(), None));
}

#[test]
fn a_closed_tab_is_forgotten_and_leads_to_the_agent() {
    let mut page = Page::connected(&KeptScreens::default());
    for (letter, first) in [("a", 2_000), ("b", 3_000)] {
        page.page.requested_pane = Some(Some(pane(letter)));
        page.draw(Vec::new());
        page.live(first, None);
    }
    page.page.shared.mailbox().closed.push(pane("b"));
    page.draw(Vec::new());
    assert_eq!(page.page.selected_pane(), None);
    assert!(page.shows("line 1049") && !page.page.writable());
    // Someone closed the other one on the computer.
    page.answer(1_000, None, 0, offer(&[]));
    assert!(page.page.panes.is_empty() && page.page.writable());
    let kept = page.put_away();
    assert!(!Page::keeps(&kept, Some(pane("a"))));
    assert!(!Page::keeps(&kept, Some(pane("b"))));
    assert!(Page::keeps(&kept, None));
}

#[test]
fn an_agent_that_ended_leaves_nothing_behind() {
    let mut page = Page::connected(&KeptScreens::default());
    page.page.shared.mailbox().master_closed = true;
    assert!(page.page.receive_screen());
    let kept = page.put_away();
    assert!(!Page::keeps(&kept, None));
}

#[test]
fn a_status_only_update_keeps_the_screen_and_pending_local_edit() {
    use togle_session::AgentStatus::*;
    let mut page = Page::typing(&KeptScreens::default());
    let host = page.page.screen.received().unwrap().rows[0].as_ptr();
    let update = |status| Rendered {
        pane: None,
        frame: None,
        marks: Default::default(),
        place: None,
        frame_taken: None,
        taken: Some(1),
        instant: true,
        helps: false,
        history: 0,
        yolo: None,
        usage: None,
        offer: Some(offer(&["a", "b"])),
        agent_status: Some(status),
    };
    for status in [Working, Waiting, Working, Ready, Failed] {
        page.page.shared.mailbox().publish(update(status));
        page.draw(Vec::new());
        assert_eq!(page.page.take_status(), Some(status));
        assert_eq!(page.page.take_status(), None);
        assert_eq!(page.page.task.standing().state, status.as_str());
        assert_eq!(host, page.page.screen.received().unwrap().rows[0].as_ptr());
        assert!(page.shows("$ ls"));
    }
    let mut stale = update(Working);
    stale.pane = Some(pane("b"));
    page.page.shared.mailbox().publish(stale);
    page.draw(Vec::new());
    assert_eq!(page.page.take_status(), None);
    assert_eq!(page.page.task.standing().state, "failed");
    assert!(page.shows("$ ls"));
}

#[test]
fn a_quick_receipt_never_overwrites_an_unpainted_screen_or_crosses_tabs() {
    let mut queued = panes::Mailbox::default();
    let update = |frame| Rendered {
        pane: None,
        frame,
        marks: Default::default(),
        place: place(0, Wheel::History),
        frame_taken: None,
        taken: Some(1),
        instant: true,
        helps: false,
        history: 0,
        yolo: None,
        usage: None,
        offer: None,
        agent_status: None,
    };
    let frame = screen(1_000);
    let host = frame.rows[0].as_ptr();
    queued.publish(Rendered {
        marks: link("https://example.org/docs"),
        frame_taken: Some(1),
        ..update(Some(frame))
    });
    queued.publish(Rendered {
        taken: Some(2),
        ..update(None)
    });
    let latest = queued.result.as_ref().unwrap().as_ref().unwrap();
    assert_eq!(latest.taken, Some(2));
    assert_eq!(latest.frame_taken, Some(1));
    assert_eq!(latest.marks, link("https://example.org/docs"));
    assert_eq!(latest.frame.as_ref().unwrap().rows[0].as_ptr(), host);
    queued.publish(Rendered {
        pane: Some(pane("a")),
        ..update(None)
    });
    let other = queued.result.unwrap().unwrap();
    assert!(other.frame.is_none() && other.marks.links.is_empty());
    assert_eq!(other.frame_taken, None);
}

/// A receipt of a host that looked again. With a count for the screen it says
/// that the last one still stands.
fn receipt(frame_taken: Option<u64>, taken: u64) -> Rendered {
    Rendered {
        pane: None,
        frame: None,
        marks: Default::default(),
        place: None,
        frame_taken,
        taken: Some(taken),
        instant: true,
        helps: false,
        history: 0,
        yolo: None,
        usage: None,
        offer: Some(offer(&["a", "b"])),
        agent_status: None,
    }
}

#[test]
fn the_word_that_a_screen_still_stands_waits_for_the_page() {
    let mut queued = panes::Mailbox::default();
    let count = |queued: &panes::Mailbox| {
        let latest = queued.result.as_ref().unwrap().as_ref().unwrap();
        (latest.frame.is_some(), latest.frame_taken, latest.taken)
    };
    queued.publish(receipt(Some(2), 2));
    queued.publish(receipt(Some(3), 3));
    queued.publish(receipt(None, 4));
    assert_eq!(count(&queued), (false, Some(3), Some(4)));
    // A screen that nobody has painted keeps its own count.
    queued.publish(Rendered {
        frame: Some(screen(1_000)),
        ..receipt(Some(4), 4)
    });
    queued.publish(receipt(Some(5), 5));
    assert_eq!(count(&queued), (true, Some(4), Some(5)));
}

#[test]
fn a_known_prompt_shows_the_next_command_once_its_screen_stands() {
    for still in [true, false] {
        let mut page = Page::connected(&KeptScreens::default());
        page.prints("me@pc:~$ ", 0);
        page.types("l");
        assert!(!page.shows("me@pc:~$ l"));
        page.prints("me@pc:~$ l", 1);
        page.types("\r");
        // The next prompt comes too early to count Enter.
        page.prints("me@pc:~$ ", 1);
        let next = receipt(still.then_some(2), 2);
        page.page.shared.mailbox().publish(next);
        page.draw(Vec::new());
        page.types("p");
        assert_eq!(page.shows("me@pc:~$ p"), still, "{:?}", page.seen);
    }
}

#[test]
fn a_burst_stays_in_the_mobile_prompt_as_the_host_draws_one_letter_at_a_time() {
    let mut page = Page::typing(&KeptScreens::default());
    page.types(" -la");
    let wanted = "$ ls -la";
    assert!(page.shows(wanted));
    for (text, count) in [
        ("$ ls", 2),
        ("$ l", 2),
        ("$ ls ", 3),
        ("$ ls -", 4),
        ("$ ls -l", 5),
        (wanted, 6),
    ] {
        let update = |frame, frame_taken, taken| Rendered {
            pane: None,
            frame,
            marks: Default::default(),
            place: place(0, Wheel::History),
            frame_taken,
            taken: Some(taken),
            instant: true,
            helps: false,
            history: 0,
            yolo: None,
            usage: None,
            offer: Some(offer(&["a", "b"])),
            agent_status: None,
        };
        {
            let mut mailbox = page.page.shared.mailbox();
            mailbox.publish(update(Some(shell(text)), Some(count), count));
            mailbox.publish(update(None, None, 6));
        }
        page.draw(Vec::new());
        assert!(page.shows(wanted), "after {text:?}: {:?}", page.seen);
    }
    assert!(!page.page.typed.shows);
}

#[test]
fn a_letter_shows_at_once_and_goes_out_without_waiting() {
    let mut page = Page::typing(&KeptScreens::default());
    let first = page.sent();
    page.types(" -a");
    assert!(page.shows("$ ls -a"));
    let second = page.sent();
    let words = |sent: &[(String, Delivery)]| -> Vec<String> {
        sent.iter().map(|(keys, _)| keys.clone()).collect()
    };
    assert_eq!(words(&first), ["l", "s"]);
    assert_eq!(words(&second), [" -a"], "with the frame that has it");
    assert!(!page.page.can_leave(), "the host does not have them yet");
    drop((first, second));
    assert!(page.page.can_leave());
    page.prints("$ ls -a", 5);
    assert!(page.shows("$ ls -a"));
}

#[test]
fn keys_that_the_host_turned_away_leave_the_screen_again() {
    let mut page = Page::typing(&KeptScreens::default());
    page.page.shared.mailbox().refused = true;
    page.draw(Vec::new());
    assert!(page.shows("$ l") && !page.shows("$ ls"));
    // The connection breaks. What was typed since never got there.
    let mut page = Page::typing(&KeptScreens::default());
    page.page.shared.mailbox().result = Some(Err("The device is offline.".into()));
    page.draw(Vec::new());
    assert!(page.shows("$ l") && !page.shows("$ ls"));
}

#[test]
fn a_terminal_is_kept_as_its_host_showed_it() {
    let kept = KeptScreens::default();
    let mut page = Page::typing(&kept);
    page.page.requested_pane = Some(Some(pane("a")));
    page.draw(Vec::new());
    page.prints("$ ", 0);
    page.page.requested_pane = Some(None);
    page.draw(Vec::new());
    assert!(page.shows("$ l") && !page.shows("$ ls"));
    let kept = Page::typing(&page.put_away()).put_away();
    let page = Page::open(&kept, agent(json!({})), None);
    assert!(page.shows("$ l") && !page.shows("$ ls"));
}

#[test]
fn a_forgotten_terminal_does_not_come_back_with_what_was_typed() {
    let mut page = Page::typing(&KeptScreens::default());
    let mut mailbox = page.page.shared.mailbox();
    mailbox.denied = true;
    mailbox.result = Some(Err("This phone may not open the terminal.".into()));
    drop(mailbox);
    page.draw(Vec::new());
    assert!(page.page.screen.is_empty());
    assert!(!Page::keeps(&page.put_away(), None));

    let mut page = Page::connected(&KeptScreens::default());
    page.page.requested_pane = Some(Some(pane("b")));
    page.draw(Vec::new());
    page.prints("$ ", 0);
    page.types("l");
    page.prints("$ l", 1);
    page.types("s");
    page.page.shared.mailbox().closed.push(pane("b"));
    page.draw(Vec::new());
    assert!(page.shows("line 1049"));
    assert!(!Page::keeps(&page.put_away(), Some(pane("b"))));
}

#[test]
fn earlier_lines_come_while_the_terminal_stays_free() {
    let mut page = Page::connected(&KeptScreens::default());
    page.swipe(200.);
    let commands = page.commands();
    let [Message::Lines { pane: None, load }] = commands.as_slice() else {
        panic!("the lines above the live screen, once");
    };
    let rows = load.rows;
    assert!(page.page.worker.idle() && page.page.writable());
    // The answer for another tab is not for this page.
    let first = 1_000 - u64::from(rows);
    let lines = |pane| Lines {
        pane,
        page: place(rows, Wheel::History).map(|at| (screen(first), at, Default::default())),
    };
    page.page.shared.mailbox().lines = Some(lines(Some(pane("a"))));
    page.swipe(300.);
    assert!(!page.shows("line 985"));
    page.page.shared.mailbox().lines = Some(lines(None));
    page.draw(Vec::new());
    page.swipe(300.);
    assert!(page.shows("line 985"));
    assert!(page.shows("Jump to latest"));
}

#[test]
fn an_agent_of_an_older_host_takes_the_swipes() {
    let old = |agent, above| worker::place(None, above, agent);
    let (claude, codex) = (Some(Provider::Claude), Some(Provider::Codex));
    assert_eq!(old(codex, Some(0)).unwrap().wheel, Wheel::Codex);
    assert_eq!(old(codex, Some(0)).unwrap().mouse, None);
    // Its lines are above the screen, it is a shell, or the host is too old
    // to count them.
    assert_eq!(old(claude, Some(380)), None);
    assert_eq!(old(None, Some(0)), None);
    assert_eq!(old(claude, None), None);
    // A newer host says who takes them.
    let new = |agent, wheel| {
        let at = TerminalPlace {
            scrolled: 900,
            kept: 400,
            back: 30,
            wheel,
            drawing: None,
        };
        let at = worker::place(Some(at), None, agent).unwrap();
        assert_eq!(at.mouse, (wheel == Wheel::Mouse).then_some(Wheel::Mouse));
        (at.scrolled, at.kept, at.back, at.wheel)
    };
    assert_eq!(new(claude, Wheel::Mouse), (900, 400, 30, Wheel::Claude));
    assert_eq!(new(codex, Wheel::Mouse).3, Wheel::Codex);
    assert_eq!(new(codex, Wheel::History).3, Wheel::History);
    assert_eq!(new(None, Wheel::Arrows).3, Wheel::Arrows);

    let mut page = Page::connected(&KeptScreens::default());
    page.live(1_000, old(claude, Some(0)));
    page.swipe(385.);
    page.swipe(300.);
    let commands = page.commands();
    assert!(!commands.is_empty());
    for command in commands {
        let Message::Keys { pane: None, bytes } = command else {
            panic!("only keys for the agent");
        };
        assert!(bytes.starts_with("\x1b[<64;"), "{bytes:?}");
    }
}

#[test]
fn an_arrow_keeps_its_escape_sequence_after_a_large_paste() {
    let mut page = Page::connected(&KeptScreens::default());
    page.page.typed.instant = true;
    let text = "a".repeat(MAX_TERMINAL_WRITE - 2);
    page.page.queue_input(&text);
    page.types("\x1b[A");
    let keys: Vec<_> = page.sent().into_iter().map(|(bytes, _)| bytes).collect();
    assert_eq!(keys, [text, "\x1b[A".to_owned()]);
}

#[test]
fn tapping_a_link_opens_it_on_the_phone_instead_of_clicking_the_program() {
    let mut page = Page::connected(&KeptScreens::default());
    page.page.keys.active = true;
    let at = pos2(13., TOP + 8.);
    let url = "https://example.org/docs";
    page.line("Docs", link(url));
    assert!(page.opened.is_empty());
    assert!(!page.tap(at));
    assert_eq!(page.opened, [url]);
    assert!(page.commands().is_empty());

    // Redrawing the same letters without OSC 8 removes the old target.
    page.line("Docs", Default::default());
    assert!(!page.tap(at));
    assert_eq!(page.opened, [url]);
    assert!(matches!(page.commands().as_slice(), [Message::Keys { .. }]));
}

#[test]
fn a_read_only_terminal_opens_web_addresses_and_ignores_non_web_targets() {
    let mut page = Page::open(
        &KeptScreens::default(),
        agent(json!({"nativePanes": null})),
        None,
    );
    page.connect();
    let at = pos2(13., TOP + 8.);
    let url = "https://example.org/path?q=phone";
    page.line(url, Default::default());
    assert!(!page.page.writable());
    assert!(!page.tap(at));
    assert_eq!(page.opened, [url]);

    page.line("Docs", link("file:///private/data"));
    page.tap(at);
    assert_eq!(page.opened, [url]);
    assert!(page.commands().is_empty());
}

#[test]
fn dismissing_the_keyboard_makes_the_next_tap_reopen_it_without_clicking() {
    use togle_native_terminal::ui::{Edges, set_edges};
    let mut page = Page::connected(&KeptScreens::default());
    page.page.keys.active = true;
    page.live(
        1_000,
        Some(ScreenPlace {
            wheel: Wheel::Mouse,
            mouse: Some(Wheel::Mouse),
            ..Default::default()
        }),
    );
    let at = pos2(13., 320.);
    // Hardware keyboard: no software keyboard appeared.
    assert!(!page.tap(at));
    assert!(
        matches!(page.commands().as_slice(), [Message::Keys { bytes, .. }] if bytes.starts_with("\x1b[<0;"))
    );
    let open = Edges {
        typing: true,
        ..Default::default()
    };
    set_edges(&page.ctx, open);
    page.draw(Vec::new());
    set_edges(&page.ctx, Edges::default());
    assert!(page.tap(at), "tap to show the keyboard again");
    assert!(page.commands().is_empty());
    set_edges(&page.ctx, open);
    assert!(!page.tap(at));
    assert!(matches!(page.commands().as_slice(), [Message::Keys { .. }]));
}

#[test]
fn a_long_press_freezes_the_word_and_revoking_access_forgets_it() {
    let mut page = Page::connected(&KeptScreens::default());
    let at = pos2(13., 320.);
    page.touch(at, true);
    for _ in 0..32 {
        page.draw(Vec::new());
    }
    assert!(!page.touch(at, false));
    let selection = page.page.marking.as_ref().expect("held word");
    assert_eq!(selection.rows.text(&selection.cells), "line");
    assert!(
        !page
            .commands()
            .iter()
            .any(|item| matches!(item, Message::Keys { .. }))
    );
    let mut mailbox = page.page.shared.mailbox();
    mailbox.denied = true;
    mailbox.result = Some(Err("No longer shared.".into()));
    drop(mailbox);
    page.draw(Vec::new());
    assert!(page.page.marking.is_none() && page.page.screen.is_empty());
}

#[test]
fn the_host_hears_how_much_fits_on_this_phone() {
    let mut page = Page::connected(&KeptScreens::default());
    let size = |page: &Page| page.page.shared.size();
    let first = size(&page);
    assert_ne!(first, (52, 32), "nobody measured it");
    assert_eq!(Some(first), page.page.screen.size());
    // Larger letters leave room for fewer, once they stay.
    let look = TerminalLook::of(&page.ctx);
    let letters = Some(look.size(Density::Touch) + 4.);
    TerminalLook {
        size: letters,
        ..look
    }
    .set(&page.ctx);
    page.draw(Vec::new());
    assert_eq!(size(&page), first);
    std::thread::sleep(room::STAYS);
    page.draw(Vec::new());
    let larger = size(&page);
    assert!(larger.0 < first.0 && larger.1 < first.1, "{larger:?}");
    // The next terminal opens with the size of this one.
    assert_eq!(worker::Shared::new(page.ctx.clone()).size(), larger);
}

#[test]
fn opening_details_cancels_a_swipe_waiting_for_the_host() {
    let mut page = Page::connected(&KeptScreens::default());
    page.live(
        1_000,
        Some(ScreenPlace {
            wheel: Wheel::Arrows,
            ..Default::default()
        }),
    );
    page.swipe(385.);
    page.touch(pos2(200., 120.), true);
    page.draw(vec![Event::PointerMoved(pos2(200., 255.))]);
    page.draw(vec![Event::PointerMoved(pos2(200., 325.))]);
    page.touch(pos2(200., 325.), false);
    // A slow program has just taken its first group of keys.
    assert!(!page.sent().is_empty());
    page.page.details = true;
    page.draw(Vec::new());
    page.page.details = false;
    for _ in 0..30 {
        page.draw(Vec::new());
    }
    assert!(
        page.commands().is_empty(),
        "no stale wheel keys after the sheet opens"
    );
}

#[test]
fn a_swipe_goes_to_a_program_that_fills_the_screen() {
    let mut page = Page::connected(&KeptScreens::default());
    let full = |wheel| {
        Some(ScreenPlace {
            kept: 0,
            ..place(0, wheel).unwrap()
        })
    };
    page.live(1_000, full(Wheel::Arrows));
    // It is higher than the page, so its first rows come into view first.
    page.swipe(385.);
    assert!(page.shows("line 1000") && page.commands().is_empty());
    page.swipe(300.);
    let keys = |messages: Vec<Message>| -> String {
        let keys = messages.into_iter().map(|message| match message {
            Message::Keys { pane: None, bytes } => bytes,
            _ => panic!("only keys for the agent"),
        });
        keys.collect()
    };
    let sent = keys(page.commands());
    assert!(!sent.is_empty() && sent.replace("\x1b[A", "").is_empty());
    assert!(!page.shows("Jump to latest"));

    // A phone that may not type now: nothing goes out, not even what waits.
    page.page.editing = true;
    page.swipe(400.);
    assert!(page.commands().is_empty());
}

#[test]
fn an_older_host_shows_other_lines_in_place_of_the_live_screen() {
    let mut page = Page::open(&KeptScreens::default(), agent(json!({})), None);
    page.connect();
    page.live(1_000, None);
    page.types("l");
    page.swipe(300.);
    page.commands();
    page.swipe(300.);
    let step = match page.commands().as_slice() {
        [Message::History(step)] => *step,
        _ => panic!("earlier lines, once"),
    };
    assert_eq!(step, ROWS as i32 / 3);
    page.answer(984, None, step as u32, offer(&["a", "b"]));
    assert!(page.shows("line 984") && !page.page.writable());
    assert!(page.shows("Jump to latest"));
    // Letters that were on their way do not bring the live screen back.
    for _ in 0..300 {
        page.draw(Vec::new());
    }
    assert!(page.shows("line 984"));
    page.tap(pos2(195., HEIGHT - 30.));
    assert!(matches!(
        page.commands().as_slice(),
        [Message::History(back)] if *back == -step
    ));
    page.live(1_000, None);
    assert!(page.page.writable() && !page.shows("Jump to latest"));
}

#[test]
fn a_resumed_agent_recovers_the_keyboard_and_both_shells_before_the_next_list() {
    let task = agent(json!({"nativePanes": null}));
    let mut page = Page::open(&KeptScreens::default(), task.clone(), None);
    page.connect();
    assert!(!page.page.native_controls());
    page.live(1_000, place(0, Wheel::History));
    assert!(page.page.writable());
    let (_, live) = page.page.session();
    let tabs = live.native_panes.unwrap();
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[0].id, pane("a"));
    assert_eq!(tabs[1].id, pane("b"));
    page.page.update_summary(task, None);
    assert!(page.page.writable());
    page.page.update_summary(
        agent(json!({"nativePanes":null, "remoteTerminal":false})),
        None,
    );
    assert!(!page.page.writable());
    assert!(page.page.session().1.native_panes.is_none());
}

#[test]
fn a_host_that_shares_only_the_screen_gets_nothing() {
    let mut page = Page::open(
        &KeptScreens::default(),
        agent(json!({"nativePanes": null})),
        None,
    );
    page.connect();
    page.page.shared.mailbox().result = Some(Ok(Rendered {
        pane: None,
        frame: Some(screen(1_000)),
        marks: Default::default(),
        place: None,
        frame_taken: None,
        taken: None,
        instant: false,
        helps: false,
        history: 0,
        yolo: None,
        usage: None,
        offer: None,
        agent_status: None,
    }));
    page.draw(Vec::new());
    for _ in 0..3 {
        page.swipe(400.);
    }
    assert!(page.shows("line 1000") && !page.page.writable());
    assert!(page.commands().is_empty());
}
