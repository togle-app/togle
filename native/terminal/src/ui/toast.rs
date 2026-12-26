//! A short message at the foot of the window, with one thing to do about it.
use crate::view;
use egui::{Context, Id, Rect};

enum Press {
    Offer,
    Dismiss,
}

/// What someone put away, for as long as a page goes on to say it.
#[derive(Clone)]
struct Gone {
    text: String,
    pass: u64,
}

/// Returns whether someone pressed `action`. "Dismiss" is the cross at the end
/// of the message. Without that the cross puts the message away until the page
/// has another one.
pub fn toast(ctx: &Context, id: Id, _page: Rect, text: &str, action: Option<&str>) -> bool {
    let key = id.with("put-away");
    let pass = ctx.cumulative_pass_nr();
    let put_away = || {
        let text = text.to_owned();
        ctx.data_mut(|data| data.insert_temp(key, Gone { text, pass }));
    };
    let gone = ctx.data(|data| data.get_temp::<Gone>(key));
    if gone.is_some_and(|gone| gone.text == text && gone.pass + 1 >= pass) {
        put_away();
        return false;
    }
    let dismiss = action == Some("Dismiss");
    let offer = action.filter(|_| !dismiss);
    let offer = offer.map(|words| (words, Press::Offer));
    let seen = view::toast(ctx, view::narrow(ctx), text, offer, Press::Dismiss);
    let mut pressed = false;
    for press in seen.actions {
        ctx.request_repaint();
        match press {
            Press::Dismiss if !dismiss => put_away(),
            _ => pressed = true,
        }
    }
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};

    const PAGE: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(300., 500.));

    struct Window {
        ctx: Context,
        text: String,
        action: Option<&'static str>,
    }

    impl Window {
        fn new(text: &str, action: Option<&'static str>) -> Self {
            let ctx = Context::default();
            ctx.enable_accesskit();
            crate::theme::apply(&ctx);
            let text = text.to_owned();
            Self { ctx, text, action }
        }

        /// Where the controls are, and whether the page hears of a press.
        fn frame(&self, events: Vec<Event>) -> (Vec<(String, Rect)>, bool) {
            let input = RawInput {
                screen_rect: Some(PAGE),
                events,
                ..Default::default()
            };
            let mut pressed = false;
            let output = self.ctx.run(input, |ctx| {
                pressed |= toast(ctx, Id::new("message"), PAGE, &self.text, self.action);
            });
            let update = output.platform_output.accesskit_update.unwrap();
            let buttons = update.nodes.iter().filter_map(|(_, node)| {
                let place = node.bounds()?;
                let place = Rect::from_min_max(
                    Pos2::new(place.x0 as f32, place.y0 as f32),
                    Pos2::new(place.x1 as f32, place.y1 as f32),
                );
                (node.role() == egui::accesskit::Role::Button)
                    .then(|| (node.label().unwrap_or_default().to_owned(), place))
            });
            (buttons.collect(), pressed)
        }

        fn press(&self, name: &str) -> bool {
            for _ in 0..3 {
                self.frame(Vec::new());
            }
            let (buttons, _) = self.frame(Vec::new());
            let found = buttons.iter().find(|(label, _)| label == name);
            let (_, place) = found.expect("the button is there");
            assert!(PAGE.contains_rect(*place), "{place:?}");
            let pos = place.center();
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]).1
        }
    }

    #[test]
    fn its_action_can_be_pressed_and_long_words_stay_on_the_page() {
        let long = "The change was not confirmed. Check Tasks before retrying. ".repeat(3);
        assert!(Window::new(&long, Some("Dismiss")).press("Dismiss notification"));
        assert!(Window::new("Task removed", Some("Undo")).press("Undo"));
    }

    #[test]
    fn a_message_that_someone_put_away_comes_back_only_with_other_words() {
        let mut window = Window::new("Could not read your agents. Trying again.", None);
        assert!(!window.press("Dismiss notification"));
        for _ in 0..3 {
            assert!(window.frame(Vec::new()).0.is_empty());
        }
        window.text = "Your agents are here again.".into();
        window.frame(Vec::new());
        assert_eq!(window.frame(Vec::new()).0.len(), 1);
    }
}
