//! What stands in a terminal without a screen: that its agent opens, or what
//! someone can do when it does not.
use super::{BannerButton, Density, lines::Passage, page::Face};
use crate::terminal_look::TerminalLook;
use egui::{FontId, Rect, Spinner, Ui, UiBuilder, Vec2, accesskit::Live, pos2, vec2};

/// The widest line of words.
const WIDE: f32 = 380.;
const LINE: f32 = 19.5;
const SPINNER: f32 = 14.;

pub struct Vacant<'a, T> {
    pub text: &'a str,
    /// Why it did not open.
    pub problem: Option<&'a str>,
    /// It is on its way.
    pub busy: bool,
    pub buttons: Vec<BannerButton<'a, T>>,
}

impl<T> Vacant<'_, T> {
    /// Fills the rest of the pane. Returns what someone pressed.
    pub fn show(self, ui: &mut Ui, density: Density) -> Option<T> {
        let pane = ui.available_rect_before_wrap();
        let background = TerminalLook::of(ui.ctx()).palette(ui.visuals()).background;
        ui.painter().rect_filled(pane, 0, background);
        ui.advance_cursor_after_rect(pane);
        self.over(ui, pane, density)
    }

    /// The same over a screen that has nothing on it yet.
    pub fn over(self, ui: &mut Ui, pane: Rect, density: Density) -> Option<T> {
        let look = TerminalLook::of(ui.ctx());
        let dark = look.dark(ui.visuals());
        let colors = look.palette(ui.visuals());
        let mut view = ui.new_child(UiBuilder::new().max_rect(pane));
        // The buttons stand on the terminal, which can be dark in a light app.
        view.visuals_mut().dark_mode = dark;
        let ui = &mut view;
        let id = ui.id().with("vacant");
        let soft = colors.background.lerp_to_gamma(colors.foreground, 0.72);
        let font = FontId::proportional(match density {
            Density::Desktop => 13.,
            Density::Touch => 15.,
        });
        let room = (pane.width() - 32.).clamp(40., WIDE);
        let spinner = if self.busy { SPINNER + 9. } else { 0. };
        let words = |text, ink, width| Passage::new(ui, text, font.clone(), ink, LINE, width);
        let text = words(self.text, soft, room - spinner);
        let problem = self
            .problem
            .map(|problem| words(problem, crate::theme::palette(ui.visuals()).danger, room));
        let buttons: Vec<_> = self
            .buttons
            .into_iter()
            .map(|button| {
                let face = Face::small(ui, density, button.label, button.style);
                (face, button.action, button.enabled)
            })
            .collect();
        let gap = 8.;
        let row: f32 = buttons.iter().map(|(face, ..)| face.size.x + gap).sum();
        let stacked = row - gap > pane.width() - 16.;
        let high = buttons.iter().map(|(face, ..)| face.size.y);
        let high = if stacked {
            high.map(|high| high + gap).sum::<f32>() - gap
        } else {
            high.fold(0., f32::max)
        };
        let below = if buttons.is_empty() { 0. } else { high + 14. };
        let above = text.height() + problem.as_ref().map_or(0., |words| words.height() + 4.);
        let mut top = (pane.center().y - (above + below) / 2.).max(pane.top());
        let left = pane.center().x - (text.width() + spinner) / 2.;
        if self.busy {
            let middle = pos2(left + SPINNER / 2., top + text.height() / 2.);
            let spot = Rect::from_center_size(middle, Vec2::splat(SPINNER));
            Spinner::new().size(SPINNER).color(soft).paint_at(ui, spot);
        }
        let after = top + text.height();
        text.show(ui, pos2(left + spinner, top), id);
        ui.ctx()
            .accesskit_node_builder(id, |node| node.set_live(Live::Polite));
        top = after;
        if let Some(problem) = problem {
            let after = top + 4. + problem.height();
            let left = pane.center().x - problem.width() / 2.;
            problem.show(ui, pos2(left, top + 4.), id.with("problem"));
            top = after;
        }
        top += 14.;
        let mut left = pane.center().x - (row - gap) / 2.;
        let mut pressed = None;
        for (index, (face, action, enabled)) in buttons.into_iter().enumerate() {
            let size = face.size;
            if stacked {
                left = pane.center().x - size.x / 2.;
            }
            let place = Rect::from_min_size(pos2(left, top), vec2(size.x, size.y));
            if face.place(ui, id.with(index), place, enabled).clicked() {
                pressed = Some(action);
            }
            if stacked {
                top += size.y + gap;
            } else {
                left += size.x + gap;
            }
        }
        pressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{page::SmallStyle, probe::Probe};

    fn vacant(problem: Option<&'static str>) -> Vacant<'static, u8> {
        let button = |label, action| BannerButton {
            label,
            style: SmallStyle::Plain,
            enabled: true,
            action,
        };
        Vacant {
            text: "Claude Code is not running.",
            problem,
            busy: false,
            buttons: vec![button("Continue", 1), button("Read the conversation", 2)],
        }
    }

    #[test]
    fn it_says_what_happened_and_returns_the_pressed_button() {
        for density in [Density::Desktop, Density::Touch] {
            let mut probe = Probe::new(density);
            let mut pressed = Vec::new();
            let mut show = |ui: &mut Ui| {
                pressed.extend(vacant(Some("The folder is gone.")).show(ui, density));
            };
            probe.show(&mut show);
            assert!(probe.says("Claude Code is not running."));
            assert!(probe.says("The folder is gone."));
            probe.press("Read the conversation", &mut show);
            assert_eq!(pressed, [2]);
        }
    }
}
