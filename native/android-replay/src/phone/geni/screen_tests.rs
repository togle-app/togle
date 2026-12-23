//! Drives the page by the names that a screen reader speaks.
use super::super::agents::Agents;
use super::*;
use egui::{CentralPanel, Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use togle_session::AttentionId;

struct Screen {
    ctx: Context,
    chat: Panel,
    scope: DeviceGeniScope,
    agents: Agents,
    working: bool,
}

impl Screen {
    fn new() -> Self {
        let ctx = Context::default();
        ctx.enable_accesskit();
        togle_native_terminal::theme::apply(&ctx);
        let scope = DeviceGeniScope {
            grant: "g".into(),
            connection: "c".into(),
        };
        let hosts = vec![("pc".into(), "Laptop".into())];
        let mut agents = Agents::default();
        agents.configure(&hosts, &hosts, true);
        let chat = Panel {
            open: true,
            verified: true,
            chosen: Some("pc".into()),
            live_scope: Some(scope.clone()),
            skill_scope: Some(scope.clone()),
            hosts,
            ..Panel::default()
        };
        Self {
            ctx,
            chat,
            scope,
            agents,
            working: false,
        }
    }

    /// One agent on the computer waits for a review.
    fn wait_for_review(&mut self) -> AttentionId {
        let report = serde_json::from_value(serde_json::json!({
            "tasks":[{"key":"7", "title":"Invoice import", "folder":"Project",
                "agent":"claude", "state":"waiting", "mine":true, "remoteTerminal":true,
                "nativeNotice":{"id":{"session":7,"request":1},"question":false,"unread":false}}]
        }));
        self.agents.receive("pc", &report.unwrap());
        AttentionId {
            session: 7,
            request: 1,
        }
    }

    /// Returns each control's name and place, and what the page asked for.
    fn draw(&mut self, events: Vec<Event>) -> (Vec<(String, Rect)>, Option<Command>) {
        let mut command = None;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(390., 760.))),
            events,
            ..Default::default()
        };
        let output = self.ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let scope = self.scope.clone();
                command = self
                    .chat
                    .connected(ui, &self.agents, "pc", scope, self.working);
            });
        });
        let update = output.platform_output.accesskit_update.unwrap();
        let named = |node: &egui::accesskit::Node| {
            let area = node.bounds()?;
            let [left, top] = [area.x0 as f32, area.y0 as f32];
            let [right, bottom] = [area.x1 as f32, area.y1 as f32];
            let place = Rect::from_min_max(egui::pos2(left, top), egui::pos2(right, bottom));
            Some((node.label()?.to_owned(), place))
        };
        let nodes = update.nodes.iter();
        let names = nodes
            .filter(|(_, node)| !node.is_disabled())
            .filter_map(|(_, node)| named(node))
            .collect();
        (names, command)
    }

    fn sees(&mut self, label: &str) -> bool {
        self.draw(Vec::new());
        let (names, _) = self.draw(Vec::new());
        names.iter().any(|(name, _)| name == label)
    }

    /// Returns what the tap asked for.
    fn tap(&mut self, label: &str) -> Option<Command> {
        self.draw(Vec::new());
        let (names, _) = self.draw(Vec::new());
        let found = names.iter().find(|(name, _)| name == label);
        let at = found.expect(label).1.center();
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.draw(vec![Event::PointerMoved(at), press(true)]);
        self.draw(vec![press(false)]).1
    }
}

