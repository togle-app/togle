use super::*;
use eframe::egui::{self, accesskit};
use togle_session::{
    PairedChatPrompt, PairedChatReceipt, PairedChatRequest, PairedQueue, SecretText, TerminalNeed,
    whole,
};

fn window() -> egui::Context {
    let ctx = egui::Context::default();
    togle_native_terminal::theme::apply(&ctx);
    ctx.enable_accesskit();
    ctx
}

/// The conversation as a screen reader finds it.
struct Screen {
    nodes: Vec<(accesskit::NodeId, String)>,
    pressed: view::Pressed,
}

impl Screen {
    fn has(&self, text: &str) -> bool {
        self.nodes.iter().any(|(_, label)| label.contains(text))
    }
}

/// A conversation in a window, and what this computer may do with it.
struct Desk {
    ctx: egui::Context,
    chat: ChatControls,
    terminal: bool,
    run_by: RunBy,
}

impl Desk {
    fn new(view: PairedChat, terminal: bool) -> Self {
        let chat = ChatControls {
            view,
            ..ChatControls::default()
        };
        let ctx = window();
        let mut desk = Self {
            ctx,
            chat,
            terminal,
            run_by: RunBy::Togle,
        };
        desk.look();
        desk
    }

    fn look(&mut self) -> Screen {
        self.frame(Report::Current, Vec::new())
    }

    fn frame(&mut self, report: Report<'_>, events: Vec<egui::Event>) -> Screen {
        let (chat, terminal, run_by) = (&mut self.chat, self.terminal, self.run_by);
        let mut pressed = view::Pressed::default();
        // Only what is in view gets announced, so a whole request has to fit.
        let size = egui::vec2(640., 760.);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let output = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let pane = ChatPane {
                    chat: &mut *chat,
                    agent: "Claude Code",
                    device: "Fixture VPS",
                    server: true,
                    report,
                    terminal,
                    quotes: true,
                    run_by,
                };
                let now = pane.show(ui);
                // Only the first pass of a frame has its events.
                if ui.ctx().current_pass_index() == 0 {
                    pressed = now;
                }
            });
        });
        let update = output.platform_output.accesskit_update.unwrap();
        let nodes = update.nodes.iter().filter_map(|(id, node)| {
            let label = node.label().or(node.value())?;
            Some((*id, label.to_owned()))
        });
        Screen {
            nodes: nodes.collect(),
            pressed,
        }
    }

    fn press(&mut self, label: &str) -> view::Pressed {
        let screen = self.look();
        let node = screen.nodes.iter().find(|(_, text)| text == label);
        let (target, _) = *node.as_ref().unwrap_or_else(|| {
            panic!("missing {label} in {:?}", screen.nodes);
        });
        let request = accesskit::ActionRequest {
            target: *target,
            action: accesskit::Action::Click,
            data: None,
        };
        let event = egui::Event::AccessKitActionRequest(request);
        self.frame(Report::Current, vec![event]).pressed
    }

    fn write_answer(&mut self, text: &str) {
        let screen = self.look();
        let target = screen
            .nodes
            .iter()
            .find(|(_, text)| text == "Your answer")
            .unwrap()
            .0;
        let request = accesskit::ActionRequest {
            target,
            action: accesskit::Action::Focus,
            data: None,
        };
        let event = egui::Event::AccessKitActionRequest(request);
        self.frame(Report::Current, vec![event]);
        let screen = self.frame(Report::Current, vec![egui::Event::Text(text.into())]);
        assert!(screen.pressed.action.is_none());
        assert!(self.look().has("Discard answer"));
    }
}

/// Claude Code has the conversation open in a terminal over there.
fn in_terminal(token: &str, interrupts: bool) -> PairedChat {
    let conversation = "c".repeat(64);
    let offer = togle_session::CliContinuation {
        conversation: conversation.clone(),
        token: SecretText(token.repeat(43)),
    };
    PairedChat {
        conversation: Some(conversation),
        working: interrupts,
        takeover: Some(togle_session::CliTakeover {
            offer: Some(offer),
            interrupts,
        }),
        ..PairedChat::default()
    }
}

