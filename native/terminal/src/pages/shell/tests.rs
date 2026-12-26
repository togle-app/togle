use super::*;
use egui::{Context, Event, Key, Modifiers, RawInput, pos2};

fn context() -> Context {
    let ctx = Context::default();
    crate::theme::apply_desktop(&ctx);
    ctx.enable_accesskit();
    ctx
}

fn run(
    ctx: &Context,
    events: Vec<Event>,
    mut add: impl FnMut(&Context),
) -> Vec<(String, Rect, bool)> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1_000., 800.))),
        events,
        ..RawInput::default()
    };
    let output = ctx.run(input, |ctx| add(ctx));
    let nodes = output.platform_output.accesskit_update.unwrap().nodes;
    let named = nodes.into_iter().filter_map(|(_, node)| {
        let bounds = node.bounds()?;
        let words = node.label().or_else(|| node.value())?.to_owned();
        let place = Rect::from_min_max(
            pos2(bounds.x0 as f32, bounds.y0 as f32),
            pos2(bounds.x1 as f32, bounds.y1 as f32),
        );
        Some((words, place, node.is_disabled()))
    });
    named.collect()
}

fn click(at: egui::Pos2) -> Vec<Event> {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    vec![Event::PointerMoved(at), button(true), button(false)]
}

struct Case {
    ctx: Context,
    text: String,
    refused: Option<&'static str>,
    pressed: Vec<Press>,
}

impl Case {
    fn new(text: &str) -> Self {
        let mut case = Self {
            ctx: context(),
            text: text.into(),
            refused: None,
            pressed: Vec::new(),
        };
        for _ in 0..12 {
            case.frame(Vec::new());
        }
        case
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Rect, bool)> {
        let Self {
            ctx,
            text,
            refused,
            pressed,
        } = self;
        run(ctx, events, |ctx| {
            pressed.extend(show_draft(
                ctx,
                Draft {
                    number: 1,
                    agent: "Codex",
                    text,
                    cut: true,
                    pictures: 1,
                    quote: None,
                    waits: false,
                    problem: None,
                    refused: *refused,
                    keeps: refused.is_none(),
                },
            ));
        })
    }

    fn press(&mut self, label: &str) {
        let shown = self.frame(Vec::new());
        let (_, place, _) = shown.iter().find(|(words, ..)| words == label).unwrap();
        self.frame(click(place.center()));
    }

    fn disabled(&mut self, label: &str) -> bool {
        let shown = self.frame(Vec::new());
        shown.iter().find(|(words, ..)| words == label).unwrap().2
    }
}

#[test]
fn the_dialog_shows_every_word_and_only_a_press_sends_them() {
    let text = "Help me understand this output.\n\nTerminal 2 > pwd\nD:\\storefront";
    let mut case = Case::new(text);
    let shown = case.frame(Vec::new());
    for line in text.lines() {
        let row = |(words, ..): &(String, Rect, bool)| words.trim_end() == line;
        assert!(shown.iter().any(row), "{line}");
    }
    for part in [
        "passwords or keys",
        "a mark shows where",
        "picture in your draft",
    ] {
        assert!(
            shown.iter().any(|(words, ..)| words.contains(part)),
            "{part}"
        );
    }
    // The keyboard is in the words. Enter makes a line there.
    assert_eq!(case.ctx.memory(|memory| memory.focused()), Some(field(1)));
    let enter = Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    case.frame(vec![enter]);
    case.frame(vec![Event::Text("Why?".into())]);
    assert_eq!(case.text, format!("{text}\nWhy?"));
    assert!(case.pressed.is_empty());
    case.press("Send to Codex");
    assert_eq!(case.pressed, [Press::Send]);
    case.press("Keep as draft");
    case.press("Clear");
    case.press("Cancel");
    assert_eq!(case.pressed[1..], [Press::Keep, Press::Clear, Press::Close]);
}

