//! Everything at once: someone types, pastes, scrolls and changes the size
//! while two programs write. The window also turns each picture into
//! triangles and tells a screen reader about it, as it does on a real screen.
use super::*;
use crate::terminal_pane::preview::Preview;
use accesskit_consumer::{Node, Tree, TreeChangeHandler};
use eframe::egui::{FullOutput, ImeEvent, accesskit::Role};

const WILD: &str = "terminal_pane::scene::storm::a_program_that_writes_anything";

/// The same numbers for the same seed.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, end: usize) -> usize {
        (self.next() % end as u64) as usize
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())]
    }

    fn between(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * (self.below(10_001) as f32 / 10_000.)
    }
}

const WORDS: &[&str] = &[
    "a",
    "W",
    " ",
    "    ",
    "é",
    "e\u{301}",
    "漢字",
    "한글",
    "👩‍👩‍👧‍👦",
    "🇩🇪",
    "👍🏽",
    "\u{200d}",
    "\u{202e}abc",
    "שלום",
    "مرحبا",
    "ﷺ",
    "─────",
    "│",
    "█▓▒░",
    "🬀",
    "\u{e0b0}",
    "\u{fffd}",
    "\t",
    "https://example.test/a(b)c",
    "[x](http://a.test/b)",
    "http://",
    "h",
    "\u{feff}",
    "i\u{307}",
    "ffi",
    "=>",
    "\u{1f468}\u{200d}",
    "\u{0}",
    "▁▂▃▄▅▆▇",
    "a\u{300}\u{301}\u{302}\u{303}\u{304}",
];

/// It draws what no program of a person would draw.
#[test]
#[ignore = "a scene starts it"]
fn a_program_that_writes_anything() {
    assert!(std::env::var_os("TOGLE_SCENE").is_some(), "not in a scene");
    take_the_keyboard();
    std::thread::spawn(|| {
        let mut bytes = [0; 4096];
        while let Ok(1..) = std::io::stdin().lock().read(&mut bytes) {}
        std::process::exit(0);
    });
    super::out(b"\x1b[2J\x1b[Hready\r\n");
    std::thread::sleep(Duration::from_millis(900));
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    loop {
        let mut out = String::new();
        for _ in 0..dice.below(60) {
            let (a, b) = (dice.below(140), dice.below(60));
            match dice.below(26) {
                0 => out += &format!("\x1b[{b};{a}H"),
                1 => out += &format!("\x1b[{a}m"),
                2 => out += &format!("\x1b[38;2;{a};{b};{a}m\x1b[48;5;{a}m"),
                3 => out += "\x1b[0m",
                4 => out += "\r\n",
                5 => out += &format!("\x1b[{}J", b % 4),
                6 => out += &format!("\x1b[{}K", b % 3),
                7 => out += &format!("\x1b[{b}L\x1b[{a}M"),
                8 => out += &format!("\x1b[{};{}r", b / 2 + 1, b + 3),
                9 => out += "\x1b[r",
                10 => out += &format!("\x1b[{b}S"),
                11 => out += &format!("\x1b[{b}T"),
                12 if b < 6 => out += "\x1b[?1049h",
                12 => out += "\x1b[?1049l",
                13 if b < 20 => out += "\x1b[?1002h\x1b[?1006h",
                13 => out += "\x1b[?1002l\x1b[?1006l",
                14 => out += ["\x1b[?25l", "\x1b[?25h"][b % 2],
                15 => out += &format!("\x1b[{} q", b % 7),
                16 => out += "\x1b]8;;https://example.test/x\x1b\\link\x1b]8;;\x1b\\",
                17 => out += &"line that is long ".repeat(b),
                18 => out += &"\r\nmany".repeat(b),
                19 => out += ["\x1b[?2004h", "\x1b[?2004l"][b % 2],
                20 => out += ["\x1b[?1h", "\x1b[?1l"][b % 2],
                21 => out += ["\x1b[?7l", "\x1b[?7h"][b % 2],
                _ => out += dice.of(WORDS),
            }
        }
        super::out(out.as_bytes());
        let wait = dice.of(&[0, 0, 1, 4, 16, 60]);
        std::thread::sleep(Duration::from_millis(wait));
    }
}

/// What Windows asks of the texts when a reader listens to their changes.
#[derive(Default)]
struct Listener {
    texts: usize,
}