#[test]
fn control_of_a_terminal_session_is_taken_after_its_turn_or_with_a_question() {
    let mut desk = Desk::new(in_terminal("A", false), false);
    desk.run_by = RunBy::Person;
    let screen = desk.look();
    assert!(screen.has("Runs in a terminal on Fixture VPS"));
    assert!(screen.has("Take control ends it there and opens the same conversation in Togle."));
    assert!(!screen.has("Reply to the agent"));
    let request = desk.press("Take control").action.expect("a request");
    assert!(
        matches!(&request, PairedChatAction::TakeOver { takeover } if !takeover.interrupts),
        "{request:?}"
    );
    desk.chat.started(&request, None);
    let screen = desk.look();
    assert!(screen.has("Opening this conversation on Fixture VPS…"));
    assert!(desk.press("Opening…").action.is_none());
    desk.chat
        .finished(Some("Claude Code did not close.".into()));
    let screen = desk.look();
    assert!(screen.has("Claude Code did not close.") && screen.has("Take control"));

    // A turn runs now, so the first press only says what ends.
    desk.chat.confirm(in_terminal("B", true));
    assert!(desk.press("Take control").action.is_none());
    let screen = desk.look();
    assert!(screen.has("Taking control stops the current turn on Fixture VPS"));
    assert!(!screen.has("Take control"));
    assert!(desk.press("Cancel").action.is_none());
    assert!(desk.look().has("Take control"));
    assert!(desk.press("Take control").action.is_none());
    // The question stays through a report of the same turn.
    desk.chat.confirm(in_terminal("B", true));
    let request = desk.press("Stop turn and take control").action;
    assert!(matches!(
        request,
        Some(PairedChatAction::TakeOver { takeover }) if takeover.interrupts
    ));
    // Once the turn is over, nothing has to be asked.
    assert!(desk.press("Take control").action.is_none());
    desk.chat.confirm(in_terminal("C", false));
    assert!(!desk.look().has("Taking control stops"));
    assert!(desk.press("Take control").action.is_some());

    let mut busy = in_terminal("D", false);
    busy.takeover.as_mut().unwrap().offer = None;
    desk.chat.confirm(busy);
    let screen = desk.look();
    assert!(screen.has("You can take control after its background commands finish."));
    assert!(!screen.has("Take control"));

    // A question is answered where the agent asks it.
    let mut asks = in_terminal("E", false);
    asks.takeover.as_mut().unwrap().offer = None;
    asks.asks = Some(TerminalNeed::Input);
    desk.chat.confirm(asks);
    let screen = desk.look();
    assert!(screen.has(
        "Claude Code needs your input in Terminal. It runs in its own window on Fixture VPS, where it is answered."
    ));
    assert!(!screen.has("Runs in a terminal"));
}

#[test]
fn an_agent_without_a_window_opens_from_here() {
    let mut view = in_terminal("A", true);
    let takeover = view.takeover.take().unwrap();
    view.continuation = takeover.offer;
    view.background = true;
    let mut desk = Desk::new(view, false);
    desk.run_by = RunBy::Nobody;
    let screen = desk.look();
    assert!(screen.has("Runs in the background"));
    assert!(screen.has("Open this session on Fixture VPS to reply here."));
    let request = desk.press("Open session").action;
    assert!(matches!(request, Some(PairedChatAction::Continue { .. })));
    desk.chat.view.asks = Some(TerminalNeed::Input);
    let screen = desk.look();
    assert!(screen.has("Waits for you in the background"));
    assert!(!screen.has("needs your input"));
}

#[test]
fn a_conversation_that_takes_no_replies_says_why() {
    let mut desk = Desk::new(PairedChat::default(), false);
    for (run_by, words) in [
        (
            RunBy::Person,
            "It runs in its own window on Fixture VPS, where it is answered.",
        ),
        (RunBy::Togle, "Remote actions are off on Fixture VPS."),
        (
            RunBy::Nobody,
            "Read-only conversation. Continue this session on Fixture VPS.",
        ),
    ] {
        desk.run_by = run_by;
        assert!(desk.look().has(words), "{run_by:?}");
    }
    desk.chat.confirm(working());
    assert!(!desk.look().has("Read-only"));
}

fn working() -> PairedChat {
    PairedChat {
        can_send: true,
        can_stop: true,
        turn: Some("2".into()),
        working: true,
        ..PairedChat::default()
    }
}

