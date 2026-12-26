//! Short lines about an open session in the look of the design: over the
//! conversation, over the terminal, over the reply box and below a message.
use super::page::SmallStyle;
use crate::{
    theme::Palette,
    view::{self, *},
};
use egui::{Color32, Id, Ui};
use std::hash::Hash;

pub struct BannerButton<'a, T> {
    pub label: &'a str,
    pub style: SmallStyle,
    pub enabled: bool,
    pub action: T,
}

impl<T> BannerButton<'_, T> {
    pub(super) fn draw<'b>(self, p: &'static Palette) -> El<'b, T> {
        let look = match self.style {
            SmallStyle::Main => Look::Primary,
            SmallStyle::Plain => Look::Outline,
            SmallStyle::Quiet => Look::Text,
            SmallStyle::Danger => Look::Danger,
        };
        btn(p, look, self.label)
            .disabled(!self.enabled)
            .on(self.action)
    }
}

/// Shows a line where the next widget would stand. `key` tells it from the
/// other lines there. A line that comes or goes above it changes nothing about
/// it, so the button that has the focus keeps it.
pub(super) fn place<T>(ui: &mut Ui, key: impl Hash, line: El<'_, T>) -> Option<T> {
    let seen = view::show_flow(ui, line.id(("line", Id::new(key))));
    seen.actions.into_iter().next()
}

/// The key of a line that nobody can press: its place among the others.
pub fn next_key(ui: &mut Ui) -> Id {
    let id = ui.next_auto_id();
    ui.skip_ahead_auto_ids(1);
    id
}

/// The buttons in a row. The ones that don't fit go below.
fn presses<'a, T>(p: &'static Palette, buttons: Vec<BannerButton<'_, T>>) -> El<'a, T> {
    let buttons = buttons.into_iter().map(|button| button.draw(p));
    row().wrap().gap(8.).kids(buttons)
}

fn line<T>(
    ui: &mut Ui,
    key: impl Hash,
    (fill, edge, ink): (Color32, Color32, Color32),
    words: El<'_, T>,
    buttons: Vec<BannerButton<'_, T>>,
) -> Option<T> {
    let p = view::colors(ui);
    let line = row()
        .wrap()
        .gaps(9., 12.)
        .pad((9., 12.))
        .radius(9.)
        .border(1., edge)
        .fill(fill)
        .ink(ink)
        .px(13.)
        .line(1.5)
        // Below this width the buttons get a row of their own.
        .kid(words.flexes(1., 1., 200.).min_w(0.))
        .kid_if(!buttons.is_empty(), || presses(p, buttons));
    place(ui, key, line)
}

/// Returns the action of the button that was pressed. `key` tells the line from
/// the others around it.
pub fn banner<T>(
    ui: &mut Ui,
    key: impl Hash,
    words: &str,
    buttons: Vec<BannerButton<'_, T>>,
) -> Option<T> {
    let p = view::colors(ui);
    line(ui, key, (p.raised, p.line, p.muted), text(words), buttons)
}

/// The same for something that waits for a person.
pub(super) fn warning<T>(
    ui: &mut Ui,
    key: impl Hash,
    words: El<'_, T>,
    buttons: Vec<BannerButton<'_, T>>,
) -> Option<T> {
    let p = view::colors(ui);
    line(
        ui,
        key,
        (p.warn_bg, Color32::TRANSPARENT, p.warn),
        words,
        buttons,
    )
}

/// Buttons without words before them.
pub fn offers<T>(ui: &mut Ui, key: impl Hash, buttons: Vec<BannerButton<'_, T>>) -> Option<T> {
    let row = presses(view::colors(ui), buttons);
    place(ui, key, row)
}

/// What a message says below itself when it did not go the usual way, as on
/// the page of a task.
pub fn remark<T>(
    ui: &mut Ui,
    key: impl Hash,
    words: &str,
    buttons: Vec<BannerButton<'_, T>>,
) -> Option<T> {
    let p = view::colors(ui);
    let buttons = buttons.into_iter().map(|button| {
        btn(p, Look::Text, button.label)
            .px(12.)
            .pad((3., 6.))
            .disabled(!button.enabled)
            .on(button.action)
    });
    let line = row()
        .wrap()
        .gap(4.)
        .pad((4., 0., 0.))
        .kid(text(words).px(12.).line(1.5).ink(p.warn).min_w(0.))
        .kids(buttons);
    place(ui, key, line)
}

