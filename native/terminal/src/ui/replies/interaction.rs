//! Drives an answer on a computer the way a pointer and a screen reader do.
//! The phone's bubbles have the same tests in `thread/tests.rs`.
use super::{super::TaskPage, AgentAnswer, ReplyAction};
use egui::{
    Context, OutputCommand, PlatformOutput, Pos2, Rect,
    accesskit::{Action, ActionRequest, NodeId},
};

const RAW: &str = "Visit [docs](https://Example.org/a%20b) now.";

fn setup() -> Context {
    let ctx = Context::default();
    crate::theme::register_fonts(&ctx);
    ctx.enable_accesskit();
    ctx
}

fn draw(
    ctx: &Context,
    page: Option<TaskPage>,
    can_quote: bool,
    target: Option<NodeId>,
) -> (PlatformOutput, Option<ReplyAction<'static>>) {
    let mut input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(330., 620.))),
        ..Default::default()
    };
    if let Some(target) = target {
        input
            .events
            .push(egui::Event::AccessKitActionRequest(ActionRequest {
                target,
                action: Action::Click,
                data: None,
            }));
    }
    let mut action = None;
    let frame = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let answer = AgentAnswer {
                text: RAW,
                at: Some(1_700_000_000_000),
                can_quote,
                page,
                activity: None,
            };
            if let Some(selected) = answer.show(ui) {
                action = Some(selected);
            }
        });
    });
    (frame.platform_output, action)
}

fn control(output: &PlatformOutput, name: &str) -> Option<NodeId> {
    output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(name) || node.value() == Some(name))
        .map(|(id, _)| *id)
}

/// An answer stands on the band of a conversation or in the bubble of a task.
const PLACES: [Option<TaskPage>; 2] = [None, Some(TaskPage::Wide)];

#[test]
fn codex_answers_render_as_quoted_questions_in_chat_and_task_bubbles() {
    use super::{super::Ticks, YouCard};
    let text = r#"<send_user_message_question_reply>
        [{"answer":"Use both","question":"Which devices?","questionItemId":"a"},
         {"questionItemId":"b","question":"Copy tasks?","answer":"Copy both"}]
        </send_user_message_question_reply>"#;
    for page in PLACES {
        let ctx = setup();
        let frame = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let card = YouCard {
                    sender: None,
                    text,
                    at: None,
                    ticks: Ticks::Taken,
                    pictures: false,
                    page,
                };
                card.show(ui, egui::Id::new("questions"), |_| {});
            });
        });
        let output = &frame.platform_output;
        for part in ["Which devices?", "Use both", "Copy tasks?", "Copy both"] {
            assert!(
                control(output, part).is_some(),
                "missing {part} on {page:?}"
            );
        }
        assert!(control(output, "Show all").is_none());
        assert!(
            !output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .any(|(_, node)| {
                    [node.label(), node.value()]
                        .into_iter()
                        .flatten()
                        .any(|t| t.contains("questionItemId") || t.contains("send_user_message"))
                })
        );
    }
}

#[test]
fn only_the_answer_menu_offers_copy_and_only_a_writer_can_quote() {
    for page in PLACES {
        for (write, label) in [(true, "Quote"), (false, "Copy"), (true, "Copy")] {
            let ctx = setup();
            let frame = |target| draw(&ctx, page, write, target);
            let (initial, action) = frame(None);
            assert!(action.is_none());
            assert!(control(&initial, "Copy").is_none() && control(&initial, "Quote").is_none());
            frame(Some(control(&initial, "Message options").unwrap()));
            let (opened, action) = frame(None);
            assert!(action.is_none());
            assert_eq!(control(&opened, "Quote").is_some(), write, "{page:?}");
            let (_, action) = frame(Some(control(&opened, label).unwrap()));
            match (label, action) {
                ("Quote", Some(ReplyAction::Quote(quote))) => {
                    assert_eq!(quote.as_str(), "Visit docs now.")
                }
                ("Copy", Some(ReplyAction::Copy(text))) => assert_eq!(text, RAW),
                _ => panic!("Unexpected action on {page:?}: {label}"),
            }
            let (closed, action) = frame(None);
            assert!(
                action.is_none() && control(&closed, "Copy").is_none(),
                "The menu on {page:?} stayed open"
            );
        }
    }
}

#[test]
fn inspection_is_local_and_only_open_hands_the_checked_destination_to_the_browser() {
    for page in PLACES {
        for action in ["Open link", "Copy link", "Cancel"] {
            let ctx = setup();
            let draw = |target| draw(&ctx, page, true, target).0;
            let initial = draw(None);
            assert!(initial.commands.is_empty() && control(&initial, action).is_none());
            let clicked = draw(Some(control(&initial, "docs").unwrap()));
            assert!(clicked.commands.is_empty());
            let shown = draw(None);
            assert!(shown.commands.is_empty());
            let confirmed = draw(Some(control(&shown, action).unwrap()));
            let url = "https://example.org/a%20b";
            match (action, confirmed.commands.as_slice()) {
                ("Open link", [OutputCommand::OpenUrl(target)]) => assert_eq!(target.url, url),
                ("Copy link", [OutputCommand::CopyText(value)]) => assert_eq!(value, url),
                ("Cancel", []) => (),
                _ => panic!("Unexpected action {action} on {page:?}"),
            }
            let closed = draw(None);
            assert!(closed.commands.is_empty() && control(&closed, action).is_none());
        }
    }
}