#[test]
fn a_working_agent_can_be_stopped_once_until_the_next_report() {
    let mut desk = Desk::new(working(), true);
    let request = desk.press("Stop").action.expect("a request");
    assert!(
        matches!(&request, PairedChatAction::Stop { turn } if turn.as_deref() == Some("2")),
        "it names the turn on the page"
    );
    desk.chat.started(&request, None);
    assert!(desk.look().has("Stopping"));
    desk.chat.finished(None);
    // The device has the key press. The turn may still take a moment to end.
    assert!(desk.look().has("Stopping"));
    assert!(desk.look().has("Reply to the agent"));
    desk.chat.confirm(PairedChat {
        stopping: true,
        ..working()
    });
    assert!(desk.look().has("Stopping"));
    desk.chat.confirm(PairedChat {
        can_send: true,
        ..PairedChat::default()
    });
    let screen = desk.look();
    assert!(!screen.has("Stop") && screen.has("Send"));

    desk.chat.confirm(working());
    desk.chat.started(&request, None);
    desk.chat
        .finished(Some("The device did not answer.".into()));
    assert!(desk.look().has("The device did not answer."));
    assert!(!desk.look().has("Stopping"));
}

#[test]
fn the_queue_of_the_device_names_the_list_that_a_person_saw() {
    let queue = PairedQueue {
        revision: "r".repeat(43),
        messages: vec!["Run the tests".into(), "Then update the notes".into()],
        can_send: true,
        note: None,
    };
    let view = || PairedChat {
        queue: Some(queue.clone()),
        // Its words stand in the queue.
        receipts: vec![PairedChatReceipt {
            id: "a".repeat(24),
            state: PairedReplyState::Queued,
            cursor: None,
            text: None,
        }],
        can_send: true,
        ..PairedChat::default()
    };
    let mut desk = Desk::new(view(), true);
    let screen = desk.look();
    assert!(screen.has("Queued messages, 2") && screen.has("Then update the notes"));
    assert!(!screen.has("Remove all") && !screen.has("Edit queued message 1"));
    match desk.press("Send now").action {
        Some(PairedChatAction::SendQueued { revision }) => assert_eq!(revision, queue.revision),
        other => panic!("{other:?}"),
    }
    let request = desk.press("Remove queued message 1").action.unwrap();
    assert!(
        matches!(&request, PairedChatAction::RemoveQueued { revision, index: 0 }
        if *revision == queue.revision)
    );
    desk.chat.started(&request, None);
    let screen = desk.look();
    assert!(screen.has("Queued messages, 1") && !screen.has("Run the tests"));
    // The device refused. Its list still stands.
    let changed = "The queue changed. Check it and try again.";
    desk.chat.finished(Some(changed.into()));
    desk.chat.confirm(view());
    assert!(desk.look().has("Run the tests"));
}

#[test]
fn a_question_on_the_agents_screen_takes_the_place_of_the_reply_box() {
    let asks = || PairedChat {
        asks: Some(TerminalNeed::Approval),
        holds: true,
        state: Some("waiting".into()),
        ..working()
    };
    let text = "Claude Code needs approval in Terminal.";
    let mut desk = Desk::new(asks(), true);
    let screen = desk.look();
    assert!(screen.has(text) && !screen.has("Reply to the agent"));
    assert!(desk.press("Open agent").terminal);
    assert!(matches!(
        desk.press("Stop").action,
        Some(PairedChatAction::Stop { .. })
    ));
    desk.press("Queue for later");
    let screen = desk.look();
    assert!(screen.has("Reply to the agent") && screen.has("Hide queue box"));
    // The next question starts with a closed box again.
    desk.chat.confirm(working());
    desk.chat.confirm(asks());
    assert!(!desk.look().has("Hide queue box"));

    let mut desk = Desk::new(asks(), false);
    let screen = desk.look();
    assert!(!screen.has("Open agent"));
    assert!(screen.has("A command decision is pending on Fixture VPS."));
}

