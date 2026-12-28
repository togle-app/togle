//! The button for the agent and the card about a taken port, with the test as
//! the computer of the shell.
use super::*;
use crate::phone::{
    clipboard::Clipboard,
    live_terminal::shells::{ASK as ROW, Tell},
};
use eframe::egui::accesskit::{Action, ActionRequest, Node, NodeId};
use togle_session::shell::{Conflict, Helped, Holder, Offer, UNCLEAR};

const ASK: &str = "Ask Claude Code";
const COMMAND: &str = "npm run dev -- --port 3001";

/// A shell beside an agent, and everything below the bar of its page.
pub(super) struct Beside {
    pub(super) page: Page,
    width: f32,
    nodes: Vec<(NodeId, Node)>,
    #[cfg(target_os = "android")]
    android: winit::platform::android::activity::AndroidApp,
}

impl Beside {
    /// The terminal of this agent.
    pub(super) fn of(row: DeviceTask) -> Self {
        let mut page = Page::open(&KeptScreens::default(), row, None);
        page.connect();
        page.live(1_000, place(0, Wheel::History));
        Self {
            page,
            width: 390.,
            nodes: Vec::new(),
            #[cfg(target_os = "android")]
            android: Default::default(),
        }
    }

    fn open() -> Self {
        let mut beside = Self::of(agent(json!({"canSend": true})));
        beside.turns_to(Some(pane("a")));
        beside.prints("$ npm test", true);
        beside
    }

    fn turns_to(&mut self, pane: Option<String>) {
        self.page.page.requested_pane = Some(pane);
        self.draw(Vec::new());
        self.page.commands();
    }

    fn prints(&mut self, words: &str, helps: bool) {
        self.page.page.shared.mailbox().result = Some(Ok(Rendered {
            pane: self.page.page.selected_pane(),
            frame: Some(shell(words)),
            marks: Default::default(),
            place: place(0, Wheel::History),
            frame_taken: None,
            taken: None,
            instant: true,
            helps,
            history: 0,
            yolo: None,
            usage: None,
            offer: Some(offer(&["a", "b"])),
            agent_status: None,
        }));
        self.draw(Vec::new());
    }

    pub(super) fn draw(&mut self, events: Vec<Event>) -> Option<ViewAction> {
        self.page.time += 1. / 60.;
        assert!(!self.page.page.receive_screen());
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.width, HEIGHT))),
            time: Some(self.page.time),
            focused: true,
            events,
            ..Default::default()
        };
        let mut action = None;
        let page = &mut self.page.page;
        let output = self.page.ctx.run(input, |ctx| {
            let panel = egui::CentralPanel::default().frame(egui::Frame::NONE);
            panel.show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                #[cfg(target_os = "android")]
                let clipboard = Clipboard(&self.android);
                #[cfg(target_os = "ios")]
                let clipboard = Clipboard;
                let pressed = page.page(ui, clipboard, &around(None));
                action = action.take().or(pressed);
            });
        });
        self.nodes = output.platform_output.accesskit_update.unwrap().nodes;
        action
    }

    fn button(&self, name: &str) -> Option<&(NodeId, Node)> {
        self.nodes.iter().find(|(_, node)| {
            node.label() == Some(name) && node.supports_action(Action::Click) && !node.is_disabled()
        })
    }

    fn offers(&self, name: &str) -> bool {
        self.button(name).is_some()
    }

    /// From where to where the first thing with this name goes.
    #[track_caller]
    fn place(&self, name: &str) -> Rect {
        let named = |node: &&Node| node.label() == Some(name) || node.value() == Some(name);
        let mut nodes = self.nodes.iter().map(|(_, node)| node);
        let at = nodes.find(named).and_then(Node::bounds);
        let at = at.unwrap_or_else(|| panic!("no {name}"));
        let corner = |x: f64, y: f64| pos2(x as f32, y as f32);
        Rect::from_min_max(corner(at.x0, at.y0), corner(at.x1, at.y1))
    }

    #[track_caller]
    pub(super) fn press(&mut self, name: &str) -> Option<ViewAction> {
        let target = self.button(name).expect("the button").0;
        let action = self.draw(vec![Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target,
            data: None,
        })]);
        action.or_else(|| self.draw(Vec::new()))
    }

    pub(super) fn shows(&self, words: &str) -> bool {
        let mut nodes = self.nodes.iter();
        nodes.any(|(_, node)| {
            let said = node.label().or_else(|| node.value());
            said.is_some_and(|said| said.contains(words))
        })
    }

    /// What the page wants to know. It types nothing meanwhile.
    fn questions(&self) -> Vec<(Option<String>, Help, Tell)> {
        let asked = self.page.commands().into_iter();
        let asked = asked.filter_map(|message| match message {
            Message::Shell { pane, help, tell } => Some((pane, help, tell)),
            Message::Keys { .. } => panic!("the page typed by itself"),
            _ => None,
        });
        asked.collect()
    }

    /// Presses the button, and holds on to the question.
    fn asks(&mut self) -> Tell {
        // The button rests while an answer is on its way, and works again
        // with the next frame.
        assert!(self.draw(Vec::new()).is_none());
        assert!(self.press(ASK).is_none());
        let mut asked = self.questions();
        let (at, help, tell) = asked.pop().expect("a question");
        assert_eq!((at, help), (Some(pane("a")), Help::Output));
        assert!(asked.is_empty());
        tell
    }

    fn notice(&self) -> Option<String> {
        self.page.page.shared.notice().clone()
    }

    /// The screen rests until the page asks about the port.
    fn rests(&mut self) -> Tell {
        std::thread::sleep(Duration::from_millis(450));
        self.draw(Vec::new());
        let (at, help, tell) = self.questions().pop().expect("a question");
        assert_eq!((at, help), (Some(pane("a")), Help::Port));
        tell
    }
}