#[test]
fn the_list_follows_the_first_key_and_closing_it_keeps_only_other_words() {
    let mut screen = Screen::new();
    assert!(!screen.sees("/activity, Activity"));
    screen.tap("Ask Geni a question");
    screen.draw(vec![Event::Text("/".into())]);
    // The next frame draws the list. It does not wait for another event.
    let (names, _) = screen.draw(Vec::new());
    assert!(names.iter().any(|(name, _)| name == "/activity, Activity"));
    assert!(screen.tap("Close skills").is_none());
    assert!(screen.chat.draft.text.is_empty());
    assert!(!screen.sees("/activity, Activity"));

    screen.chat.draft.text = "Half a thought".into();
    screen.tap("Choose skill");
    assert!(screen.sees("/activity, Activity"));
    screen.tap("Close skills");
    assert_eq!(screen.chat.draft.text, "Half a thought");
    assert!(!screen.sees("/activity, Activity"));
}

#[test]
fn a_stop_during_an_answer_check_is_sent_once_when_the_connection_is_free() {
    let mut screen = Screen::new();
    screen.chat.ticket = Some("t".into());
    screen.chat.submitted = Some("What is waiting?".into());
    screen.chat.begin(true);
    screen.working = true;
    assert!(!screen.sees("Send to Geni"));
    assert!(screen.tap("Stop Geni’s answer").is_none());
    screen.working = false;
    let sent = screen.draw(Vec::new()).1;
    assert!(
        matches!(sent, Some(Command::Request(_, Request::Cancel { ticket, .. })) if ticket == "t")
    );
    assert!(screen.draw(Vec::new()).1.is_none());

    // The answer arrived first. Nothing is left to stop.
    screen.working = true;
    assert!(screen.tap("Stop Geni’s answer").is_none());
    screen.chat.ticket = None;
    screen.working = false;
    let next = screen.draw(Vec::new()).1;
    assert!(!matches!(
        next,
        Some(Command::Request(_, Request::Cancel { .. }))
    ));
}

#[test]
fn waiting_agents_stay_and_open_while_geni_answers() {
    let row = "Review, Claude Code is waiting, Invoice import · Laptop";
    let mut screen = Screen::new();
    assert!(!screen.sees(row));
    let id = screen.wait_for_review();
    assert!(screen.sees(row));
    screen.chat.ticket = Some("t".into());
    screen.chat.submitted = Some("What is waiting?".into());
    assert!(screen.sees(row));
    let opened = screen.tap(row);
    assert!(matches!(opened, Some(Command::Review(host, at)) if host == "pc" && at == id));
    assert_eq!(screen.chat.ticket.as_deref(), Some("t"));
    // A new computer or a withdrawn grant hides them at once.
    screen.chat.verified = false;
    assert!(!screen.sees(row));
}

#[test]
fn a_tap_during_an_access_check_waits_for_the_connection() {
    use togle_session::{assistant::Identity, geni_workspace::Target, memory};
    let mut screen = Screen::new();
    let saved = |name: &str| Identity {
        name: name.into(),
        at: "1".into(),
    };
    screen.chat.assistant.refresh(Some(saved("Geni")));
    screen.chat.assistant.memory.configure(true);
    let page = |screen: &mut Screen, target: Target| {
        screen.chat.assistant.open_requested(&target, "").unwrap();
        screen.draw(Vec::new()).1
    };
    let asked = page(&mut screen, Target::Preferences);
    assert!(matches!(
        asked,
        Some(Command::Request(
            _,
            Request::Memory {
                command: memory::Command::Open,
                ..
            }
        ))
    ));
    let view = memory::View {
        at: "7".into(),
        enabled: true,
        notes: Vec::new(),
        habits: Vec::new(),
        reviewable: Vec::new(),
        suggestion: None,
    };
    let Panel {
        assistant, skills, ..
    } = &mut screen.chat;
    assistant.receive_memory(view, skills);
    screen.working = true;
    assert!(screen.tap("Reset memory").is_none());
    assert!(screen.tap("Forget all").is_none());
    screen.working = false;
    let sent = screen.draw(Vec::new()).1;
    assert!(matches!(
        sent,
        Some(Command::Request(_, Request::Memory { command: memory::Command::Reset { at }, .. })) if at == "7"
    ));
    assert!(screen.draw(Vec::new()).1.is_none());
}
