//! What the cards for something that waits for a person share: on this
//! computer, for another one and on the phone. They look like the review of a
//! command in the design.
use super::host_symbol;
use crate::{
    theme::Palette,
    view::{self, *},
};
use egui::{Frame, InnerResponse, Stroke, Ui};

/// How round a card is.
pub(super) const ROUND: u8 = 13;
/// How high a line of a command is.
pub(super) const CODE: f32 = 19.5;

/// `.reviewbox`, with the widgets that `contents` puts below each other.
pub(super) fn review<R>(
    ui: &mut Ui,
    contents: impl FnOnce(&mut Ui, &'static Palette) -> R,
) -> InnerResponse<R> {
    let p = view::colors(ui);
    Frame::new()
        .fill(p.tint)
        .stroke(Stroke::new(1_f32, p.accent_line))
        .corner_radius(ROUND)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.;
            contents(ui, p)
        })
}

/// `code` in a review.
pub(super) fn code<'a, A>(p: &Palette, words: impl Into<String>) -> El<'a, A> {
    text(words)
        .face(Face::Mono)
        .px(12.)
        .line(CODE / 12.)
        .ink(p.ink)
        .selectable()
}

/// `small` in a review: it says what stands below it.
pub(super) fn quiet<'a, A>(p: &Palette, words: impl Into<String>) -> El<'a, A> {
    small(p, words).ink(p.accent).weight(530)
}

/// A folder, a command or files with the words that say what it is.
pub(super) fn named<'a, A>(p: &Palette, name: &str, words: impl Into<String>) -> El<'a, A> {
    block().kids([quiet(p, name).mb(4.), code(p, words)])
}

/// A button whose words come from an agent. Long ones take more lines.
pub(super) fn answer<'a, A>(
    p: &'static Palette,
    look: Look,
    words: impl Into<String>,
) -> El<'a, A> {
    btn(p, look, words).words(Wrap::Normal).max_w_part(1.)
}

/// Says which computer the agent works on.
pub(super) fn place_line<'a, A>(p: &Palette, name: &str, server: bool) -> El<'a, A> {
    let words = rich([span("On "), span(name).ink(p.ink).weight(610)]);
    row()
        .gap(5.)
        .px(12.)
        .line(1.45)
        .ink(p.muted)
        .kids([icon(host_symbol(server), 13.), words.min_w(0.)])
}