fn output(lines: &[&str]) -> Result<Helped, String> {
    let command = (!lines.is_empty()).then_some("npm test");
    let lines = lines.iter().map(|line| (*line).to_owned());
    Ok(Helped::Output(Output::new(command, lines, false)))
}

#[test]
fn the_last_output_leads_to_the_draft_of_the_agent_once() {
    let mut beside = Beside::open();
    let tell = beside.asks();
    assert!(!beside.offers(ASK), "one question at a time");
    tell.send(output(&["1 failed"])).unwrap();
    let Some(ViewAction::Ask { output, name }) = beside.draw(Vec::new()) else {
        panic!("the output leads to the conversation");
    };
    assert_eq!(
        (output.lines, name.as_str()),
        (vec!["1 failed".into()], "Shell")
    );
    assert!(beside.draw(Vec::new()).is_none());
    assert!(beside.offers(ASK) && beside.questions().is_empty());
}

/// The tabs stand above the screen. The button has a row of its own below it,
/// and the line with the tools stays under that.
#[test]
fn the_button_stands_between_the_screen_and_the_line_below_it() {
    for width in [320., 360., 390., 412.] {
        let mut beside = Beside::open();
        beside.width = width;
        beside.draw(Vec::new());
        beside.draw(Vec::new());
        let row = HEIGHT - FOOT - ROW;
        let button = beside.place(ASK);
        assert!(button.top() >= row - 0.5, "{width}: {button:?}");
        assert!(
            button.bottom() <= HEIGHT - FOOT + 0.5,
            "{width}: {button:?}"
        );
        assert!(button.right() <= width - SIDE + 0.5, "{width}: {button:?}");
        for tab in ["Claude Code", "Shell", "New shell tab"] {
            let tab = beside.place(tab);
            assert!(tab.bottom() <= STRIP + 0.5, "{width}: {tab:?}");
        }
        for tool in ["Connected", "Chat", "Select", "Paste", "Open keyboard"] {
            let tool = beside.place(tool);
            assert!(tool.top() >= HEIGHT - FOOT - 0.5, "{width}: {tool:?}");
        }
        // The keys take the place of the line, and the screen that of the
        // button.
        beside.press("Open keyboard");
        beside.draw(Vec::new());
        assert!(beside.offers("Stop typing") && !beside.offers(ASK));
        beside.press("Stop typing");
        beside.draw(Vec::new());
        assert!(beside.offers("Open keyboard") && beside.offers(ASK));
    }
}

#[test]
fn only_a_shell_whose_agent_can_read_a_draft_has_the_button() {
    let mut beside = Beside::open();
    assert!(beside.offers(ASK));
    // An older Togle on that computer doesn't know the question.
    beside.prints("$ npm test", false);
    assert!(!beside.offers(ASK));
    beside.prints("$ npm test", true);
    assert!(beside.offers(ASK));
    beside.page.page.task.can_send = false;
    beside.draw(Vec::new());
    assert!(!beside.offers(ASK));
    beside.page.page.task.can_send = true;
    // A plain terminal has no agent.
    let agent = std::mem::replace(&mut beside.page.page.task.agent, "terminal".into());
    beside.draw(Vec::new());
    assert!(!beside.shows("Ask "));
    beside.page.page.task.agent = agent;
    // The keys stand there while someone types.
    beside.page.page.keys.active = true;
    beside.draw(Vec::new());
    assert!(!beside.offers(ASK) && beside.offers("Stop typing"));
    beside.page.page.keys.active = false;
    // The agent itself answers in its own words.
    beside.turns_to(None);
    beside.prints("Codex", false);
    assert!(!beside.offers(ASK));
}

