//! Draws a part of the window in a test, reads its words and uses its
//! controls the way a screen reader does.
use eframe::egui::{
    CentralPanel, Context, Event, Frame, Pos2, RawInput, Rect, Ui,
    accesskit::{Action, ActionRequest, Node, NodeId, Role},
    vec2,
};

pub(crate) struct Look {
    pub ctx: Context,
    width: f32,
    time: f64,
    nodes: Vec<(NodeId, Node)>,
}

impl Look {
    pub fn new(width: f32) -> Self {
        let ctx = Context::default();
        ctx.enable_accesskit();
        togle_native_terminal::theme::apply_desktop(&ctx);
        Self {
            ctx,
            width,
            time: 0.,
            nodes: Vec::new(),
        }
    }

    pub fn frame(&mut self, events: Vec<Event>, add: &mut dyn FnMut(&mut Ui)) {
        self.time += 0.1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.width, 3000.))),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        let output = self.ctx.run(input, |ctx| {
            let page = CentralPanel::default().frame(Frame::NONE);
            page.show(ctx, |ui| add(ui));
        });
        if let Some(update) = output.platform_output.accesskit_update {
            self.nodes = update.nodes;
        }
    }

    pub fn show(&mut self, mut add: impl FnMut(&mut Ui)) {
        for _ in 0..2 {
            self.frame(Vec::new(), &mut add);
        }
    }

    /// Everything that is on the screen, from its top to its bottom.
    pub fn texts(&self) -> Vec<String> {
        self.nodes
            .iter()
            .filter(|(_, node)| node.role() != Role::TextRun)
            .filter_map(|(_, node)| node.label().or_else(|| node.value()))
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .collect()
    }

    pub fn says(&self, words: &str) -> bool {
        self.texts().iter().any(|text| text.contains(words))
    }

    fn control(&self, label: &str) -> Option<&(NodeId, Node)> {
        self.nodes.iter().find(|(_, node)| {
            node.label() == Some(label)
                && (node.supports_action(Action::Click) || node.supports_action(Action::Focus))
        })
    }

    /// Whether someone can use a control with this name now.
    pub fn offers(&self, label: &str) -> bool {
        self.control(label)
            .is_some_and(|(_, node)| !node.is_disabled())
    }

    #[track_caller]
    fn request(&mut self, label: &str, action: Action, add: &mut dyn FnMut(&mut Ui)) {
        let Some((target, _)) = self.control(label) else {
            panic!("no control named {label:?} in {:#?}", self.texts());
        };
        let request = ActionRequest {
            action,
            target: *target,
            data: None,
        };
        self.frame(vec![Event::AccessKitActionRequest(request)], add);
    }

    /// Presses a control and draws what comes of it.
    #[track_caller]
    pub fn press(&mut self, label: &str, mut add: impl FnMut(&mut Ui)) {
        self.request(label, Action::Click, &mut add);
        self.show(add);
    }

    #[track_caller]
    pub fn write(&mut self, label: &str, text: &str, mut add: impl FnMut(&mut Ui)) {
        self.request(label, Action::Focus, &mut add);
        self.frame(vec![Event::Text(text.to_owned())], &mut add);
        self.show(add);
    }
}