/// That computer says why the command shows only there. This one can still say
/// no.
#[test]
fn a_command_that_stays_on_its_device_is_refused_from_here() {
    let asks = || PairedChat {
        asks: Some(TerminalNeed::Approval),
        refusal: Some(whole::Refusal {
            request: "8".into(),
            why: whole::Unseen::Hidden,
            token: SecretText("t".repeat(43)),
        }),
        state: Some("waiting".into()),
        ..working()
    };
    let mut desk = Desk::new(asks(), true);
    let why = whole::Unseen::Hidden.words();
    let text = format!("Claude Code needs approval in Terminal. {why}");
    let screen = desk.look();
    assert!(screen.has(&text) && screen.has("Refuse"));
    assert!(!screen.has("Approve once") && !screen.has("Open agent"));
    assert!(desk.press("Open session").terminal);
    let action = desk.press("Refuse").action.expect("a refusal");
    let PairedChatAction::Decide {
        request,
        approval,
        allow: false,
    } = &action
    else {
        panic!("{action:?}");
    };
    assert_eq!((&**request, approval.0.len()), ("8", 43));
    desk.chat.started(&action, None);
    assert!(desk.press("Refusing…").action.is_none());
    desk.chat.finished(None);
    assert!(!desk.look().has("Refuse"));

    // Without Terminal access the way there is on that computer.
    let mut desk = Desk::new(asks(), false);
    let screen = desk.look();
    assert!(!screen.has("Open session") && screen.has("Refuse"));
}

#[test]
fn a_missing_report_shows_its_reason_and_reads_again_on_request() {
    let mut desk = Desk::new(PairedChat::default(), false);
    let screen = desk.frame(Report::Reading, Vec::new());
    assert!(screen.has("Reading the conversation…") && !screen.has("Nothing yet."));
    assert!(desk.look().has("Nothing yet."));
    let offline = Report::Unavailable("The device is offline.");
    let screen = desk.frame(offline, Vec::new());
    let again = screen.nodes.iter().find(|(_, text)| text == "Try again");
    let request = accesskit::ActionRequest {
        target: again.expect("a way to read it again").0,
        action: accesskit::Action::Click,
        data: None,
    };
    let event = egui::Event::AccessKitActionRequest(request);
    assert!(screen.has("The device is offline.") && !screen.pressed.refresh);
    assert!(desk.frame(offline, vec![event]).pressed.refresh);
}

#[test]
fn saved_snapshots_keep_unsaved_local_text_separate_from_a_conflict() {
    let mut chat = ChatControls::default();
    let view = |scope: &str, version, draft: &str| PairedChat {
        draft: Some(PairedChatDraft {
            scope: scope.into(),
            runner: "codex".into(),
            conversation: "f".repeat(64),
            version,
            text: draft.into(),
            quote: None,
            pending: None,
        }),
        ..PairedChat::default()
    };
    chat.confirm(view("scope-one", 1, "Saved text"));
    assert_eq!(chat.local.draft, "Saved text");
    chat.local.draft = "My unsaved edit".into();
    chat.confirm(view("scope-one", 2, "Another window's draft"));
    assert_eq!(chat.local.draft, "My unsaved edit");
    assert_eq!(chat.local.saved.as_ref().unwrap().version, 2);
    assert!(chat.draft_unsaved());
    chat.confirm(view("scope-two", 0, ""));
    assert_eq!(chat.local.draft, "My unsaved edit");
    assert!(chat.local.changed_scope);
}

#[test]
fn quote_only_edits_survive_navigation_and_conflicts_but_never_cross_pairings() {
    let mut chat = ChatControls::default();
    let quote = togle_session::Quote::from_visible_text("original");
    let view = |scope: &str, version| PairedChat {
        accepts_quotes: true,
        can_send: true,
        draft: Some(PairedChatDraft {
            scope: scope.into(),
            runner: "codex".into(),
            conversation: "a".repeat(64),
            version,
            text: String::new(),
            quote: None,
            pending: None,
        }),
        ..PairedChat::default()
    };
    chat.confirm(view("first", 0));
    chat.local.quote = quote.clone();
    assert!(chat.draft_unsaved() && chat.local.unsaved());
    chat.local = chat.leave().unwrap();
    chat.confirm(view("first", 1));
    assert!(chat.draft_unsaved());
    assert_eq!(chat.local.quote, quote);
    chat.confirm(view("second", 0));
    assert!(chat.local.changed_scope);
    assert_eq!(chat.local.quote, quote);
    let saved = chat.local.saved.as_ref().unwrap().clone();
    chat.local.follow(saved, true);
    assert!(chat.local.quote.is_none() && !chat.local.unsaved());
}