impl Listener {
    fn read(&mut self, node: &Node) {
        if !node.supports_text_ranges() {
            return;
        }
        let all = node.document_range();
        self.texts += all.text().len();
        let _ = all.bounding_boxes();
        let mut at = all.start();
        for _ in 0..40 {
            if at.is_document_end() {
                break;
            }
            let mut part = at.to_degenerate_range();
            part.set_end(at.forward_to_word_end());
            let _ = (part.text(), part.bounding_boxes());
            let next = at.forward_to_word_start();
            if next == at {
                break;
            }
            at = next;
        }
        let end = all.end();
        let _ = (end.backward_to_line_start(), end.to_global_usv_index());
    }

    fn changed(&mut self, node: &Node) {
        let terminal = match node.role() {
            Role::TextRun => node.parent(),
            _ => Some(*node),
        };
        if let Some(terminal) = terminal {
            self.read(&terminal);
        }
    }
}

impl TreeChangeHandler for Listener {
    fn node_added(&mut self, node: &Node) {
        self.changed(node);
    }

    fn node_updated(&mut self, _: &Node, node: &Node) {
        self.changed(node);
    }

    fn focus_moved(&mut self, _: Option<&Node>, node: Option<&Node>) {
        if let Some(node) = node {
            self.read(node);
        }
    }

    fn node_removed(&mut self, _: &Node) {}
}

/// What the window does with a picture after the page has drawn it.
#[derive(Default)]
struct Glass {
    tree: Option<Tree>,
    listener: Listener,
    triangles: usize,
}

impl Glass {
    fn show(&mut self, ctx: &eframe::egui::Context, output: FullOutput) {
        if let Some(update) = output.platform_output.accesskit_update {
            match &mut self.tree {
                Some(tree) => tree.update_and_process_changes(update, &mut self.listener),
                None => self.tree = Some(Tree::new(update, true)),
            }
        }
        for part in ctx.tessellate(output.shapes, output.pixels_per_point) {
            if let eframe::egui::epaint::Primitive::Mesh(mesh) = part.primitive {
                assert!(mesh.is_valid());
                self.triangles += mesh.indices.len() / 3;
            }
        }
    }
}

const KEYS: &[Key] = &[
    Key::Enter,
    Key::Backspace,
    Key::Delete,
    Key::Tab,
    Key::Escape,
    Key::ArrowUp,
    Key::ArrowDown,
    Key::ArrowLeft,
    Key::ArrowRight,
    Key::Home,
    Key::End,
    Key::PageUp,
    Key::PageDown,
    Key::Insert,
    Key::A,
    Key::C,
    Key::E,
    Key::F,
    Key::K,
    Key::U,
    Key::W,
    Key::Z,
    Key::Plus,
    Key::Minus,
    Key::Num0,
    Key::F5,
    Key::Space,
];

const MODIFIERS: &[Modifiers] = &[
    Modifiers::NONE,
    Modifiers::NONE,
    Modifiers::NONE,
    Modifiers::SHIFT,
    Modifiers::CTRL,
    Modifiers::ALT,
    Modifiers {
        alt: false,
        ctrl: true,
        shift: true,
        mac_cmd: false,
        command: true,
    },
    Modifiers {
        alt: false,
        ctrl: true,
        shift: false,
        mac_cmd: false,
        command: true,
    },
];

