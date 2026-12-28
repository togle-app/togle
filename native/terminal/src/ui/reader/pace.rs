//! How often a reader hears of a terminal whose text moves.
use super::prepare;
use crate::{
    Cell, Frame, Rgb,
    canvas::{Grid, Selection, draw_selectable_terminal},
};
use accesskit_consumer::{Node, Tree, TreeChangeHandler, WeakTextRange};
use egui::{
    CentralPanel, Context, Event, Id, ImeEvent, Key, Modifiers, Pos2, RawInput, Rect, TextEdit,
    ViewportId,
    accesskit::{Action, ActionRequest, Node as Told, NodeId, Role},
    vec2,
};
use std::time::Duration;
use togle_session::{CursorShape, TerminalMarks};

const FRAME: f64 = 1. / 60.;
/// From one letter that someone types to the next.
const LETTER: f64 = 0.2;
const TICKS: usize = 60;
const FIELD: &str = "field";

/// What went to the reader.
#[derive(Clone, Copy, Debug, Default)]
struct Sent {
    rows: usize,
    bytes: usize,
    /// Windows makes one event of all changes of a terminal's text.
    events: usize,
}

impl Sent {
    fn add(&mut self, row: &Told) {
        let places = |all: Option<&[f32]>| all.map_or(0, size_of_val);
        self.rows += 1;
        self.bytes += row.value().map_or(0, str::len)
            + row.character_lengths().len()
            + row.word_lengths().len()
            + places(row.character_positions())
            + places(row.character_widths());
    }
}

#[derive(Default)]
struct Moved(bool);

impl TreeChangeHandler for Moved {
    fn node_added(&mut self, _: &Node) {}

    fn node_updated(&mut self, old: &Node, new: &Node) {
        self.0 |= new.role() == Role::TextRun && old.raw_value() != new.raw_value();
    }

    fn focus_moved(&mut self, _: Option<&Node>, _: Option<&Node>) {}

    fn node_removed(&mut self, _: &Node) {}
}

/// A window with a button, a field and a terminal, and someone who listens.
struct Window {
    ctx: Context,
    time: f64,
    lines: Vec<Vec<Cell>>,
    rows: usize,
    button: &'static str,
    pressed: bool,
    /// What someone typed in the field.
    typed: String,
    /// The field is there.
    field: bool,
    /// It gets the keyboard with the next frame, there or not.
    asks: bool,
    /// The terminal is open.
    open: bool,
    /// Another window is drawn in the middle of this one.
    small: bool,
    /// Each frame has a first pass that is discarded. It still shows the text
    /// of the line before.
    twice: bool,
    events: Vec<Event>,
    /// The window wants its next frame then.
    next: Duration,
    /// As the reader knows them.
    nodes: Vec<(NodeId, Told)>,
    tree: Option<Tree>,
    sent: Sent,
}

impl Window {
    fn new(cols: usize, rows: usize) -> Self {
        let ctx = Context::default();
        prepare(&ctx);
        Self::of(ctx, cols, rows)
    }

    fn of(ctx: Context, cols: usize, rows: usize) -> Self {
        ctx.enable_accesskit();
        let cell = |text: char| Cell {
            text: text.into(),
            foreground: Rgb(255, 255, 255),
            background: Rgb(0, 0, 0),
            selected: false,
            style: Default::default(),
        };
        let line = |line: usize| {
            // The last lines are blank, as under a prompt.
            let words = match line < TICKS + rows - 3 {
                true => format!("{line:06} some words of a program ").repeat(cols / 20),
                false => " ".repeat(cols),
            };
            words.chars().take(cols).map(cell).collect()
        };
        let mut window = Self {
            ctx,
            time: 0.,
            lines: (0..TICKS + rows).map(line).collect(),
            rows,
            button: "Start",
            pressed: false,
            typed: String::new(),
            field: true,
            asks: false,
            open: true,
            small: false,
            twice: false,
            events: Vec::new(),
            next: Duration::MAX,
            nodes: Vec::new(),
            tree: None,
            sent: Sent::default(),
        };
        for _ in 0..3 {
            assert!(window.frame(0, 1.));
        }
        window
    }

