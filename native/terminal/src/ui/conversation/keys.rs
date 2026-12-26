//! The keys of one focused desktop message. The input method owns Enter
//! while it is composing words, including a commit and Enter in one frame.
use egui::{Event, Id, ImeEvent, Key, Modifiers, Ui};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pressed {
    /// Enter.
    Send,
    /// Ctrl+Enter, or Command+Enter on a Mac.
    Interrupt,
    /// The Up arrow in an empty box.
    Recall,
}

/// What someone pressed in the reply box `id`.
pub(crate) fn pressed(ui: &Ui, id: Id, empty: bool) -> Option<Pressed> {
    let up = |input: &mut egui::InputState| input.consume_key(Modifiers::NONE, Key::ArrowUp);
    if empty && ui.is_enabled() && ui.input(|input| input.focused) && ui.input_mut(up) {
        return Some(Pressed::Recall);
    }
    submitted(ui, id)
}

/// Enter with or without Ctrl. Shift+Enter starts a new line.
pub(crate) fn submitted(ui: &Ui, id: Id) -> Option<Pressed> {
    let state = id.with("ime-preedit");
    if !ui.is_enabled() || !ui.memory(|memory| memory.has_focus(id)) || !ui.input(|i| i.focused) {
        ui.data_mut(|data| data.remove::<bool>(state));
        return None;
    }
    let mut composing = ui.data_mut(|data| data.get_temp::<bool>(state).unwrap_or_default());
    let mut ime_owns_enter = composing;
    let sent = ui.input_mut(|input| {
        for event in &input.events {
            if let Event::Ime(event) = event {
                match event {
                    ImeEvent::Preedit(text) => {
                        composing = !text.is_empty();
                        ime_owns_enter |= composing;
                    }
                    ImeEvent::Commit(_) => {
                        composing = false;
                        ime_owns_enter = true;
                    }
                    ImeEvent::Disabled => composing = false,
                    ImeEvent::Enabled => {}
                }
            }
        }
        let mut sent = None;
        input.events.retain(|event| {
            if let Event::Key {
                key: Key::Enter,
                pressed: true,
                repeat,
                modifiers,
                ..
            } = event
                && !modifiers.shift
                && !modifiers.alt
            {
                if !ime_owns_enter && !repeat {
                    let now = modifiers.ctrl || modifiers.command;
                    sent = Some(if now {
                        Pressed::Interrupt
                    } else {
                        Pressed::Send
                    });
                }
                return false;
            }
            true
        });
        sent
    });
    ui.data_mut(|data| data.insert_temp(state, composing));
    sent
}

#[cfg(all(test, feature = "window"))]
mod tests {
    use super::*;
    use crate::ui::{Density, MessageAction, ReplyBox, Turn};
    use egui::{Context, Modifiers};

    fn enter(modifiers: Modifiers, pressed: bool) -> Event {
        Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed,
            modifiers,
            repeat: false,
        }
    }

    fn frame(
        ctx: &Context,
        text: &mut String,
        events: Vec<Event>,
        active: bool,
        ready: bool,
    ) -> Option<MessageAction> {
        frame_in(None, ctx, text, events, active, ready)
    }

    fn frame_in(
        turn: Option<Turn>,
        ctx: &Context,
        text: &mut String,
        events: Vec<Event>,
        active: bool,
        ready: bool,
    ) -> Option<MessageAction> {
        let id = Id::new("agent-reply");
        let mut result = None;
        let _ = ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if active {
                        ui.memory_mut(|memory| memory.request_focus(id));
                    } else {
                        ui.memory_mut(|memory| memory.surrender_focus(id));
                    }
                    let reply = ReplyBox {
                        agent: "Claude",
                        can_attach: true,
                        attached: false,
                        can_send: ready,
                        waits: false,
                        turn,
                        task: false,
                        talk: None,
                    };
                    result = reply.show(ui, Density::Desktop, id, text, |_| {}).action;
                });
            },
        );
        result
    }

    #[test]
    fn only_the_focused_sendable_reply_uses_enter_and_shift_enter_adds_a_line() {
        let ctx = Context::default();
        let mut text = String::from("one");
        let submit = || vec![enter(Modifiers::NONE, true), enter(Modifiers::NONE, false)];
        assert_eq!(frame(&ctx, &mut text, submit(), false, true), None);
        assert_eq!(frame(&ctx, &mut text, submit(), true, false), None);
        assert_eq!(
            frame(
                &ctx,
                &mut text,
                vec![enter(Modifiers::SHIFT, true)],
                true,
                true
            ),
            None
        );
        assert_eq!(text, "one\n");
        assert_eq!(
            frame(
                &ctx,
                &mut text,
                // The same key held while Shift is released is a repeat.
                submit(),
                true,
                true
            ),
            None
        );
        assert_eq!(
            frame(&ctx, &mut text, submit(), true, true),
            Some(MessageAction::Send)
        );
        assert_eq!(text, "one\n");
    }

    #[test]
    fn control_enter_interrupts_only_a_turn_that_can_be_interrupted() {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        let mut text = String::from("Look at the tests first");
        let keys = || vec![enter(Modifiers::CTRL, true), enter(Modifiers::CTRL, false)];
        let working = |interrupts| {
            Some(Turn {
                stopping: false,
                interrupts,
            })
        };
        for (turn, expected) in [
            (None, MessageAction::Send),
            (working(false), MessageAction::Send),
            (working(true), MessageAction::Interrupt),
        ] {
            let action = frame_in(turn, &ctx, &mut text, keys(), true, true);
            assert_eq!(action, Some(expected), "{turn:?}");
        }
        assert_eq!(
            frame_in(working(true), &ctx, &mut text, keys(), true, false),
            None
        );
        assert_eq!(text, "Look at the tests first");
    }

    #[test]
    fn the_up_arrow_asks_for_a_queued_message_only_in_an_empty_box() {
        let ctx = Context::default();
        let up = || {
            vec![Event::Key {
                key: Key::ArrowUp,
                physical_key: None,
                pressed: true,
                modifiers: Modifiers::NONE,
                repeat: false,
            }]
        };
        let mut text = String::new();
        assert_eq!(
            frame(&ctx, &mut text, up(), true, true),
            Some(MessageAction::Recall)
        );
        assert_eq!(frame(&ctx, &mut text, up(), false, true), None);
        text.push_str("Words");
        assert_eq!(frame(&ctx, &mut text, up(), true, true), None);
    }

    #[test]
    fn enter_confirming_input_method_text_never_sends_and_long_pastes_are_not_truncated() {
        let ctx = Context::default();
        let mut text = "test".to_owned();
        let key = || enter(Modifiers::NONE, true);
        let up = || enter(Modifiers::NONE, false);
        let run = |events| {
            let mut send = false;
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let id = Id::new("ime-session");
                        ui.memory_mut(|memory| memory.request_focus(id));
                        send = submitted(ui, id).is_some();
                    });
                },
            );
            send
        };
        assert!(!run(vec![Event::Ime(ImeEvent::Preedit("ni".into()))]));
        assert!(!run(vec![key(), up()]));
        assert!(!run(vec![
            Event::Ime(ImeEvent::Commit("你".into())),
            key(),
            up()
        ]));
        assert!(run(vec![key(), up()]));
        let pasted = "p".repeat(4100);
        assert_eq!(
            frame(
                &ctx,
                &mut text,
                vec![Event::Paste(pasted.clone())],
                true,
                true
            ),
            None
        );
        assert!(text.contains(&pasted));
        assert_eq!(frame(&ctx, &mut text, vec![key()], true, true), None);
    }
}