fn events(dice: &mut Dice, size: eframe::egui::Vec2) -> Vec<Event> {
    let mut events = Vec::new();
    let point = |dice: &mut Dice| {
        pos2(
            dice.between(-20., size.x + 20.),
            dice.between(-20., size.y + 20.),
        )
    };
    for _ in 0..dice.below(5) {
        let modifiers = dice.of(MODIFIERS);
        match dice.below(20) {
            0..=4 => events.push(Event::Text(dice.of(WORDS).replace(['\0', '\t'], "x"))),
            5..=7 => {
                let key = dice.of(KEYS);
                let pressed = dice.below(5) > 0;
                events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: dice.below(4) == 0,
                    modifiers,
                });
            }
            8 => {
                let count = dice.of(&[1, 1, 3, 40, 900]);
                let words = format!("{}\n", dice.of(WORDS)).repeat(count);
                events.push(Event::Paste(words));
            }
            9..=12 => {
                let unit = dice.of(&[
                    MouseWheelUnit::Line,
                    MouseWheelUnit::Point,
                    MouseWheelUnit::Page,
                ]);
                let turn = dice.of(&[0.1, 1., 3., 40., 3000., 1e9]);
                let turn = turn * dice.of(&[1., -1.]);
                events.push(Event::PointerMoved(point(dice)));
                events.push(Event::MouseWheel {
                    unit,
                    delta: vec2(dice.of(&[0., turn]), turn),
                    modifiers,
                });
            }
            13..=15 => {
                let button = dice.of(&[
                    PointerButton::Primary,
                    PointerButton::Primary,
                    PointerButton::Primary,
                    PointerButton::Secondary,
                    PointerButton::Middle,
                ]);
                let pos = point(dice);
                let pressed = dice.below(2) == 0;
                events.push(Event::PointerMoved(pos));
                events.push(Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                });
            }
            16 => events.push(Event::PointerMoved(point(dice))),
            17 => events.push(dice_of_the_rest(dice)),
            _ => {}
        }
    }
    events
}

fn dice_of_the_rest(dice: &mut Dice) -> Event {
    match dice.below(8) {
        0 => Event::Copy,
        1 => Event::Cut,
        2 => Event::PointerGone,
        3 => Event::WindowFocused(false),
        4 => Event::WindowFocused(true),
        5 => Event::Ime(ImeEvent::Enabled),
        6 => Event::Ime(ImeEvent::Preedit("にほ".into())),
        _ => Event::Ime(ImeEvent::Commit("日本".into())),
    }
}

/// The terminal of an agent shows what someone types before the program does.
fn as_codex(program: &mut Program) {
    let mut session = program.session.clone();
    let cli = serde_json::json!({"id": "work", "name": "Work", "provider": "codex"});
    session.cli = serde_json::from_value(cli).unwrap();
    program.pane.preview = Preview::for_session(&session);
    let live = program.pane.live.as_mut().unwrap();
    live.agent_pid = Some(session.pid);
}

fn storm(seed: u64, time: Duration) {
    let Some(mut scene) = Scene::open(&[CODEX, WILD]) else {
        return;
    };
    as_codex(&mut scene.programs[0]);
    scene.ctx.enable_accesskit();
    let mut glass = Glass::default();
    let mut dice = Dice(seed);
    let end = Instant::now() + time;
    let mut frames = 0_u32;
    while Instant::now() < end {
        if dice.below(12) == 0 {
            scene.size = match dice.below(4) {
                0 => vec2(dice.between(60., 400.), dice.between(40., 300.)),
                _ => vec2(dice.between(400., 2600.), dice.between(300., 1500.)),
            };
        }
        if dice.below(80) == 0 {
            scene.scale = dice.of(&[1., 1.25, 1.5, 2., 2.75]);
        }
        if dice.below(60) == 0 {
            let every = dice.of(&[None, Some(1), Some(8), Some(80)]);
            scene.lines(0, every);
        }
        if dice.below(6) == 0 {
            // The keyboard is in a terminal most of the time.
            let at = pos2(scene.size.x * dice.of(&[0.2, 0.7]), scene.size.y * 0.5);
            for pressed in [true, false] {
                let press = Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                let output = scene.pass(vec![Event::PointerMoved(at), press]);
                glass.show(&scene.ctx, output);
            }
        }
        let events = events(&mut dice, scene.size);
        for event in &events {
            if let Event::WindowFocused(focused) = event {
                scene.focused = *focused;
            }
        }
        let output = scene.pass(events);
        glass.show(&scene.ctx, output);
        if dice.below(40) == 0 {
            scene.focused = true;
        }
        frames += 1;
    }
    println!(
        "seed {seed}: {frames} frames, {} triangles, {} letters for the reader",
        glass.triangles, glass.listener.texts
    );
    assert!(frames > 20 && glass.triangles > 0 && glass.listener.texts > 0);
}

/// Another seed or a longer time come from outside, for a search.
#[test]
fn typing_pasting_and_scrolling_never_end_the_window() {
    let number = |name: &str| std::env::var(name).ok()?.parse::<u64>().ok();
    let seed = number("STORM_SEED").unwrap_or(7).max(1);
    let time = number("STORM_SECONDS").unwrap_or(4);
    storm(seed, Duration::from_secs(time));
}
