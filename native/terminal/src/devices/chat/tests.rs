use super::*;
use eframe::egui::{self, accesskit};
use togle_session::{
    PairedChatPrompt, PairedChatReceipt, PairedChatRequest, PairedQueue, SecretText, TerminalNeed,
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
        };
        desk.look();
        desk
    }

    fn look(&mut self) -> Screen {
        self.frame(Report::Current, Vec::new())
    }

    fn frame(&mut self, report: Report<'_>, events: Vec<egui::Event>) -> Screen {
        let (chat, terminal) = (&mut self.chat, self.terminal);
        let mut pressed = view::Pressed::default();
        let size = egui::vec2(640., 560.);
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
                    report,
                    terminal,
                    quotes: true,
                };
                pressed = pane.show(ui, None);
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
}

fn working() -> PairedChat {
    PairedChat {
        can_send: true,
        can_stop: true,
        working: true,
        ..PairedChat::default()
    }
}

#[test]
fn a_working_agent_can_be_stopped_once_until_the_next_report() {
    let mut desk = Desk::new(working(), true);
    let request = desk.press("Stop").action.expect("a request");
    assert!(matches!(request, PairedChatAction::Stop));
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
    desk.chat.started(&PairedChatAction::Stop, None);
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
        Some(PairedChatAction::Stop)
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
    assert!(screen.has("Continue on Fixture VPS or enable Terminal access there."));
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
    chat.use_snapshot(saved, true);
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
                        report: Report::Current,
                        terminal: false,
                        quotes: true,
                    };
                    request = pane.show(ui, None).action;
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
            // The desktop composer uses the same round button as Electron.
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
    assert!(desk.press("Show earlier").earlier);
    desk.chat.earlier_asked(Some(4));
    let reading = desk.look();
    assert!(reading.has("Reading earlier messages…") && !reading.has("Show earlier"));
    // The device answers after the next report moved on.
    desk.chat.confirm(report(7..10));
    assert_eq!(desk.chat.earlier_ticket(), Some(4));
    desk.chat.earlier_answered(Some(page(3..6)));
    desk.chat.earlier_asked(None);
    let screen = desk.look();
    assert!(screen.has("Earlier messages are unavailable. Try again."));
    assert!(screen.has("Show earlier"));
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