#[test]
fn unresolved_reply_survives_navigation_and_only_its_receipt_changes_it() {
    let mut chat = ChatControls::default();
    chat.local.draft = "Original text".into();
    chat.submitted(true, Some("original".into()));
    chat.local.draft = "Next draft".into();
    assert!(chat.waiting_for_receipt());
    let local = chat.leave().unwrap();
    assert_eq!(local.local_reply.as_ref().unwrap().text, "Original text");
    assert!(local.local_reply.as_ref().unwrap().status == LocalDelivery::Unconfirmed);
    chat.local = local;
    let report = |id: &str, state| PairedChat {
        receipts: vec![togle_session::PairedChatReceipt {
            id: id.into(),
            state,
            cursor: None,
            text: None,
        }],
        ..PairedChat::default()
    };
    chat.confirm(report("unrelated", PairedReplyState::Delivered));
    chat.confirm(report("original", PairedReplyState::Unconfirmed));
    assert!(chat.waiting_for_receipt());
    chat.confirm(report("original", PairedReplyState::Queued));
    assert!(!chat.waiting_for_receipt());
    assert_eq!(chat.local.draft, "Next draft");
}

#[test]
fn paired_chat_renders_clickable_send_and_review_controls() {
    let mut chat = ChatControls {
        local: LocalChat {
            draft: "Fixture reply".into(),
            ..LocalChat::default()
        },
        view: PairedChat {
            can_send: true,
            pending: vec![PairedChatRequest {
                id: "7".into(),
                prompt: PairedChatPrompt::Command {
                    command: "git status".into(),
                    folder: "/fixture".into(),
                    approval: SecretText("x".repeat(43)),
                    danger: None,
                    connector: None,
                    note: None,
                },
            }],
            ..PairedChat::default()
        },
        ..ChatControls::default()
    };
    let ctx = window();
    let mut draw = |events| {
        let mut request = None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(530.0, 325.0),
                )),
                events,
                ..egui::RawInput::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let pane = ChatPane {
                        chat: &mut chat,
                        agent: "Codex",
                        device: "Fixture VPS",
                        server: true,
                        report: Report::Current,
                        terminal: false,
                        quotes: true,
                        run_by: RunBy::Togle,
                    };
                    request = pane.show(ui).action;
                });
            },
        );
        (output, request)
    };
    draw(vec![]);
    for label in ["Send", "Approve once", "Deny"] {
        let (output, _) = draw(vec![]);
        let control = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label))
            .unwrap_or_else(|| panic!("missing accessible {label}"))
            .1
            .bounds()
            .unwrap();
        let position = egui::pos2(
            ((control.x0 + control.x1) * 0.5) as f32,
            ((control.y0 + control.y1) * 0.5) as f32,
        );
        if label == "Send" {
            // The desktop composer has a round button.
            assert!(output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Circle(button)
                    if button.center.distance(position) < 1. && button.radius <= 15.
                        && shape.clip_rect.contains(position))
            }));
        } else {
            let bounds = output
                .shapes
                .iter()
                .find_map(|shape| {
                    let egui::Shape::Text(text) = &shape.shape else {
                        return None;
                    };
                    if text.galley.text() != label {
                        return None;
                    }
                    let bounds = text.visual_bounding_rect();
                    assert!(shape.clip_rect.contains_rect(bounds), "{label} is clipped");
                    Some(bounds)
                })
                .expect("visible paired Chat button");
            assert!(
                bounds.expand(4.).contains(position),
                "{label} is off-center"
            );
        }
        let pointer = |pressed| egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(vec![egui::Event::PointerMoved(position), pointer(true)]);
        let (_, request) = draw(vec![pointer(false)]);
        match (label, request) {
            ("Send", Some(PairedChatAction::Send { text, quote: None })) => {
                assert_eq!(text, "Fixture reply")
            }
            (
                "Approve once" | "Deny",
                Some(PairedChatAction::Decide {
                    request,
                    approval,
                    allow,
                }),
            ) => {
                assert_eq!(request, "7");
                assert_eq!(approval.0, "x".repeat(43));
                assert_eq!(allow, label == "Approve once");
            }
            _ => panic!("{label} did not send its action"),
        }
    }
}

