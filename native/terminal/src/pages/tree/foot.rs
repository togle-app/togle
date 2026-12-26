//! What stands below the tree in the sidebar: what went wrong with it, an
//! update that waits, and what the accounts used of their limits.
use super::TreeAction;
use crate::{
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::*,
};
use egui::Color32;
use taffy::prelude::{AlignItems, JustifyContent};

#[derive(Default)]
pub struct Foot {
    pub news: Option<News>,
    /// The part of Togle that keeps the terminals has an update.
    pub update: Option<String>,
    pub accounts: Vec<Account>,
    /// How many more accounts the full list has.
    pub more: usize,
}

/// What went wrong with the groups of sessions, or what still happens.
pub struct News {
    pub words: String,
    pub waits: bool,
}

/// An account that agents work with.
pub struct Account {
    pub mark: AgentMark,
    pub name: String,
    /// The one that starts again first comes first.
    pub limits: Vec<Limit>,
    /// All of it in words.
    pub tip: String,
}

pub struct Limit {
    /// The time that it counts, such as "5h".
    pub name: String,
    /// In percent.
    pub used: u8,
    /// How long it takes until it starts again.
    pub left: Option<String>,
}

/// A row that says little and opens more.
fn quiet<'a>(p: &'static Palette, action: TreeAction) -> El<'a, TreeAction> {
    press(p)
        .wide()
        .min_h(24.)
        .justify(JustifyContent::FLEX_START)
        .gap(7.)
        .pad((3., 7., 3., 9.))
        .radius(6.)
        .font(11., 470)
        .line(1.4)
        .ink(p.muted)
        .hover(|skin| {
            skin.fill(p.strong).ink(p.ink);
        })
        .on(action)
}

fn ink(p: &Palette, used: u8) -> Color32 {
    match used {
        95.. => p.bad,
        80.. => p.warn,
        _ => p.body,
    }
}

fn limit<'a>(p: &'static Palette, one: &Limit) -> El<'a, TreeAction> {
    let used = format!("{}%", one.used.min(100));
    row()
        .gap(3.)
        .nowrap()
        .fixed()
        .kids([
            text(&one.name),
            text(used).weight(600).tabular().ink(ink(p, one.used)),
        ])
        .maybe(one.left.as_ref().map(|left| text(left).tabular()))
}

fn account<'a>(p: &'static Palette, one: &Account) -> El<'a, TreeAction> {
    quiet(p, TreeAction::Usage)
        .kids([
            tool_mark(p, one.mark, 13.),
            text(&one.name).ellipsis().grow(),
        ])
        .kids(one.limits.iter().map(|one| limit(p, one)))
        .label(format!("Agent usage of {}", one.tip))
        .tip(&one.tip)
}

impl Foot {
    fn bare(&self) -> bool {
        self.news.is_none() && self.update.is_none() && self.accounts.is_empty()
    }
}

/// Nothing when there is nothing to say.
pub fn foot<'a>(p: &'static Palette, page: &Foot) -> Option<El<'a, TreeAction>> {
    if page.bare() {
        return None;
    }
    let news = page.news.as_ref().map(|news| {
        let (symbol, color) = match news.waits {
            true => (Symbol::Clock, p.muted),
            false => (Symbol::Alert, p.warn),
        };
        row()
            .align(AlignItems::START)
            .gap(7.)
            .pad((6., 3., 6., 9.))
            .font(11.5, 470)
            .line(1.45)
            .ink(p.body)
            .kids([
                icon(symbol, 14.).ink(color).mt(1.5),
                text(&news.words).words(Wrap::Normal).grow(),
            ])
            .kid_if(!news.waits, || {
                press(p)
                    .pad(3.)
                    .ink(p.muted)
                    .kid(icon(Symbol::SmallX, 14.))
                    .label("Dismiss")
                    .on(TreeAction::Dismiss)
            })
    });
    let update = page.update.as_ref().map(|words| {
        quiet(p, TreeAction::Update)
            .ink(p.accent)
            .kids([
                icon(Symbol::Refresh, 13.),
                text(words).ellipsis().grow(),
                icon(Symbol::Right, 12.),
            ])
            .label(words)
            .tip("Review the update in Settings. Open terminals stay connected.")
    });
    let more = (page.more > 0).then(|| {
        let words = match page.more {
            1 => "1 more account".to_owned(),
            many => format!("{many} more accounts"),
        };
        quiet(p, TreeAction::Usage)
            .kids([icon(Symbol::Usage, 13.), text(&words).ellipsis().grow()])
            .label(&words)
    });
    let accounts = page.accounts.iter().map(|one| account(p, one));
    Some(
        block()
            .border_t(1., p.line)
            .pad((4., 0., 0.))
            .maybe(news)
            .maybe(update)
            .kids(accounts)
            .maybe(more),
    )
}
