//! A pinned excerpt belongs to its own turn. Never show raw Markdown,
//! a previous quote or a hidden destination above the current reply.
use super::markdown;
use egui::Ui;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_excerpt_shows_no_markdown_and_no_hidden_destination() {
        let previous = Quote::from_visible_text("Previous answer").unwrap();
        let words = "**Please** [check](https://private.invalid) this.";
        let ctx = egui::Context::default();
        crate::theme::register_fonts(&ctx);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let shown = preview(ui, &previous.with_reply(words)).unwrap();
                assert_eq!(shown.as_str(), "Please check this.");
            });
        });
    }
}