fn said(id: &str) -> togle_session::PairedChatMessage {
    togle_session::PairedChatMessage {
        meta: Default::default(),
        user: true,
        text: format!("Question {id}"),
        cursor: Some(id.into()),
        sender: None,
    }
}

fn report(ids: std::ops::Range<u8>) -> PairedChat {
    PairedChat {
        messages: ids.clone().map(|id| said(&id.to_string())).collect(),
        earlier: (ids.start > 0).then(|| ids.start.to_string()),
        shares_history: true,
        conversation: Some("c".repeat(64)),
        ..PairedChat::default()
    }
}

fn page(ids: std::ops::Range<u8>) -> PairedChatPage {
    let report = report(ids);
    PairedChatPage {
        conversation: report.conversation,
        messages: report.messages,
        earlier: report.earlier,
    }
}

#[test]
fn earlier_turns_of_a_device_show_on_request_and_lead_up_to_its_report() {
    let mut desk = Desk::new(PairedChat::default(), true);
    desk.chat.confirm(report(6..9));
    assert_eq!(desk.chat.earlier_than(), Some("6"));
    assert!(desk.press("Show earlier messages").earlier);
    desk.chat.earlier_asked(Some(4));
    let reading = desk.look();
    assert!(reading.has("Reading earlier messages…") && !reading.has("Show earlier messages"));
    // The device answers after the next report moved on.
    desk.chat.confirm(report(7..10));
    assert_eq!(desk.chat.earlier_ticket(), Some(4));
    desk.chat.earlier_answered(Some(page(3..6)));
    desk.chat.earlier_asked(None);
    let screen = desk.look();
    assert!(screen.has("Earlier messages are unavailable. Try again."));
    assert!(screen.has("Show earlier messages"));
}

#[test]
fn earlier_turns_stay_until_the_device_no_longer_shares_them() {
    let shown = |chat: &ChatControls| {
        let older = chat.history.messages().iter().chain(&chat.view.messages);
        older
            .filter_map(|row| row.cursor.clone())
            .collect::<Vec<_>>()
    };
    let ids = |range: std::ops::Range<u8>| range.map(|id| id.to_string()).collect::<Vec<_>>();
    let loaded = || {
        let mut chat = ChatControls::default();
        chat.confirm(report(6..9));
        chat.earlier_asked(Some(1));
        chat.earlier_answered(Some(page(3..6)));
        chat
    };
    let mut chat = loaded();
    assert_eq!(shown(&chat), ids(3..9));
    assert_eq!(chat.earlier_than(), Some("3"));
    chat.confirm(report(8..12));
    assert_eq!(shown(&chat), ids(3..12));
    chat.earlier_asked(Some(2));
    chat.earlier_answered(Some(page(0..3)));
    assert_eq!(shown(&chat), ids(0..12));
    assert_eq!(chat.earlier_than(), None);

    // Turns are missing after the last report, or the agent has another
    // conversation, or the device stopped sharing the old ones.
    chat.confirm(report(20..24));
    assert_eq!(shown(&chat), ids(20..24));
    assert_eq!(chat.earlier_than(), Some("20"));
    let mut chat = loaded();
    chat.confirm(PairedChat {
        conversation: Some("d".repeat(64)),
        ..report(6..9)
    });
    assert_eq!(shown(&chat), ids(6..9));
    let mut chat = loaded();
    chat.confirm(PairedChat {
        shares_history: false,
        ..report(6..9)
    });
    assert_eq!((shown(&chat), chat.earlier_than()), (ids(6..9), None));
    let mut chat = loaded();
    chat.withdraw();
    assert!(shown(&chat).is_empty());

    // An answer about another conversation, or the same page again.
    let mut chat = loaded();
    chat.earlier_answered(Some(PairedChatPage {
        conversation: Some("d".repeat(64)),
        ..page(0..3)
    }));
    chat.earlier_answered(Some(page(3..6)));
    assert_eq!(shown(&chat), ids(3..9));
}

fn asks(prompt: PairedChatPrompt) -> Desk {
    let view = PairedChat {
        can_send: true,
        pending: vec![PairedChatRequest {
            id: "7".into(),
            prompt,
        }],
        ..PairedChat::default()
    };
    Desk::new(view, true)
}