    /// The next frame, after so many seconds, with this line at the top of the
    /// terminal. True when the reader hears of it.
    fn frame(&mut self, first: usize, passed: f64) -> bool {
        self.time += passed;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(5000., 3000.))),
            time: Some(self.time),
            events: std::mem::take(&mut self.events),
            ..Default::default()
        };
        let early = self.twice.then(|| self.page(first - 1));
        let frame = self.page(first);
        let marks = TerminalMarks::default();
        let (button, open, small) = (self.button, self.open, self.small);
        let (field, asks) = (self.field, std::mem::take(&mut self.asks));
        let (pressed, typed) = (&mut self.pressed, &mut self.typed);
        let output = self.ctx.run(input, |ctx| {
            let early = early.as_ref().filter(|_| ctx.current_pass_index() == 0);
            if early.is_some() {
                ctx.request_discard("the text moved on");
            }
            let grid = Grid {
                frame: early.unwrap_or(&frame),
                marks: &marks,
                room: None,
                title: "Shell",
                typing: false,
                cursor: CursorShape::Block,
            };
            CentralPanel::default().show(ctx, |ui| {
                *pressed |= ui.button(button).clicked();
                if asks {
                    ui.memory_mut(|memory| memory.request_focus(Id::new(FIELD)));
                }
                if field {
                    ui.add(TextEdit::singleline(typed).id(Id::new(FIELD)));
                }
                if open {
                    draw_selectable_terminal(ui, &grid, &mut Selection::default(), |_| {});
                }
                if small {
                    let id = ViewportId::from_hash_of("small");
                    let input = RawInput {
                        viewport_id: id,
                        viewports: std::iter::once((id, Default::default())).collect(),
                        ..Default::default()
                    };
                    let _ = ctx.run(input, |_| {});
                }
            });
        });
        self.next = output.viewport_output[&ViewportId::ROOT].repaint_delay;
        let Some(update) = output.platform_output.accesskit_update else {
            return false;
        };
        for (_, node) in &update.nodes {
            if node.role() == Role::TextRun {
                self.sent.add(node);
            }
        }
        self.nodes.clone_from(&update.nodes);
        match &mut self.tree {
            Some(tree) => {
                let mut moved = Moved::default();
                tree.update_and_process_changes(update, &mut moved);
                self.sent.events += usize::from(moved.0);
            }
            None => self.tree = Some(Tree::new(update, true)),
        }
        true
    }

    fn page(&self, first: usize) -> Frame {
        Frame {
            rows: self.lines[first..first + self.rows].to_vec(),
            cursor: None,
            background: Rgb(0, 0, 0),
        }
    }

    /// Asks for something as a reader does, with the next frame.
    fn ask(&mut self, action: Action, target: NodeId) {
        self.events
            .push(Event::AccessKitActionRequest(ActionRequest {
                action,
                target,
                data: None,
            }));
    }

    fn terminal(&self) -> Option<&(NodeId, Told)> {
        let mut nodes = self.nodes.iter();
        nodes.find(|(_, node)| node.role() == Role::Terminal)
    }

    fn control(&self, name: &str) -> Option<NodeId> {
        let mut nodes = self.nodes.iter();
        let node = nodes.find(|(_, node)| node.label() == Some(name));
        node.map(|(id, _)| *id)
    }

    /// Does this with the text of the terminal, as the reader knows it.
    #[track_caller]
    fn read<T>(&self, read: impl FnOnce(&Node) -> T) -> T {
        let state = self.tree.as_ref().expect("a tree").state();
        let id = self.terminal().expect("a terminal").0;
        read(&state.node_by_id(id).expect("the terminal"))
    }

    fn heard(&self) -> String {
        self.read(|terminal| terminal.document_range().text())
    }

    /// The text of the terminal with this line at its top.
    fn shown(&self, first: usize) -> String {
        let rows = self.lines[first..first + self.rows].iter();
        let row = |cells: &Vec<Cell>| {
            let text: String = cells.iter().map(|cell| cell.text.as_str()).collect();
            text.trim_end().to_owned()
        };
        rows.map(row).collect::<Vec<_>>().join("\n")
    }
}

#[test]
fn a_text_that_moves_in_every_frame_is_told_ten_times_a_second() {
    for (cols, rows) in [(313, 86), (120, 40)] {
        let mut window = Window::new(cols, rows);
        window.sent = Sent::default();
        assert!(window.frame(0, 1.));
        let one = std::mem::take(&mut window.sent);
        assert!(one.rows >= rows && one.bytes > cols * rows * 9, "{one:?}");
        for tick in 1..=TICKS {
            window.frame(tick, FRAME);
        }
        let sent = window.sent;
        println!("{cols} x {rows}: one frame {one:?}, a second {sent:?}");
        assert!((8..=11).contains(&sent.events), "{sent:?}");
        assert!(sent.rows <= 11 * one.rows, "{sent:?}");
        assert!(sent.bytes <= 11 * one.bytes, "{sent:?}");
    }
}

