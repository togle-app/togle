//! Short lines in the look of the design: how a session stands, and what
//! someone can do about it.
use eframe::egui::{Context, Frame, Id, TopBottomPanel, Ui};
use togle_native_terminal::{
    theme::palette,
    view::{self, *},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    /// Says what happens now.
    Quiet,
    Warn,
    Bad,
}

/// Shows the line where the next widget would stand, as wide as the room.
pub(crate) fn line<A>(
    ui: &mut Ui,
    tone: Tone,
    words: &str,
    buttons: impl IntoIterator<Item = (Look, &'static str, A)>,
) -> Option<A> {
    let p = palette(ui.visuals());
    let (fill, ink) = match tone {
        Tone::Quiet => (p.raised, p.muted),
        Tone::Warn => (p.warn_bg, p.warn),
        Tone::Bad => (p.bad_bg, p.bad),
    };
    let buttons = buttons.into_iter().map(|(look, label, action)| {
        btn(p, look, label)
            .when(look == Look::Text, |el| el.ink(ink))
            .on(action)
    });
    let line = row()
        .wide()
        .gap(10.)
        .pad((9., 17.))
        .fill(fill)
        .ink(ink)
        .px(13.)
        .line(1.4)
        .kid(text(words).grow().min_w(0.))
        .kids(buttons);
    view::show_flow(ui, line).actions.into_iter().next()
}

/// The same at the bottom of the window.
pub(crate) fn below<A>(
    ctx: &Context,
    id: &str,
    tone: Tone,
    words: &str,
    buttons: impl IntoIterator<Item = (Look, &'static str, A)>,
) -> Option<A> {
    let panel = TopBottomPanel::bottom(Id::new(id))
        .frame(Frame::NONE)
        .show_separator_line(false);
    let shown = panel.show(ctx, |ui| line(ui, tone, words, buttons));
    shown.inner
}

/// A line without anything to press.
pub(crate) const NONE: [(Look, &str, ()); 0] = [];
