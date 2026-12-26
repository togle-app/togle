//! A page of the settings in a window of its own. Tests read it from its top
//! to its bottom and use its controls by their names, as a screen reader does.
use super::{Place, Section};
use eframe::egui::{
    Context, Event, Modifiers, MouseWheelUnit, Popup, Pos2, RawInput, Rect,
    accesskit::{Action, ActionRequest, Node, NodeId, Role, Toggled},
    pos2, vec2,
};

pub(in crate::launcher) struct Bench {
    ctx: Context,
    place: Place,
    time: f64,
    /// What the last frame drew.
    drawn: Vec<(NodeId, Node)>,
    /// The whole page, from its top to its bottom.
    page: Vec<(NodeId, Node)>,
}

/// Draws the page once and does what someone pressed on it.
pub(in crate::launcher) type Frame<'a> = &'a mut dyn FnMut(&Context, &mut Place);

/// How far one turn of the wheel goes.
const STEP: f32 = 300.;

fn usable(node: &Node) -> bool {
    node.supports_action(Action::Click) || node.supports_action(Action::Focus)
}

impl Bench {
    pub fn new(section: Section) -> Self {
        let ctx = Context::default();
        ctx.enable_accesskit();
        togle_native_terminal::theme::apply_desktop(&ctx);
        Self {
            ctx,
            place: Place::new(section, false),
            time: 0.,
            drawn: Vec::new(),
            page: Vec::new(),
        }
    }

    fn draw(&mut self, events: Vec<Event>, frame: Frame<'_>) {
        self.time += 0.1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 800.))),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        let place = &mut self.place;
        let output = self.ctx.run(input, |ctx| frame(ctx, place));
        if let Some(update) = output.platform_output.accesskit_update {
            self.drawn = update.nodes;
            self.drawn.sort_by_key(|(_, node)| {
                let bounds = node.bounds().unwrap_or_default();
                (bounds.y0.round() as i64, bounds.x0.round() as i64)
            });
        }
    }

    fn wheel(&mut self, points: f32, frame: Frame<'_>) {
        // The pointer lies on the page beside the list.
        let turn = Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., points),
            modifiers: Modifiers::NONE,
        };
        self.draw(vec![Event::PointerMoved(pos2(760., 420.)), turn], frame);
        for _ in 0..4 {
            self.draw(Vec::new(), frame);
        }
    }

    /// Reads the whole page. An open menu keeps the page where it is.
    pub fn show(&mut self, frame: Frame<'_>) {
        for _ in 0..2 {
            self.draw(Vec::new(), frame);
        }
        if Popup::is_any_open(&self.ctx) {
            self.page = self.drawn.clone();
            return;
        }
        self.wheel(1e5, frame);
        self.page = self.drawn.clone();
        loop {
            self.wheel(-STEP, frame);
            let known = |id: &NodeId| self.page.iter().any(|(seen, _)| seen == id);
            let new = self.drawn.iter().filter(|(id, _)| !known(id));
            let new: Vec<_> = new.cloned().collect();
            if new.is_empty() {
                break;
            }
            self.page.extend(new);
        }
    }

    fn control<'a>(rows: &'a [(NodeId, Node)], name: &str) -> Option<&'a (NodeId, Node)> {
        let mut rows = rows.iter();
        rows.find(|(_, node)| node.label() == Some(name) && usable(node))
    }

    /// Presses the lowest control of this name. The menu beside the page can
    /// have one of the same name above it.
    #[track_caller]
    pub fn press_lowest(&mut self, name: &str, frame: Frame<'_>) {
        self.show(frame);
        let mut rows = self.page.iter().rev();
        let Some((target, _)) = rows.find(|(_, node)| node.label() == Some(name) && usable(node))
        else {
            panic!("no control named {name:?} in {:#?}", self.texts());
        };
        let target = *target;
        self.wheel(1e5, frame);
        for _ in 0..40 {
            if self.drawn.iter().any(|(id, _)| *id == target) {
                break;
            }
            self.wheel(-STEP, frame);
        }
        let request = ActionRequest {
            action: Action::Click,
            target,
            data: None,
        };
        self.draw(vec![Event::AccessKitActionRequest(request)], frame);
        self.show(frame);
    }

    /// Scrolls to a control and does something with it.
    #[track_caller]
    fn request(&mut self, name: &str, action: Action, frame: Frame<'_>) {
        self.draw(Vec::new(), frame);
        if Self::control(&self.drawn, name).is_none() {
            self.wheel(1e5, frame);
            for _ in 0..40 {
                if Self::control(&self.drawn, name).is_some() {
                    break;
                }
                self.wheel(-STEP, frame);
            }
        }
        let Some((target, _)) = Self::control(&self.drawn, name) else {
            panic!("no control named {name:?} in {:#?}", self.texts());
        };
        let request = ActionRequest {
            action,
            target: *target,
            data: None,
        };
        self.draw(vec![Event::AccessKitActionRequest(request)], frame);
    }

    #[track_caller]
    pub fn press(&mut self, name: &str, frame: Frame<'_>) {
        self.request(name, Action::Click, frame);
        self.show(frame);
    }

    #[track_caller]
    pub fn write(&mut self, name: &str, words: &str, frame: Frame<'_>) {
        self.request(name, Action::Focus, frame);
        self.draw(vec![Event::Text(words.to_owned())], frame);
        self.show(frame);
    }

    /// Everything on the page, from its top to its bottom.
    pub fn texts(&self) -> Vec<String> {
        self.page
            .iter()
            .filter(|(_, node)| node.role() != Role::TextRun)
            .filter_map(|(_, node)| node.label().or_else(|| node.value()))
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// In a sentence with a link every word is a text of its own.
    pub fn says(&self, words: &str) -> bool {
        let texts = self.texts();
        let line = texts.join(" ");
        let line: Vec<&str> = line.split_whitespace().collect();
        texts.iter().any(|text| text.contains(words)) || line.join(" ").contains(words)
    }

    /// Whether someone can use a control with this name now.
    pub fn offers(&self, name: &str) -> bool {
        Self::control(&self.page, name).is_some_and(|(_, node)| !node.is_disabled())
    }

    pub fn is_on(&self, name: &str) -> bool {
        Self::control(&self.page, name)
            .is_some_and(|(_, node)| node.toggled() == Some(Toggled::True))
    }
}
