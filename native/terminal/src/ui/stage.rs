//! Draws one part of the interface for a test, says what a screen reader would
//! say, and presses its buttons by name.
use egui::{
    CentralPanel, Context, Event, Frame, Key, Modifiers, Pos2, RawInput, Rect, Ui, Vec2,
    accesskit::{Action, ActionRequest, Node, NodeId, Role},
    pos2,
};

pub(super) struct Stage {
    ctx: Context,
    size: Vec2,
}

/// What one drawing shows, and what the part returned.
pub(super) struct Shown<T> {
    pub answer: T,
    nodes: Vec<(NodeId, Node)>,
}

impl Stage {
    pub fn new(width: f32) -> Self {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        ctx.enable_accesskit();
        let size = Vec2::new(width, 700.);
        Self { ctx, size }
    }

    fn draw<T>(&self, events: Vec<Event>, part: impl Fn(&mut Ui) -> T) -> Shown<T> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..RawInput::default()
        };
        let mut answer = None;
        let frame = self.ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                answer = Some(part(ui));
                let room = ui.min_rect().width();
                assert!(room <= self.size.x + 0.5, "{room} in {}", self.size.x);
            });
        });
        let update = frame.platform_output.accesskit_update;
        Shown {
            answer: answer.expect("the part"),
            nodes: update.expect("a tree").nodes,
        }
    }

    pub fn show<T>(&self, part: impl Fn(&mut Ui) -> T) -> Shown<T> {
        self.draw(Vec::new(), &part);
        self.draw(Vec::new(), part)
    }

    /// Presses the part with this name, as a screen reader does. Returns what
    /// the drawing after it returned.
    #[track_caller]
    pub fn press<T>(&self, name: &str, part: impl Fn(&mut Ui) -> T) -> T {
        let event = self.wish(name, Action::Click, &part);
        self.draw(vec![event], part).answer
    }

    #[track_caller]
    fn wish<T>(&self, name: &str, action: Action, part: impl Fn(&mut Ui) -> T) -> Event {
        let shown = self.show(part);
        Event::AccessKitActionRequest(ActionRequest {
            target: shown.find(name).unwrap_or_else(|| panic!("no {name}")).0,
            action,
            data: None,
        })
    }

    /// Asks the part with this name for something, as a screen reader does.
    /// Returns how it stands then.
    #[track_caller]
    pub fn ask<T>(&self, name: &str, action: Action, part: impl Fn(&mut Ui) -> T) -> Shown<T> {
        let event = self.wish(name, action, &part);
        self.draw(vec![event], &part);
        self.show(part)
    }

    /// Presses a key. Returns how the part stands then.
    pub fn key<T>(&self, key: Key, part: impl Fn(&mut Ui) -> T) -> Shown<T> {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        self.draw(vec![event(true), event(false)], &part);
        self.show(part)
    }

    /// The window gets this wide.
    pub fn resize(&mut self, width: f32) {
        self.size.x = width;
    }
}

impl<T> Shown<T> {
    fn find(&self, name: &str) -> Option<(NodeId, &Node)> {
        let mut nodes = self.nodes.iter();
        let found = nodes.find(|(_, node)| said(node) == Some(name))?;
        Some((found.0, &found.1))
    }

    pub fn has(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    /// Whether some text on the screen has these words.
    pub fn says(&self, words: &str) -> bool {
        let mut nodes = self.nodes.iter();
        nodes.any(|(_, node)| said(node).is_some_and(|text| text.contains(words)))
    }

    /// The buttons row by row, with whether they can be pressed.
    pub fn buttons(&self) -> Vec<(&str, bool)> {
        let nodes = self.nodes.iter().map(|(_, node)| node);
        let mut buttons: Vec<_> = nodes
            .filter(|node| node.role() == Role::Button)
            .filter_map(|node| Some((node.bounds()?, said(node)?, !node.is_disabled())))
            .collect();
        buttons.sort_by_key(|(place, ..)| (place.y0.round() as i32, place.x0 as i32));
        buttons
            .into_iter()
            .map(|(_, name, on)| (name, on))
            .collect()
    }

    #[track_caller]
    pub fn at(&self, name: &str) -> Rect {
        let (_, node) = self.find(name).unwrap_or_else(|| panic!("no {name}"));
        let bounds = node.bounds().expect("a place");
        let min = pos2(bounds.x0 as f32, bounds.y0 as f32);
        Rect::from_min_max(min, pos2(bounds.x1 as f32, bounds.y1 as f32))
    }
}

fn said(node: &Node) -> Option<&str> {
    node.label().or(node.value())
}
