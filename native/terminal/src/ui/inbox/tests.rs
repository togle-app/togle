use super::*;
use egui::{Context, Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, pos2};
use togle_session::{InboxRole, InboxTurn};

struct Page {
    ctx: Context,
    editor: InboxEditor,
    view: InboxDiscussion,
    handled: bool,
}

impl Page {
    fn new() -> Self {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        Self {
            ctx,
            editor: InboxEditor::default(),
            view: InboxDiscussion {
                channel: "mail".into(),
                revision: "one".into(),
                turns: vec![turn(
                    InboxRole::Update,
                    "Review dates\nCheck the deadline.",
                    10,
                )],
                waiting: false,
                can_ask: true,
                task: None,
                notice: None,
            },
            handled: false,
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> (FullOutput, Option<InboxAction>) {
        let mut action = None;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(700., 620.))),
            focused: true,
            events,
            ..Default::default()
        };
        let output = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let options = InboxOptions {
                    scope: "local",
                    label: "Email · Work",
                    service: Some(Service::Email),
                    topic: Some(InboxTopic {
                        title: "Review dates",
                        sender: Some("Maya"),
                        due: None,
                        handled: self.handled,
                    }),
                    allow_task: true,
                    zone: Some(chrono_tz::UTC),
                };
                let next = self
                    .editor
                    .show(ui, Density::Desktop, &self.view, options, |_| {});
                action = next.or(action.take());
            });
        });
        (output, action)
    }

    fn click(&mut self, label: &str) -> Option<InboxAction> {
        self.frame(vec![]);
        let at = labels(&self.frame(vec![]).0, label)[0];
        self.frame(vec![Event::PointerMoved(at), press(at, true)]);
        self.frame(vec![press(at, false)]).1
    }
}

fn turn(role: InboxRole, text: &str, at: i64) -> InboxTurn {
    InboxTurn {
        role,
        text: text.into(),
        at,
        run: None,
    }
}

fn press(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn labels(output: &FullOutput, label: &str) -> Vec<Pos2> {
    let text = |shape: &egui::epaint::ClippedShape| match &shape.shape {
        egui::Shape::Text(text) if text.galley.text() == label => {
            Some(text.visual_bounding_rect().center())
        }
        _ => None,
    };
    output.shapes.iter().filter_map(text).collect()
}

#[test]
fn an_update_offers_one_private_draft_until_a_newer_update_arrives() {
    let mut page = Page::new();
    let Some(InboxAction::Change(InboxCommand::Ask { text, draft, .. })) =
        page.click("Draft reply")
    else {
        panic!("a request for a private draft");
    };
    assert!(draft && text == "Draft a reply");
    page.view
        .turns
        .push(turn(InboxRole::Draft, "Friday works.", 12));
    page.frame(vec![]);
    let drafted = page.frame(vec![]).0;
    assert!(labels(&drafted, "Draft reply").is_empty());
    assert_eq!(labels(&drafted, "Private draft").len(), 1);
    assert_eq!(labels(&drafted, "Mark handled").len(), 1);
    page.view
        .turns
        .push(turn(InboxRole::Update, "Dates moved\nReview again.", 20));
    page.frame(vec![]);
    let newer = page.frame(vec![]).0;
    assert_eq!(labels(&newer, "Draft reply").len(), 1);
    let actions = labels(&newer, "Mark handled");
    assert_eq!(actions.len(), 1, "only the latest update has actions");
    assert!(actions[0].y > labels(&newer, "Review again.")[0].y);
}

#[test]
fn actions_change_the_reviewed_revision_and_open_a_linked_task() {
    let mut page = Page::new();
    assert!(matches!(
        page.click("Mark handled"),
        Some(InboxAction::Change(InboxCommand::SetHandled { handled: true, revision }))
            if revision == "one"
    ));
    page.handled = true;
    assert!(matches!(
        page.click("Mark unhandled"),
        Some(InboxAction::Change(InboxCommand::SetHandled {
            handled: false,
            ..
        }))
    ));
    assert!(matches!(
        page.click("Make task"),
        Some(InboxAction::Change(InboxCommand::CreateTask { .. }))
    ));
    page.view.task = Some(4);
    assert!(matches!(
        page.click("View task"),
        Some(InboxAction::OpenTask(4))
    ));
    page.view.waiting = true;
    assert!(page.click("Draft reply").is_none());
    assert!(page.click("Mark unhandled").is_none());
}

#[test]
fn enter_sends_one_question_and_the_host_receipt_clears_it() {
    let mut page = Page::new();
    page.frame(vec![]);
    let composer = labels(&page.frame(vec![]).0, "Ask about Maya…")[0];
    page.frame(vec![Event::PointerMoved(composer), press(composer, true)]);
    page.frame(vec![press(composer, false)]);
    page.frame(vec![Event::Text("Is Friday safe?".into())]);
    let enter = |pressed| Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let Some(InboxAction::Change(command)) = page.frame(vec![enter(true), enter(false)]).1 else {
        panic!("one question");
    };
    assert!(
        matches!(&command, InboxCommand::Ask { text, draft: false, .. } if text == "Is Friday safe?")
    );
    assert!(page.frame(vec![]).1.is_none());
    assert!(page.editor.has_input(), "kept until the host accepts it");
    page.editor.accepted("local", "mail", &command);
    assert!(!page.editor.has_input());
}

#[test]
fn an_agent_overview_opens_the_update_it_names() {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    let draw = |updates: &[&str], reviewed, events| {
        let mut open = None;
        let output = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_max(Pos2::ZERO, pos2(500., 400.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let overview = InboxOverview {
                        service: Some(Service::Slack),
                        updates,
                        reviewed,
                        checking: false,
                        problem: None,
                    };
                    open = overview.show(ui, Density::Desktop, |_| {});
                });
            },
        );
        (output, open)
    };
    let updates = ["First update", "Second update"];
    let output = draw(&updates, true, vec![]).0;
    assert_eq!(labels(&output, "2 updates to review.").len(), 1);
    let at = labels(&output, "Second update")[0];
    draw(
        &updates,
        true,
        vec![Event::PointerMoved(at), press(at, true)],
    );
    assert_eq!(draw(&updates, true, vec![press(at, false)]).1, Some(1));
    let empty = |reviewed| draw(&[], reviewed, vec![]).0;
    let none = "No open updates. Ask a question or check for new activity.";
    let first = "Run the first check to see what needs your attention.";
    assert_eq!(labels(&empty(true), none).len(), 1);
    assert_eq!(labels(&empty(false), first).len(), 1);
}
