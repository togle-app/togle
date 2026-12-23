//! A pinned excerpt belongs to its own turn. Never show raw Markdown,
//! a previous quote or a hidden destination above the current reply.
use super::markdown;
use crate::{
    theme::{palette, semibold},
    ui::{lines, message::prompt_shapes},
};
use egui::{FontId, Rect, Sense, Ui, pos2, text::LayoutJob, vec2};
use togle_session::Quote;

pub(super) fn preview(ui: &Ui, text: &str) -> Option<Quote> {
    let prompt = super::Prompt::new(ui, text, false);
    if let Some((question, answer)) = prompt.last_answer() {
        let answer = markdown::visible(ui, answer)?;
        return Quote::from_visible_text(&format!("{} · {}", question, answer.as_str()));
    }
    let message = togle_session::quote::split_quote(text).map_or(text, |(_, reply)| reply);
    markdown::visible(ui, message)
}

/// How a question looks while it stays above its answer.
pub(crate) struct Pin<'a> {
    pub author: &'a str,
    pub font: FontId,
    pub line: f32,
    /// The space between the edge and the words.
    pub inset: f32,
    /// Shows the words as they were typed, without reading Markdown.
    pub plain: bool,
}

pub fn draw_chat_header(ui: &Ui, viewport: Rect, prompts: &[(Rect, &str)], author: &str) {
    let pin = Pin {
        author,
        font: FontId::proportional(13.),
        line: 17.,
        inset: 12.,
        plain: false,
    };
    pin.show(ui, viewport, prompts);
}

impl Pin<'_> {
    pub fn show(self, ui: &Ui, viewport: Rect, prompts: &[(Rect, &str)]) {
        let index = prompts.partition_point(|(rect, _)| rect.top() < viewport.top());
        let Some((rect, text)) = index.checked_sub(1).and_then(|last| prompts.get(last)) else {
            return;
        };
        let limit = (viewport.height() / 3.).min(136.);
        let short = rect.height() <= limit;
        if limit < 36. || viewport.width() < 72. || (!short && rect.bottom() >= viewport.top()) {
            return;
        }
        let excerpt = if self.plain {
            Quote::from_visible_text(text)
        } else {
            preview(ui, text)
        };
        let colors = palette(ui.visuals());
        let mut job = LayoutJob::default();
        if !self.author.is_empty() {
            let format = lines::format(semibold(12.), colors.accent, self.line);
            job.append(self.author, 0., format);
        }
        if let Some(excerpt) = excerpt {
            let space = if self.author.is_empty() { 0. } else { 9. };
            let format = lines::format(self.font.clone(), colors.ink, self.line);
            job.append(excerpt.as_str(), space, format);
        }
        job.wrap.max_width = (viewport.width() - self.inset - 12.).max(1.);
        job.wrap.max_rows = if short {
            ((limit - 16.) / self.line).clamp(1., 4.) as usize
        } else {
            1
        };
        // The words of the reply reach a little above their scroll area.
        let spill = vec2(0., ui.visuals().clip_rect_margin);
        let painter = ui.painter().with_clip_rect(viewport.expand2(spill));
        let galley = painter.layout_job(job);
        let height = (galley.size().y + 16.)
            .max(if short { rect.height() } else { 0. })
            .min(limit);
        let next = prompts
            .get(index)
            .map_or(viewport.bottom(), |(rect, _)| rect.top());
        let header = Rect::from_min_size(
            pos2(viewport.left(), viewport.top().min(next - height)),
            vec2(viewport.width(), height),
        );
        // Consume pointer clicks on the overlay so they cannot activate a link
        // or action underneath. The enclosing scroll area still handles drags.
        ui.interact(
            header.intersect(viewport),
            ui.id().with("pinned-prompt"),
            Sense::click() - Sense::FOCUSABLE,
        );
        let behind = Rect::from_min_max(header.min - spill, header.max);
        painter.rect_filled(behind, 0, colors.surface);
        painter.extend(prompt_shapes(header, colors));
        let pos = header.left_center() + vec2(self.inset, -galley.size().y * 0.5);
        let galley = lines::settle(ui, pos, galley, &self.font);
        painter.galley(pos, galley, colors.ink);
    }
}

#[cfg(all(test, feature = "window"))]
mod tests {
    use super::*;

    #[test]
    fn excerpt_hides_markdown_destinations_and_leaves_room_for_the_next_prompt() {
        let ctx = egui::Context::default();
        crate::theme::register_fonts(&ctx);
        let previous = Quote::from_visible_text("Previous answer").unwrap();
        let message = previous.with_reply("**Please** [check](https://private.invalid) this.");
        let viewport = Rect::from_min_size(pos2(10., 100.), vec2(300., 320.));
        let row = |top| Rect::from_min_size(pos2(10., top), vec2(260., 44.));
        for (top, following, expected) in [
            (101., 350., None),
            (90., 300., Some("Please check this.")),
            (10., 120., Some("Please check this.")),
            (-65., 90., Some("Second request")),
        ] {
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    draw_chat_header(
                        ui,
                        viewport,
                        &[
                            (row(top), message.as_str()),
                            (row(following), "Second request"),
                        ],
                        "You",
                    );
                });
            });
            let labels = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some(text),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if let Some(label) = expected {
                assert_eq!(labels.len(), 1);
                assert_eq!(labels[0].galley.text(), format!("You{label}"));
                if following > viewport.top() {
                    assert!(labels[0].visual_bounding_rect().bottom() <= following);
                }
            } else {
                assert!(labels.is_empty());
            }
        }
    }
}
