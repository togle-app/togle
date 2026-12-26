//! What an agent used of its account.
use crate::{
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::*,
};
use egui::Color32;

/// The usage of one agent with one account.
pub struct Usage {
    pub mark: AgentMark,
    pub name: String,
    /// The name of the account and its color.
    pub account: Option<(String, Color32)>,
    /// How much it used, such as "126,000".
    pub total: String,
    pub limits: Vec<Limit>,
    /// What each computer used of it.
    pub parts: Vec<(Symbol, String)>,
    /// Why there is no limit to see.
    pub note: String,
}

/// A part of the account that comes back after some time.
pub struct Limit {
    /// From 0 to 1.
    pub used: f32,
    /// Such as "42% of account limit".
    pub words: String,
    /// Such as "Resets in 3 days".
    pub resets: String,
}

/// `.block.usage`.
pub(super) fn usage<'a, A>(p: &'static Palette, usage: Usage, narrow: bool) -> El<'a, A> {
    let words = |words: String| strong(p, words).px(13.5).line(1.56);
    let head = row()
        .kids([tool_mark(p, usage.mark, 18.), words(usage.name)])
        .maybe(usage.account.map(|(name, color)| badge(p, color, name)))
        .kids([space(), words(usage.total)]);
    let limits = usage.limits.into_iter().flat_map(|limit| {
        let used = limit.used.clamp(0., 1.);
        let bar = flex()
            .h(5.)
            .m((17., 0., 9.))
            .radius(9.)
            .fill(p.strong)
            .kid(block().w_part(used).radius(9.).fill(p.accent));
        let about = row().kids([
            small(p, limit.words),
            space(),
            small(p, limit.resets).text_align(egui::Align::Max),
        ]);
        [bar, about]
    });
    let parts: Vec<_> = usage
        .parts
        .into_iter()
        .map(|(symbol, words)| {
            inline()
                .font(12., 440)
                .line(1.4)
                .ink(p.muted)
                .kids([icon(symbol, 14.), text(words)])
        })
        .collect();
    block()
        .fill(p.list)
        .border(1., p.line)
        .radius(12.)
        .pad(if narrow { (12., 12.) } else { (15., 16.) })
        .kid(head)
        .kids(limits)
        .kid_if(!usage.note.is_empty(), || small(p, usage.note).mt(9.))
        .kid_if(!parts.is_empty(), || {
            row()
                .wrap()
                .gap(14.)
                .mt(12.)
                .pad((12., 0., 0., 0.))
                .border_t(1., p.line)
                .kids(parts)
        })
}
