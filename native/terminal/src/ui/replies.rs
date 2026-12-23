//! Agent replies with their actions, a person's own messages and quotes.
#[cfg(feature = "window")]
mod answer;
mod bar;
#[cfg(feature = "window")]
mod bubble;
#[cfg(all(test, feature = "window"))]
mod interaction;
mod latest;
mod pinned;
mod place;
mod questions;
#[cfg(feature = "window")]
mod rail;
#[cfg(feature = "window")]
mod you;
use super::markdown;
#[cfg(feature = "window")]
pub(super) use answer::AgentAnswer;
pub use bar::{quote_bar, reply_quote};
pub(super) use latest::latest;
pub(crate) use latest::to_end;
pub(crate) use pinned::Pin;
pub use pinned::draw_chat_header;
pub use place::Earlier;
pub(super) use place::Place;
pub(super) use questions::Prompt;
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