/// One line over the reply box.
pub fn foot_note(ui: &mut Ui, words: &str) {
    let line = small(view::colors(ui), words).pad((3., 10.));
    let key = next_key(ui);
    place::<()>(ui, key, line);
}

/// The same for something that went wrong.
pub fn foot_problem(ui: &mut Ui, words: &str) {
    let p = view::colors(ui);
    let line = small(p, words).ink(p.danger).pad((3., 10.));
    let key = next_key(ui);
    place::<()>(ui, key, line);
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::stage::Stage;
    use egui::{Key, accesskit::Action};
    use std::cell::Cell;

    fn button(label: &str, style: SmallStyle, action: u8) -> BannerButton<'_, u8> {
        BannerButton {
            label,
            style,
            enabled: action > 0,
            action,
        }
    }

    #[test]
    fn a_line_keeps_its_words_and_its_buttons_apart() {
        const WORDS: &str = "It runs in a terminal. Take over ends it there.";
        let part = |ui: &mut Ui| {
            let buttons = vec![
                button("Take over", SmallStyle::Main, 1),
                button("Cancel", SmallStyle::Quiet, 2),
            ];
            banner(ui, "outside", WORDS, buttons)
        };
        for width in [260., 700.] {
            let stage = Stage::new(width);
            let shown = stage.show(part);
            let (words, take) = (shown.at(WORDS), shown.at("Take over"));
            assert!(words.right() <= take.left() || words.bottom() <= take.top());
            assert_eq!(stage.press("Take over", part), Some(1));
            assert_eq!(stage.press("Cancel", part), Some(2));
        }
    }

    #[test]
    fn two_lines_of_one_kind_have_buttons_of_their_own() {
        let part = |ui: &mut Ui| {
            let edit = vec![button("Edit", SmallStyle::Quiet, 1)];
            let first = remark(ui, 1, "Not sent.", edit);
            let dismiss = vec![button("Dismiss", SmallStyle::Quiet, 2)];
            let second = remark(ui, 2, "Not sent.", dismiss);
            foot_note(ui, "The queue is full.");
            foot_problem(ui, "The computer did not answer.");
            let waits = vec![button("Save this draft", SmallStyle::Main, 0)];
            first.or(second).or(offers(ui, "keep", waits))
        };
        let stage = Stage::new(400.);
        let shown = stage.show(part);
        assert!(shown.has("The queue is full.") && shown.has("The computer did not answer."));
        let last = ("Save this draft", false);
        assert_eq!(shown.buttons(), [("Edit", true), ("Dismiss", true), last]);
        assert_eq!(stage.press("Edit", part), Some(1));
        assert_eq!(stage.press("Dismiss", part), Some(2));
        assert_eq!(stage.press("Save this draft", part), None);
    }

    #[test]
    fn a_button_keeps_the_focus_when_a_line_above_it_comes_or_goes() {
        let pressed = Cell::new(None);
        let part = |above: bool| {
            let pressed = &pressed;
            move |ui: &mut Ui| {
                if above {
                    foot_note(ui, "The queue is full.");
                    let clear = vec![button("Clear", SmallStyle::Quiet, 1)];
                    offers(ui, "clear", clear);
                }
                let buttons = vec![
                    button("Save this draft", SmallStyle::Main, 2),
                    button("Copy draft", SmallStyle::Plain, 3),
                ];
                if let Some(action) = banner(ui, "recovery", "Draft not saved.", buttons) {
                    pressed.set(Some(action));
                }
            }
        };
        for (before, after) in [(false, true), (true, false)] {
            let stage = Stage::new(700.);
            stage.ask("Copy draft", Action::Focus, part(before));
            stage.show(part(after));
            stage.key(Key::Enter, part(after));
            assert_eq!(pressed.take(), Some(3));
        }
    }
}