/// Reads as someone does who goes through the text by line and by word.
#[test]
fn the_last_state_arrives_and_can_be_read_to_its_end() {
    let mut window = Window::new(120, 40);
    // The reader stands at the start of the sixth line.
    let place: WeakTextRange = window.read(|terminal| {
        let mut at = terminal.document_range().start();
        for _ in 0..5 {
            at = at.forward_to_line_start();
        }
        at.to_degenerate_range().downgrade()
    });
    let word = |window: &Window| {
        let state = window.tree.as_ref().expect("a tree").state();
        let place = place.upgrade(state).expect("the same place");
        let mut word = place.start().to_degenerate_range();
        word.set_end(place.start().forward_to_word_end());
        word.text().trim_end().to_owned()
    };
    assert_eq!(word(&window), "000005");
    assert!(window.frame(1, FRAME));
    assert!(!window.frame(TICKS, FRAME));
    // Until then the text is whole, as it was.
    assert_eq!(window.heard(), window.shown(1));
    assert_eq!(word(&window), "000006");
    // Nobody touches the window again.
    let next = window.next;
    assert!(next <= Duration::from_millis(100), "{next:?}");
    assert!(window.frame(TICKS, 0.1));
    assert_eq!(window.heard(), window.shown(TICKS));
    assert!(window.heard().ends_with("\n\n\n"));
    assert_eq!(word(&window), "000065");
    window.read(|terminal| {
        let mut at = terminal.document_range().start();
        for _ in 0..40 {
            if at.is_document_end() {
                break;
            }
            let end = at.forward_to_line_end();
            let mut line = at.to_degenerate_range();
            line.set_end(end);
            let _ = (line.text(), line.bounding_boxes());
            at = end;
        }
        assert!(at.is_document_end());
    });
}

#[test]
fn single_letters_are_told_at_once() {
    let mut window = Window::new(120, 40);
    for letter in 1..10 {
        // Three frames after each letter show nothing new.
        for _ in 0..3 {
            assert!(window.frame(letter - 1, FRAME));
        }
        let left = LETTER - 3. * FRAME;
        assert!(window.frame(letter, left), "letter {letter}");
        assert_eq!(window.heard(), window.shown(letter));
    }
}

#[test]
fn other_news_waits_no_longer_than_the_text() {
    let mut window = Window::new(120, 40);
    let mut line = 1;
    assert!(window.frame(line, FRAME));
    window.button = "Stop";
    let mut passed = 0.;
    while window.control("Stop").is_none() {
        assert!(passed < 0.1 + FRAME, "{passed}");
        line += 1;
        passed += FRAME;
        window.frame(line, FRAME);
    }
    assert_eq!(window.heard(), window.shown(line));
    // The keyboard goes elsewhere. The frame after that one tells it.
    let field = NodeId(Id::new(FIELD).value());
    window.ask(Action::Focus, field);
    assert!(!window.frame(line + 1, FRAME));
    assert!(window.next.is_zero(), "{:?}", window.next);
    assert!(window.frame(line + 2, FRAME));
    assert_eq!(window.heard(), window.shown(line + 2));
    let state = window.tree.as_ref().expect("a tree").state();
    assert_eq!(state.focus_id_in_tree(), field);
}

