//! The ways into an area from the pages and from Ask Geni.
use super::Area;
use crate::{
    theme::Palette,
    ui::Symbol,
    view::{El, Look, btn_icon, btn_of, icon, orb, press, row, text, veil},
};
use taffy::prelude::JustifyContent;
use togle_session::Service;

/// "Manage Inbox" or "Manage Calendar" in the head of the area's page. It is
/// marked while Ask Geni shows the area.
pub fn manage_button<'a, A>(p: &'static Palette, area: Area, open: bool, on: A) -> El<'a, A> {
    let words = format!("Manage {}", area.name());
    btn_of(
        p,
        Look::Soft,
        [
            orb(19.),
            text(words.clone()),
            icon(Symbol::ArrowNe, 14.).to_end(),
        ],
    )
    .gap(8.)
    .min_h(35.)
    .label(words)
    .selected(open)
    .when(open, |el| el.inset(0., 0., 1., p.accent_line))
    .on(on)
}

/// What the line names: "Inbox · All accounts", or one account and one of its
/// sources.
pub fn area_label(area: Area, account: Option<&str>, source: Option<Service>) -> String {
    let mut words = format!("{} · {}", area.name(), account.unwrap_or("All accounts"));
    if let Some(source) = source {
        words.push_str(" · ");
        words.push_str(source.label());
    }
    words
}

/// The line above a coordinator's conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaLine {
    pub area: Area,
    /// See [`area_label`].
    pub label: String,
    /// Geni was opened on the area from somewhere else, and can go back.
    pub back: bool,
    /// "thread" or "event": what is open beside the panel.
    pub item: Option<&'static str>,
    pub clears: bool,
}

/// What someone pressed in the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaPress {
    /// Talk to an agent of one account.
    Pick,
    /// Back to what Geni showed before.
    Back,
    /// The conversation about what is open beside the panel.
    Item,
    /// Ask whether to clear the conversation.
    Clear,
}

/// `.area-context`.
pub fn area_line<'a, A>(
    p: &'static Palette,
    line: &AreaLine,
    act: impl Fn(AreaPress) -> A,
) -> El<'a, A> {
    let link = |words: String, symbol: Option<Symbol>| {
        press(p)
            .gap(4.)
            .pad((4., 0.))
            .px(12.)
            .ink(p.accent)
            .nowrap()
            .no_shrink()
            .kid(text(words))
            .maybe(symbol.map(|symbol| icon(symbol, 13.)))
    };
    let choose = format!("Choose {} agent", line.area.name());
    let picker = press(p)
        .gap(6.)
        .grow()
        .min_w(0.)
        .justify(JustifyContent::START)
        .px(12.)
        .ink(p.accent)
        .label(choose)
        .tip("Talk to an account agent")
        .hover(|_| {})
        .kids([
            text(line.label.clone()).weight(580).ink(p.body).ellipsis(),
            icon(Symbol::Chevron, 14.),
        ])
        .on(act(AreaPress::Pick));
    let way = if line.back {
        Some(link("Back to view".to_owned(), None).on(act(AreaPress::Back)))
    } else {
        line.item.map(|kind| {
            link(format!("This {kind}"), Some(Symbol::ArrowNe)).on(act(AreaPress::Item))
        })
    };
    row()
        .gap(7.)
        .pad((8., 17.))
        .min_h(43.)
        .no_shrink()
        .px(12.)
        .ink(p.muted)
        .fill(veil(p.tint, 97))
        .border_b(1., p.line)
        .kid(icon(line.area.symbol(), 16.).ink(p.accent))
        .kid(picker)
        .maybe(way)
        .kid_if(line.clears, || {
            btn_icon(p, Look::Quiet, Symbol::Trash, 16., "Clear conversation")
                .on(act(AreaPress::Clear))
        })
}