#[test]
fn an_answer_that_brings_nothing_says_why_and_changes_no_draft() {
    let mut beside = Beside::open();
    let refused = "An agent runs in this terminal.";
    for (said, words) in [
        (output(&[]), "This terminal has printed nothing yet."),
        (Err(refused.to_owned()), refused),
        (Ok(Helped::Port(None)), UNCLEAR),
    ] {
        let tell = beside.asks();
        tell.send(said).unwrap();
        assert!(beside.draw(Vec::new()).is_none());
        assert_eq!(beside.notice().as_deref(), Some(words));
    }
    // The worker had no answer.
    *beside.page.page.shared.notice() = None;
    drop(beside.asks());
    assert!(beside.draw(Vec::new()).is_none());
    assert_eq!(beside.notice().as_deref(), Some(UNCLEAR));
    // The agent stopped taking messages meanwhile.
    let tell = beside.asks();
    beside.page.page.task.can_send = false;
    tell.send(output(&["1 failed"])).unwrap();
    assert!(beside.draw(Vec::new()).is_none());
    assert!(
        beside
            .notice()
            .unwrap()
            .contains("can’t write to this agent")
    );
}

#[test]
fn an_answer_for_a_terminal_that_nobody_sees_any_more_goes_nowhere() {
    let mut beside = Beside::open();
    let tell = beside.asks();
    beside.turns_to(Some(pane("b")));
    assert!(tell.send(output(&["1 failed"])).is_err());
    beside.turns_to(Some(pane("a")));
    beside.prints("$ npm test", true);
    let tell = beside.asks();
    beside.page.page.hide();
    assert!(tell.send(output(&["1 failed"])).is_err());
    assert!(beside.draw(Vec::new()).is_none());
}

#[test]
fn a_right_that_ended_takes_the_button_and_the_question_away() {
    let mut beside = Beside::open();
    let tell = beside.asks();
    let why = "Terminal access is unavailable.".to_owned();
    let kept = beside.page.kept.clone();
    beside
        .page
        .page
        .shared
        .withdraw(&kept, "pc", "7", Some(why.clone()));
    assert!(beside.draw(Vec::new()).is_none());
    assert!(tell.send(output(&["1 failed"])).is_err());
    assert!(beside.shows(&why) && !beside.shows("Ask "));
    assert!(beside.draw(Vec::new()).is_none());
    assert!(beside.questions().is_empty());
}

fn taken(holder: Holder) -> Conflict {
    Conflict {
        number: 4,
        port: 3000,
        holder,
        offer: Offer::Command {
            port: 3001,
            command: COMMAND.into(),
        },
    }
}

#[test]
fn a_taken_port_offers_a_command_that_the_person_starts() {
    const TAKEN: &str = "Port 3000 is already in use on Studio PC.";
    let mut beside = Beside::open();
    beside.prints("Error: listen EADDRINUSE", true);
    let tell = beside.rests();
    let found = taken(Holder::Program("node.exe".into()));
    tell.send(Ok(Helped::Port(Some(found)))).unwrap();
    beside.draw(Vec::new());
    assert!(beside.shows(TAKEN) && beside.shows("node.exe uses it, outside Togle."));
    // The card stands over the screen, and leaves the rest free.
    beside.draw(Vec::new());
    let screen = STRIP - 0.5..=HEIGHT - FOOT - ROW + 0.5;
    for part in [TAKEN, "Use port 3001"].map(|name| beside.place(name)) {
        assert!(screen.contains(&part.top()) && screen.contains(&part.bottom()));
    }
    assert!(beside.press("Use port 3001").is_none());
    let mut asked = beside.questions();
    let (_, help, tell) = asked.pop().expect("a question");
    let free = Help::Free {
        number: 4,
        port: 3001,
    };
    assert_eq!((help, asked.len()), (free, 0));
    tell.send(Ok(Helped::Typed)).unwrap();
    beside.draw(Vec::new());
    beside.draw(Vec::new());
    assert!(beside.shows("Press Enter to start it."));
    assert!(beside.offers("Stop typing"), "the keyboard is open");
    assert!(beside.questions().is_empty());
}

#[test]
fn a_port_of_another_tab_leads_there() {
    let mut beside = Beside::open();
    let held = |beside: &Beside, holder: Holder| beside.page.page.held(&holder);
    let other = Holder::Pane(Some(pane("b")));
    let name = "Shell".to_owned();
    assert_eq!(
        held(&beside, other.clone()),
        ("Shell uses it.".into(), Some((Some(pane("b")), name)))
    );
    let agent = "the terminal of Claude Code".to_owned();
    assert_eq!(
        held(&beside, Holder::Pane(None)),
        (
            "The terminal of Claude Code uses it.".into(),
            Some((None, agent))
        )
    );
    for (holder, words) in [
        (Holder::Pane(Some(pane("a"))), "this terminal started"),
        (Holder::Pane(Some(pane("c"))), "Another terminal of Togle"),
        (Holder::Elsewhere, "Another terminal of Togle"),
    ] {
        let (said, go) = held(&beside, holder);
        assert!(said.contains(words) && go.is_none(), "{said}");
    }
    beside.prints("Error: listen EADDRINUSE", true);
    let tell = beside.rests();
    tell.send(Ok(Helped::Port(Some(taken(other))))).unwrap();
    beside.draw(Vec::new());
    beside.press("Go to Shell");
    beside.draw(Vec::new());
    assert_eq!(beside.page.page.selected_pane(), Some(pane("b")));
    assert!(!beside.shows("Port 3000"), "the card stays with its shell");
}