fn token() -> SecretText {
    SecretText("x".repeat(43))
}

fn question_view() -> PairedChat {
    PairedChat {
        can_send: true,
        conversation: Some("a".repeat(64)),
        pending: vec![PairedChatRequest {
            id: "7".into(),
            prompt: PairedChatPrompt::Question {
                question: "Which folder?".into(),
                choices: vec![],
                answer: Some(token()),
            },
        }],
        ..Default::default()
    }
}

pub(in crate::devices) fn editing_answer() -> ChatControls {
    let mut desk = Desk::new(question_view(), true);
    desk.write_answer("The test folder");
    desk.chat
}

#[test]
fn only_an_unfinished_answer_blocks_reload_and_it_never_joins_the_message_draft() {
    let mut desk = Desk::new(question_view(), true);
    assert!(!desk.chat.local.unsaved());
    assert!(!desk.look().has("Discard answer"));
    desk.write_answer("The test folder");
    assert!(desk.chat.local.unsaved());
    assert!(!desk.chat.local.has_draft() && !desk.chat.draft_unsaved());
    assert_eq!(desk.chat.local.words(), "");
    assert!(desk.chat.local.saved.is_none());
    assert!(!desk.chat.sending && !desk.chat.waiting_for_receipt());
    assert!(desk.press("Discard answer").action.is_none());
    assert!(!desk.chat.local.unsaved());
    assert!(!desk.look().has("Discard answer"));
    assert!(desk.press("Send answer").action.is_none());
    assert!(desk.chat.leave().is_none());
}

#[test]
fn steering_an_agent_does_not_send_save_or_discard_an_open_answer() {
    let mut desk = Desk::new(question_view(), true);
    desk.write_answer("The test folder");
    desk.chat.local.draft = "Keep checking".into();
    let action = desk.press("Send").action.unwrap();
    assert!(
        matches!(&action, PairedChatAction::Send { text, quote: None } if text == "Keep checking")
    );
    desk.chat.started(&action, Some("ordinary".into()));
    desk.chat.finished(None);
    let reply = desk.chat.local.local_reply.as_ref().unwrap();
    assert_eq!(reply.text, "Keep checking");
    assert!(desk.chat.local.draft.is_empty() && desk.chat.local.saved.is_none());
    desk.chat.confirm(question_view());
    assert!(desk.chat.local.unsaved() && desk.look().has("Discard answer"));
    assert!(desk.press("Discard answer").action.is_none());
    assert!(!desk.chat.local.unsaved());
}

#[test]
fn an_answer_waits_for_its_offer_on_return_and_survives_only_a_failed_send() {
    let mut desk = Desk::new(question_view(), true);
    desk.write_answer("The test folder");
    let local = desk.chat.leave().unwrap();
    assert!(local.unsaved());
    desk.chat.local = local;
    assert!(!desk.frame(Report::Reading, Vec::new()).has("Your answer"));
    desk.chat.confirm(question_view());
    let action = desk.press("Send answer").action.unwrap();
    assert!(matches!(&action, PairedChatAction::Answer(answer)
        if answer.request == "7" && answer.token.0 == token().0 && answer.text == "The test folder"));
    desk.chat.started(&action, None);
    desk.chat.finished(Some("Not accepted".into()));
    assert!(desk.chat.local.unsaved());
    desk.chat.confirm(question_view());
    assert!(desk.look().pressed.action.is_none());
    let retry = desk.press("Send answer").action.unwrap();
    desk.chat.started(&retry, None);
    desk.chat.finished(None);
    assert!(!desk.chat.local.unsaved());
    assert!(desk.chat.leave().is_none());
}

