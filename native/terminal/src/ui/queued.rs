//! Replies that wait on this phone until their computer is back.
use super::banner::place;
use crate::{
    theme::Palette,
    view::{self, *},
};
use egui::Ui;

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
    let p = view::colors(ui);
    let rows = replies.iter().enumerate();
    let card = block()
        .pad((12., 14.))
        .radius(13.)
        .border(1., p.line)
        .fill(p.paper)
        .kid(strong(p, "Queued on this phone").px(14.).mb(4.))
        .kids(rows.map(|(index, reply)| row_of(p, reply, index)))
        .maybe(problem.map(|words| small(p, words).ink(p.danger).mt(6.)));
    place(ui, "queued-replies", card)
}

fn row_of<'a>(p: &'static Palette, reply: &QueuedReply<'_>, index: usize) -> El<'a, usize> {
    let (state, ink) = match reply.state {
        QueuedState::Waiting(device) => (format!("Waiting for {device}"), p.muted),
        QueuedState::Sending => ("Sending…".into(), p.muted),
        QueuedState::Failed("") => ("Delivery unconfirmed.".into(), p.warn),
        QueuedState::Failed(problem) => (problem.into(), p.warn),
    };
    let quote = reply
        .quote
        .map(|quote| small(p, format!("“{quote}”")).words(Wrap::Lines(2)).mb(2.));
    let words = text(reply.text).px(14.).line(1.5).ink(p.ink).selectable();
    let said = block()
        .grow()
        .maybe(quote)
        .kid(words)
        .kid(small(p, state).ink(ink));
    let remove = btn(p, Look::Text, "Remove")
        .min_h(44.)
        .label(format!("Remove queued reply {}", index + 1))
        .disabled(reply.state == QueuedState::Sending)
        .on(index);
    row().gap(8.).pad((3., 0.)).kids([said, remove])
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{
        Context, Event, Pos2, RawInput, Rect,
        accesskit::{Action, ActionRequest, NodeId},
        vec2,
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
