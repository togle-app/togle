//! The page of the checks that a background agent makes of one source, such
//! as the email of an account.
use super::{PlanPress, Room, TasksAction, follow, task};
use crate::{
    pages::{accounts::symbol, jobs::Checks},
    theme::Palette,
    ui::Symbol,
    view::*,
};

type Part<'a> = El<'a, TasksAction>;

/// The checks of one source, and what someone does about them.
pub struct SourcePage {
    pub key: String,
    /// The icon and the name of its computer.
    pub device: (Symbol, String),
    /// Its place in the list, and how many there are.
    pub place: Option<(usize, usize)>,
    pub title: String,
    pub checks: Checks,
    /// Its computer can't be reached, so nothing here can change.
    pub warning: Option<String>,
    /// The review of the removal is open.
    pub review: bool,
    /// Its computer has yet to answer, so nobody can remove the agent now.
    pub waits: bool,
}

pub(super) fn source<'a>(p: &'static Palette, data: SourcePage, room: Room) -> Part<'a> {
    let press = |press: PlanPress| TasksAction::Plan(press);
    let known = data.checks.named().map(str::to_owned);
    let Checks {
        service,
        account,
        computer,
        when,
        updated,
        next,
        worker,
        fixed,
    } = data.checks;
    let name = service.label();
    let tile = flex()
        .center()
        .square(34.)
        .fixed()
        .radius(10.)
        .fill(p.tint)
        .ink(p.accent)
        .kid(icon(symbol(service), 19.));
    let place = match &known {
        Some(account) => format!("{account} · {computer}"),
        None => computer,
    };
    let place = small(p, place).line(1.5);
    // It stands in a line of the page's own 15 px text.
    let title = text(name).font(14., 610).line(22.2 / 14.).ink(p.ink);
    let who = row()
        .gap(9.)
        .kid(tile)
        .kid(block().grow().min_w(0.).kids([title, place]));
    let fact = |label: &str, value: String| {
        block().kids([
            text(label).px(12.).line(1.48).ink(p.muted),
            text(value).px(15.).line(1.48),
        ])
    };
    let facts = flex()
        .wrap()
        .gap(22.)
        .kids([fact("Last update", updated), fact("Next check", next)]);
    let words = |words: String| text(words).px(14.).line(1.5);
    let below = if data.review {
        let blocked = data.warning.or(fixed);
        let ready = blocked.is_none() && !data.waits;
        let which = known.map_or_else(String::new, |account| format!(" for {account}"));
        let review = col()
            .wide()
            .gap(12.)
            .pad(16.)
            .radius(13.)
            .fill(p.tint)
            .border(1., p.accent_line)
            .kid(h3(p, "Remove this background agent?"));
        match blocked {
            Some(why) => review.kid(task::warning(p, why).m(0.)),
            None => review.kids([
                words(worker),
                words(format!(
                    "This ends only these {name} checks{which}. The connected tool, \
                     latest report and conversations stay available."
                )),
            ]),
        }
        .kid(
            row().wrap().kids([
                btn(p, Look::Plain, "Cancel").on(press(PlanPress::Cancel)),
                btn(p, Look::Danger, "Confirm removal")
                    .disabled(!ready)
                    .on(press(PlanPress::Confirm)),
            ]),
        )
    } else {
        let status = btn(p, Look::Outline, "Check status").on(press(PlanPress::CheckStatus));
        let removable = fixed.is_none();
        col()
            .wide()
            .gap(12.)
            .maybe(data.warning.map(|words| task::warning(p, words).m(0.)))
            .kid(row().wrap().kid(status).kid_if(removable, || {
                btn(p, Look::Quiet, "Remove agent")
                    .disabled(data.waits)
                    .on(press(PlanPress::Remove))
            }))
            .maybe(fixed.map(|why| small(p, why).line(1.5)))
    };
    let body = task::content(room)
        .id(("source checks", data.key))
        .gap(17.)
        .kid(task::heading(p, data.title, room))
        .kid(
            col()
                .wide()
                .gap(12.)
                .kids([who, text(when).px(15.).line(1.6), facts, below]),
        );
    let over = follow::bar(p, data.device, account, data.place, "schedule", room);
    col().kids([over, body])
}