#[test]
fn a_new_question_token_conversation_or_account_cannot_recover_an_answer() {
    for change in 0..6 {
        let mut chat = editing_answer();
        let mut next = question_view();
        match change {
            0 => next.pending[0].id = "8".into(),
            1 => {
                let PairedChatPrompt::Question { answer, .. } = &mut next.pending[0].prompt else {
                    unreachable!()
                };
                *answer = Some(SecretText("y".repeat(43)));
            }
            2 => next.conversation = Some("b".repeat(64)),
            3 => next.can_send = false,
            4 => next.pending.clear(),
            _ => {
                let saved = |scope: &str| PairedChatDraft {
                    scope: scope.into(),
                    runner: "codex".into(),
                    conversation: "a".repeat(64),
                    version: 0,
                    text: String::new(),
                    quote: None,
                    pending: None,
                };
                chat.local.saved = Some(saved("first"));
                next.draft = Some(saved("second"));
            }
        }
        chat.confirm(next);
        assert!(!chat.local.unsaved(), "{change}");
        assert!(chat.leave().is_none(), "{change}");
    }
    let mut chat = editing_answer();
    chat.withdraw();
    assert!(!chat.local.unsaved());
}

#[test]
fn a_request_of_another_device_names_it_and_takes_one_answer() {
    let command = || PairedChatPrompt::Command {
        command: "rm -rf build".into(),
        folder: "/fixture".into(),
        approval: token(),
        danger: Some("It deletes files".into()),
        connector: None,
        note: Some("Runs outside Claude’s sandbox.".into()),
    };
    for (label, waits, allows) in [
        ("Approve once", "Approving…", true),
        ("Deny", "Denying…", false),
    ] {
        let mut desk = asks(command());
        let seen = desk.look();
        for words in [
            "On Fixture VPS",
            "Allow this action?",
            "/fixture",
            "rm -rf build",
            "Dangerous",
            "It deletes files",
            "Runs outside Claude’s sandbox.",
        ] {
            assert!(seen.has(words), "{words}");
        }
        let action = desk.press(label).action.expect("a decision");
        let PairedChatAction::Decide { request, allow, .. } = &action else {
            panic!("{label} sent something else");
        };
        assert_eq!((request.as_str(), *allow), ("7", allows));
        desk.chat.started(&action, None);
        assert!(desk.look().has(waits));
        assert!(desk.press(waits).action.is_none());
    }
}

#[test]
fn changes_and_connected_apps_say_what_a_device_would_do() {
    let mut desk = asks(PairedChatPrompt::Edit {
        files: vec!["src/names.rs".into(), "src/export.rs".into()],
        folder: "/fixture".into(),
        approval: token(),
        danger: None,
    });
    let seen = desk.look();
    assert!(seen.has("Allow file changes?") && seen.has("src/export.rs"));
    assert!(!seen.has("Dangerous"));
    let tool = "mcp__claude_ai_Slack__sendMessage";
    let mut desk = asks(PairedChatPrompt::Command {
        command: format!("{tool}\n{{\"text\":\"Hi\"}}"),
        folder: "/fixture".into(),
        approval: token(),
        danger: None,
        connector: Some(tool.into()),
        note: None,
    });
    let seen = desk.look();
    assert!(seen.has("Slack · Send Message") && seen.has("{\"text\":\"Hi\"}"));
    assert!(!seen.has(tool));
}

#[test]
fn a_working_codex_turn_can_take_a_scoped_answer_without_touching_the_message_draft() {
    let mut desk = asks(PairedChatPrompt::Question {
        question: "Which folder?".into(),
        choices: vec!["Use staging".into()],
        answer: Some(token()),
    });
    desk.chat.view.working = true;
    desk.chat.local.draft = "Continue checking".into();
    let seen = desk.look();
    assert!(seen.has("Which folder?") && seen.has("Send answer"));
    let action = desk.press("Use staging").action.unwrap();
    let PairedChatAction::Answer(answer) = action else {
        panic!("expected a scoped answer");
    };
    assert_eq!(answer.request, "7");
    assert_eq!(answer.token.0, token().0);
    assert_eq!(answer.text, "Use staging");
    assert_eq!(desk.chat.local.draft, "Continue checking");
}

#[test]
fn a_listed_answer_goes_to_the_other_device() {
    let mut desk = asks(PairedChatPrompt::Question {
        question: "Which name?".into(),
        choices: vec!["The old one".into(), "The new one".into()],
        answer: None,
    });
    assert!(desk.look().has("Which name?"));
    let action = desk.press("The new one").action.expect("an answer");
    assert!(matches!(&action, PairedChatAction::Choice { request, index: 1 } if request == "7"));
    desk.chat.started(&action, None);
    let seen = desk.look();
    assert!(seen.has("Answering…") && seen.has("The old one"));
}