fn press(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

/// An agent prints, and someone types in the field beside it.
#[test]
fn a_letter_in_a_field_is_told_with_the_next_frame() {
    let mut window = Window::new(120, 40);
    let field = NodeId(Id::new(FIELD).value());
    window.ask(Action::Focus, field);
    assert!(window.frame(0, 1.));
    let mut line = 0;
    let mut next = || {
        line += 1;
        line
    };
    for event in [
        Event::Text("a".into()),
        Event::Paste("bc".into()),
        press(Key::Backspace),
        press(Key::ArrowLeft),
        Event::Ime(ImeEvent::Preedit("n".into())),
        Event::Ime(ImeEvent::Commit("に".into())),
        Event::Cut,
    ] {
        assert!(window.frame(next(), LETTER));
        window.events.push(event.clone());
        assert!(!window.frame(next(), FRAME), "{event:?}");
        assert!(window.frame(next(), FRAME), "{event:?}");
        let state = window.tree.as_ref().expect("a tree").state();
        let heard = state.node_by_id(field).expect("the field").value();
        assert_eq!(heard.unwrap_or_default(), window.typed, "{event:?}");
        // One key makes one exception.
        assert!(!window.frame(next(), FRAME), "{event:?}");
    }
    assert!(window.typed.starts_with('a'), "{}", window.typed);
}

/// The program shows the letter only with its answer.
#[test]
fn a_letter_in_a_terminal_makes_no_exception() {
    let mut window = Window::new(120, 40);
    let terminal = window.terminal().expect("a terminal").0;
    window.ask(Action::Focus, terminal);
    assert!(window.frame(1, 1.));
    let state = window.tree.as_ref().expect("a tree").state();
    assert_eq!(state.focus_id_in_tree(), terminal);
    window.events = vec![press(Key::A), Event::Text("a".into())];
    assert!(!window.frame(2, FRAME));
    assert!(!window.frame(3, FRAME));
    assert!(window.frame(4, 0.1));
}

/// A dialog gives its field the keyboard one frame before it draws it.
#[test]
fn the_focus_of_a_new_dialog_is_told_with_the_next_frame() {
    let mut window = Window::new(120, 40);
    window.field = false;
    window.asks = true;
    assert!(window.frame(1, 1.));
    window.field = true;
    assert!(!window.frame(2, FRAME));
    assert!(window.frame(3, FRAME));
    let state = window.tree.as_ref().expect("a tree").state();
    assert_eq!(state.focus_id_in_tree(), NodeId(Id::new(FIELD).value()));
    // After that the text keeps its pace.
    assert!(!window.frame(4, FRAME));
    assert!(!window.frame(5, FRAME));
}

#[test]
fn a_reader_can_use_what_it_knows_while_a_text_waits() {
    let mut window = Window::new(120, 40);
    assert!(window.frame(1, FRAME));
    let row = window.terminal().expect("a terminal").1.children()[5];
    let button = window.control("Start").expect("the button");
    for (action, target) in [
        (Action::Click, button),
        (Action::ScrollIntoView, row),
        (Action::Focus, row),
        (Action::Click, row),
    ] {
        window.ask(action, target);
    }
    assert!(!window.frame(2, FRAME));
    assert!(window.pressed);
    assert_eq!(window.heard(), window.shown(1));
    assert!(window.frame(3, 0.1));
    assert_eq!(window.heard(), window.shown(3));
}

#[test]
fn a_closed_terminal_leaves_no_text_behind() {
    let mut window = Window::new(120, 40);
    assert!(window.frame(1, FRAME));
    assert!(!window.frame(2, FRAME));
    let (terminal, node) = window.terminal().expect("a terminal").clone();
    window.open = false;
    assert!(window.frame(2, FRAME));
    let state = window.tree.as_ref().expect("a tree").state();
    for id in node.children().iter().chain([&terminal]) {
        assert!(state.node_by_id(*id).is_none());
    }
    // Another one in its place is new to the reader.
    window.open = true;
    assert!(window.frame(9, FRAME));
    assert_eq!(window.heard(), window.shown(9));
}

/// The small window ends its frame while the main one still draws.
#[test]
fn a_second_window_does_not_take_the_news_of_the_first() {
    let mut window = Window::new(120, 40);
    window.small = true;
    assert!(window.frame(1, FRAME));
    assert!(!window.frame(2, FRAME));
    assert_eq!(window.heard(), window.shown(1));
    assert!(window.frame(2, 0.1));
    assert_eq!(window.heard(), window.shown(2));
}

#[test]
fn a_discarded_pass_does_not_count_as_told() {
    let mut window = Window::new(120, 40);
    window.twice = true;
    assert!(window.frame(2, 1.));
    assert_eq!(window.heard(), window.shown(2));
    // Only the first pass has the letter, and its text is not new.
    window.ask(Action::Focus, NodeId(Id::new(FIELD).value()));
    assert!(window.frame(3, 1.));
    window.events.push(Event::Text("a".into()));
    assert!(window.frame(4, FRAME));
    assert_eq!(window.heard(), window.shown(4));
    assert_eq!(window.typed, "a");
}

#[test]
fn a_phone_tells_every_frame() {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    let mut window = Window::of(ctx, 60, 40);
    for line in 1..6 {
        assert!(window.frame(line, FRAME));
        assert_eq!(window.heard(), window.shown(line));
    }
}
