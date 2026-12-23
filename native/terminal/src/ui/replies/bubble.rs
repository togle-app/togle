//! Both sides of a conversation speak in bubbles on the page of a task.
use super::{
    markdown::{self, Prose},
    you,
};
use crate::{
    theme::palette,
    ui::{TaskPage, task_page::soft},
};
use egui::{Align, Frame, Layout, Margin, Rect, Ui};

/// What decides the side and the width of a bubble.
#[derive(Clone, Copy)]
pub(super) enum Bubble<'a> {
    /// An answer in Markdown. Its bubble is no wider than its words need.
    Answer(&'a str),
    /// What a person said.
    Prompt(&'a str),
    /// Pictures and notes need the whole share of the row.
    WithPictures,
}

/// The widest share of the row, the room at the sides and above, and the
/// radius.
fn shape(page: TaskPage) -> (f32, i8, i8, u8) {
    match page {
        TaskPage::Wide => (0.86, 18, 13, 20),
        TaskPage::Middle => (0.92, 15, 12, 20),
        TaskPage::Narrow => (0.92, 14, 11, 18),
    }
}

impl Bubble<'_> {
    /// The room that its words need, or nothing when they fill the row.
    fn needs(self, ui: &Ui, prose: Prose) -> Option<f32> {
        match self {
            Self::Prompt(text) => prompt_width(ui, prose, text).map(|width| width.max(100.)),
            Self::Answer(text) if text.len() <= 2048 => markdown::width(ui, prose, text),
            _ => None,
        }
    }

    pub fn show(self, ui: &mut Ui, page: TaskPage, contents: impl FnOnce(&mut Ui)) -> Rect {
        let colors = palette(ui.visuals());
        let (share, side, above, radius) = shape(page);
        let sides = f32::from(side) * 2.;
        let cap = (ui.available_width() * share).max(46.);
        let needs = self.needs(ui, page.prose());
        let limit = needs.map_or(cap, |width| cap.min(width + sides));
        let (layout, fill) = match self {
            Self::Answer(_) => (Layout::left_to_right(Align::Min), soft(colors)),
            _ => (Layout::right_to_left(Align::Min), colors.accent_soft),
        };
        let bubble = ui.with_layout(layout, |ui| {
            let frame = Frame::new()
                .fill(fill)
                .corner_radius(radius)
                .inner_margin(Margin::symmetric(side, above));
            let shown = frame.show(ui, |ui| {
                ui.set_max_width((limit - sides).max(22.));
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.visuals_mut().override_text_color = Some(colors.ink);
                    contents(ui);
                });
            });
            shown.response.rect
        });
        bubble.inner
    }
}

/// A right-aligned frame needs its width before placing left-aligned text.
/// Measure the visible runs with the same fonts used by the actual reply.
fn prompt_width(ui: &Ui, prose: Prose, text: &str) -> Option<f32> {
    if text.len() > 2048 {
        return None;
    }
    let prompt = super::Prompt::new(ui, text, false);
    prompt.parts().try_fold(0_f32, |width, (quote, text)| {
        let reply = markdown::width(ui, prose, text)?;
        let quoted = quote.map_or(0., |quote| you::quote_width(ui, quote));
        Some(width.max(reply).max(quoted))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CentralPanel, Context, Pos2, RawInput, vec2};

    #[test]
    fn right_aligned_prompts_fit_their_words_and_keep_room_for_pictures() {
        let ctx = Context::default();
        crate::theme::register_fonts(&ctx);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(720., 780.))),
            ..RawInput::default()
        };
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let row = ui.available_rect_before_wrap();
                let mut show = |bubble: Bubble<'_>| {
                    bubble.show(ui, TaskPage::Wide, |ui| {
                        ui.label("Words");
                    })
                };
                let short = show(Bubble::Prompt("OK"));
                let long = show(Bubble::Prompt("A longer request that will wrap on a narrow display. Please review the latest changes and summarize the results for the whole team."));
                let picture = show(Bubble::WithPictures);
                assert!(short.width() < row.width() * 0.65, "{short:?} vs {row:?}");
                assert!(long.width() > short.width());
                for card in [short, long, picture] {
                    let inside = card.left() >= row.left() && card.right() <= row.right() + 1.;
                    assert!(inside && card.right() >= row.right() - 1., "{card:?} vs {row:?}");
                }
                let answer = show(Bubble::Answer("Done"));
                assert!((answer.left() - row.left()).abs() <= 1.);
                assert!(answer.width() < row.width() * 0.3, "{answer:?}");
            });
        });
    }
}
