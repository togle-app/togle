//! Agent replies with their actions, a person's own messages and quotes.
#[cfg(feature = "window")]
mod answer;
mod bar;
#[cfg(feature = "window")]
mod bubble;
#[cfg(all(test, feature = "window"))]
mod interaction;
mod latest;
#[cfg(feature = "window")]
mod pinned;
mod place;
mod questions;
#[cfg(feature = "window")]
mod rail;
#[cfg(feature = "window")]
mod you;
#[cfg(feature = "window")]
use super::markdown;
#[cfg(feature = "window")]
pub(super) use answer::AgentAnswer;
pub use bar::{quote_bar, reply_quote};
#[cfg(feature = "window")]
pub(super) use latest::latest;
pub(crate) use latest::to_end;
pub use place::Earlier;
#[cfg(feature = "window")]
pub(super) use place::Place;
pub(super) use questions::Prompt;

/// Keep the attribution in the rendered chat. The CLI also gets a message id
/// and reply instructions, which belong in the wire message only.
#[cfg(feature = "window")]
pub(super) fn agent_byline(ui: &mut egui::Ui, from: &str) {
    let colors = crate::theme::palette(ui.visuals());
    let words = egui::RichText::new(from)
        .font(crate::theme::semibold(12.))
        .color(colors.accent);
    ui.add(egui::Label::new(words).wrap());
}
#[cfg(feature = "window")]
pub(super) use rail::{GUTTER, ThreadRail};
#[cfg(feature = "window")]
use togle_session::Quote;
#[cfg(feature = "window")]
pub(super) use you::shade;
#[cfg(feature = "window")]
pub use you::{Uncertain, YouCard, unconfirmed_note};

#[cfg(feature = "window")]
pub enum ReplyAction<'a> {
    Copy(&'a str),
    Quote(Quote),
    /// Show or hide the work behind the answer.
    Activity(bool),
}

/// The parts of a person's message. Each has the words that it answers, if
/// there are any, and its own.
pub(crate) fn parts(ui: &egui::Ui, text: &str, pictures: bool) -> Vec<(Option<String>, String)> {
    let prompt = Prompt::new(ui, text, pictures);
    let parts = prompt.parts();
    let parts = parts.map(|(quote, text)| (quote.map(str::to_owned), text.to_owned()));
    parts.collect()
}

/// When a message was said, on a computer.
#[cfg(feature = "window")]
fn message_time(ui: &mut egui::Ui, at: Option<u64>) {
    use super::activity::{clock_time, local_time};
    let Some((time, moment)) = clock_time(at).zip(local_time(at)) else {
        return;
    };
    let muted = crate::theme::palette(ui.visuals()).muted;
    ui.label(egui::RichText::new(time).size(11.).color(muted))
        .on_hover_text(moment.format("%Y-%m-%d %H:%M:%S %:z").to_string());
}
