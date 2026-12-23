//! Replies that wait on this phone until their computer is back, as
//! `QueuedReplies` in `mobile/src/ChatDock.tsx`.
use super::{
    Density,
    lines::Passage,
    page::{ButtonStyle, Face, Words},
    phone_page::tight,
};
use crate::theme::{display, palette};
use egui::{FontId, Frame, Rect, Stroke, Ui, pos2, vec2};

/// Where a reply on this phone stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueuedState<'a> {
    /// It goes out when this device is back.
    Waiting(&'a str),
    Sending,
    /// It does not go out by itself any more.
    Failed(&'a str),
}

pub struct QueuedReply<'a> {
    pub text: &'a str,
    pub quote: Option<&'a str>,
    pub state: QueuedState<'a>,
}

/// Returns the reply that someone wants to remove.
pub fn queued_replies(
    ui: &mut Ui,
    replies: &[QueuedReply<'_>],
    problem: Option<&str>,
) -> Option<usize> {
    if replies.is_empty() {
        return None;
    }
    let colors = palette(ui.visuals());
    let line = Stroke::new(1_f32, colors.line);
    let mut pressed = None;
    Frame::NONE
        .stroke(line)
        .corner_radius(8)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.;
            let width = ui.available_width();
            ui.set_min_width(width);
            let title = tight(ui, "Queued on this phone", display(16.), (19., -0.4), width);
            let (id, place) = ui.allocate_space(vec2(width, title.height()));
            title.show(ui, place.min, id);
            for (index, reply) in replies.iter().enumerate() {
                if remove(ui, reply, index) {
                    pressed = Some(index);
                }
            }
            if let Some(problem) = problem {
                Words::Problem.show(ui, Density::Touch, problem);
            }
        });
    pressed
}

fn remove(ui: &mut Ui, reply: &QueuedReply<'_>, index: usize) -> bool {
    let colors = palette(ui.visuals());
    let width = ui.available_width();
    let button = Face::action(ui, Density::Touch, "Remove", ButtonStyle::Link)
        .named(format!("Remove queued reply {}", index + 1));
    let room = width - button.size.x - 8.;
    let quiet = FontId::proportional(13.);
    let quote = reply.quote.map(|quote| {
        let quote = format!("“{quote}”");
        Passage::clamped(ui, quote, quiet.clone(), colors.muted, 20., room, 2)
    });
    let words = FontId::proportional(14.);
    let words = Passage::new(ui, reply.text, words, colors.ink, 22., room);
    let state = match reply.state {
        QueuedState::Waiting(device) => format!("Waiting for {device}"),
        QueuedState::Sending => "Sending…".into(),
        QueuedState::Failed("") => "Delivery unconfirmed.".into(),
        QueuedState::Failed(problem) => problem.into(),
    };
    let state = Passage::new(ui, state, quiet, colors.muted, 20., room);
    let parts = [quote, Some(words), Some(state)];
    let text: f32 = parts.iter().flatten().map(Passage::height).sum();
    let height = text.max(button.size.y);
    let (id, place) = ui.allocate_space(vec2(width, 5. + height));
    let rule = Stroke::new(1_f32, colors.line);
    ui.painter().hline(place.x_range(), place.top() + 0.5, rule);
    let middle = place.bottom() - height / 2.;
    let mut top = middle - text / 2.;
    for (part, words) in parts.into_iter().flatten().enumerate() {
        let next = top + words.height();
        words.show(ui, pos2(place.left(), top), id.with(part));
        top = next;
    }
    let corner = pos2(place.right() - button.size.x, middle - button.size.y / 2.);
    let place = Rect::from_min_size(corner, button.size);
    let enabled = reply.state != QueuedState::Sending;
    let response = button.place(ui, id.with("remove"), place, enabled);
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{
        Context, Event, Pos2, RawInput,
        accesskit::{Action, ActionRequest, NodeId},
    };

    fn draw(
        ctx: &Context,
        replies: &[QueuedReply<'_>],
        press: Option<NodeId>,
    ) -> (Option<usize>, Vec<(NodeId, String, bool)>) {
        ctx.enable_accesskit();
        let events = press.map(|target| {
            Event::AccessKitActionRequest(ActionRequest {
                target,
                action: Action::Click,
                data: None,
            })
        });
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(360., 700.))),
            events: events.into_iter().collect(),
            ..Default::default()
        };
        let mut pressed = None;
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                pressed = queued_replies(ui, replies, None).or(pressed);
            });
        });
        let update = output.platform_output.accesskit_update.unwrap();
        let nodes = update.nodes.into_iter().filter_map(|(id, node)| {
            let words = node.label().or(node.value())?.to_owned();
            Some((id, words, node.is_disabled()))
        });
        (pressed, nodes.collect())
    }

    #[test]
    fn each_waiting_reply_says_where_it_stands_and_can_go() {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        let reply = |text, state| QueuedReply {
            text,
            quote: None,
            state,
        };
        let mut replies = [
            reply("First", QueuedState::Sending),
            reply("Second", QueuedState::Waiting("Studio")),
            reply("Third", QueuedState::Failed("")),
        ];
        replies[1].quote = Some("What next?");
        let (_, nodes) = draw(&ctx, &replies, None);
        for words in [
            "Queued on this phone",
            "Sending…",
            "“What next?”",
            "Waiting for Studio",
            "Delivery unconfirmed.",
        ] {
            assert!(nodes.iter().any(|(_, text, _)| text == words), "{words}");
        }
        let button = |name: &str| nodes.iter().find(|(_, text, _)| text == name).unwrap();
        // A reply on its way can't be taken back.
        assert!(button("Remove queued reply 1").2);
        let second = button("Remove queued reply 2");
        assert!(!second.2);
        assert_eq!(draw(&ctx, &replies, Some(second.0)).0, Some(1));
        assert_eq!(draw(&ctx, &[], None).0, None);
    }
}