#[test]
fn an_empty_or_long_text_and_a_busy_agent_send_nothing() {
    let mut case = Case::new("");
    for label in ["Send to Codex", "Keep as draft", "Clear"] {
        assert!(case.disabled(label), "{label}");
    }
    let mut case = Case::new(&"x".repeat(quote::REPLY_LIMIT + 1));
    assert!(case.disabled("Send to Codex") && !case.disabled("Clear"));
    let shown = case.frame(Vec::new());
    assert!(
        shown
            .iter()
            .any(|(words, ..)| words.contains("4000 characters"))
    );
    let mut case = Case::new("words");
    assert!(!case.disabled("Send to Codex"));
    case.refused = Some("Codex waits for an answer.");
    assert!(case.disabled("Send to Codex") && case.disabled("Keep as draft"));
    case.press("Send to Codex");
    assert!(case.pressed.is_empty());
}

#[test]
fn a_taken_port_offers_only_what_is_true() {
    let ctx = context();
    let shown = |offer, go, problem| {
        let page = Port {
            port: 3000,
            computer: "My computer",
            holder: "Terminal 2 uses it.",
            offer,
            go,
            problem,
        };
        for _ in 0..3 {
            run(&ctx, Vec::new(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show_port(ui, ui.max_rect(), 200., &page);
                });
            });
        }
        let nodes = run(&ctx, Vec::new(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                show_port(ui, ui.max_rect(), 200., &page);
            });
        });
        nodes
            .into_iter()
            .map(|(words, ..)| words)
            .collect::<Vec<_>>()
    };
    let has = |words: &[String], part: &str| words.iter().any(|line| line.contains(part));
    let command = PortOffer::Command {
        port: 3001,
        command: "npm run dev -- --port 3001",
        busy: false,
    };
    let words = shown(command, Some("Terminal 2"), None);
    for part in [
        "Port 3000 is already in use on My computer.",
        "Terminal 2 uses it.",
        "npm run dev -- --port 3001",
        "Use port 3001",
        "Go to Terminal 2",
    ] {
        assert!(has(&words, part), "{part} in {words:?}");
    }
    let words = shown(PortOffer::Unknown { free: Some(3001) }, None, None);
    assert!(has(&words, "doesn’t know how") && has(&words, "Port 3001 is free."));
    assert!(!has(&words, "Use port") && !has(&words, "Go to"));
    let words = shown(PortOffer::Full, None, None);
    assert!(has(&words, "no free port") && !has(&words, "Use port"));
    let words = shown(PortOffer::Typed { port: 3001 }, Some("Terminal 2"), None);
    assert!(has(&words, "Press Enter to start it.") && !has(&words, "Go to"));
    let words = shown(command, None, Some("You have typed at this prompt."));
    assert!(has(&words, "You have typed"));
}

#[test]
fn the_card_leaves_the_prompt_in_sight() {
    let ctx = context();
    let top = |prompt| {
        let page = Port {
            port: 3000,
            computer: "My computer",
            holder: "Terminal 2 uses it.",
            offer: PortOffer::Full,
            go: None,
            problem: None,
        };
        let mut nodes = Vec::new();
        for _ in 0..3 {
            nodes = run(&ctx, Vec::new(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show_port(ui, ui.max_rect(), prompt, &page);
                });
            });
        }
        let title = |(words, ..): &&(String, Rect, bool)| words.starts_with("Port 3000 is");
        nodes.iter().find(title).unwrap().1.top()
    };
    let under = top(200.);
    assert!((208. ..240.).contains(&under), "{under}");
    // No room is left under a prompt at the end of the screen.
    let over = top(780.);
    assert!(over < 60., "{over}");
}

/// A finger needs more room than a mouse.
#[test]
fn the_buttons_of_the_card_are_higher_on_a_phone() {
    let phone = Context::default();
    crate::theme::apply(&phone);
    phone.enable_accesskit();
    let height = |ctx: &Context| {
        let page = Port {
            port: 3000,
            computer: "Studio PC",
            holder: "Terminal 2 uses it.",
            offer: PortOffer::Command {
                port: 3001,
                command: "npm run dev -- --port 3001",
                busy: false,
            },
            go: None,
            problem: None,
        };
        let mut nodes = Vec::new();
        for _ in 0..3 {
            nodes = run(ctx, Vec::new(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show_port(ui, ui.max_rect(), 200., &page);
                });
            });
        }
        let mut nodes = nodes.iter();
        let button = nodes.find(|(words, ..)| words == "Use port 3001");
        button.unwrap().1.height()
    };
    assert!(height(&phone) >= 40.);
    assert!(height(&context()) < 40.);
}
