//! Which calendars there are, which ones show and which agent reads them.
use super::Account;
use crate::{
    pages::{
        limits::{Limits, limits},
        route::{self, Route},
    },
    theme::Palette,
    ui::Symbol,
    view::*,
};
use egui::WidgetType;
use taffy::prelude::{AlignItems, AlignSelf};

/// What someone did in the list of calendars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionsAction {
    /// Shows a calendar, or leaves its meetings out.
    Show(usize),
    /// Shows the agent that reads it.
    Agent(usize),
    /// Asks Geni to manage the checks of another computer.
    Geni(usize),
    /// Shows the form for one more calendar.
    Add,
    Repeat,
    Check,
    /// There is no agent to choose yet.
    Agents,
    /// Puts the form away.
    Back,
    Close,
}

pub struct Connections {
    pub calendars: Vec<Connection>,
    /// The form for one more.
    pub adding: Option<AddCalendar>,
    /// Whether the computer can connect one now. A phone has no form for it.
    pub ready: Option<bool>,
    pub problem: Option<String>,
}

pub struct Connection {
    pub account: Account,
    /// None for one that can't be hidden.
    pub shown: Option<bool>,
    /// Where it is and when it was read last.
    pub detail: String,
    /// What keeps its meetings away.
    pub trouble: Option<String>,
    pub route: Option<Route>,
    pub geni: bool,
}

pub struct AddCalendar {
    /// The chosen agent. The caller shows the list at the key "profile". None
    /// while this computer has no agents.
    pub agent: Option<String>,
    /// It checks again every half hour. None when this agent can't.
    pub repeat: Option<bool>,
    /// What checking again means, or why it is not possible.
    pub detail: String,
    /// What the chosen agent gets in a check.
    pub limits: Option<Limits>,
    pub ready: bool,
}

/// `app` is the width of the whole window.
pub fn connections<'a>(
    p: &'static Palette,
    page: &'a Connections,
    app: f32,
) -> Dialog<'a, ConnectionsAction> {
    let calendars = page.calendars.iter().enumerate();
    let body = route::rows(app)
        .kid(para(
            "Choose which calendars show. Hidden ones still count as busy.",
        ))
        .kid(block().kids(calendars.map(|(at, one)| calendar(p, at, one))))
        .maybe(page.adding.as_ref().map(|form| add(p, form)))
        .maybe(page.problem.as_ref().map(|why| route::warning(p, why)));
    let mut footer = Vec::new();
    if let Some(ready) = page.ready.filter(|_| page.adding.is_none()) {
        footer.push(
            btn_with(p, Look::Text, Symbol::Plus, "Use an agent’s calendar")
                .disabled(!ready)
                .on(ConnectionsAction::Add),
        );
        footer.push(space());
    }
    footer.push(btn(p, Look::Primary, "Done").on(ConnectionsAction::Close));
    Dialog {
        title: "Calendars".to_owned(),
        width: 478.,
        body,
        footer,
        close: ConnectionsAction::Close,
    }
}

/// `.source-option`, with the agent below the calendar.
fn calendar<'a>(p: &'static Palette, at: usize, one: &'a Connection) -> El<'a, ConnectionsAction> {
    let name = &one.account.name;
    let quiet = one.shown == Some(false);
    let words = block()
        .grow()
        .kid(strong(p, name).when(quiet, |el| el.ink(p.muted)))
        .kid(match &one.trouble {
            Some(why) => small(p, why).ink(p.warn),
            None => small(p, &one.detail),
        });
    let mark = match one.shown {
        Some(on) => checkbox(p, on, 16., one.account.color),
        None => flex().center().square(16.).kid(dot(one.account.color)),
    };
    let choice = flex()
        .align(AlignItems::START)
        .gap(12.)
        .grow()
        .kids([mark.fixed().m((3., 0.)), words])
        .label(format!("Show {name}"));
    let choice = match one.shown {
        Some(on) => choice
            .role(WidgetType::Checkbox)
            .selected(on)
            .on(ConnectionsAction::Show(at)),
        None => choice,
    };
    let agent = one.route.as_ref().map(|route| {
        route::agent_tag(p, route, false)
            .label(format!("Agent for {name}: {}", route.label()))
            .on(ConnectionsAction::Agent(at))
    });
    let help = one.geni.then(|| {
        btn(p, Look::Quiet, "Manage with Geni")
            .label(format!("Manage {name} with Geni"))
            .on(ConnectionsAction::Geni(at))
    });
    row()
        .wrap()
        .gap(8.)
        .pad(11.)
        .border_t(1., p.hair)
        .kid(choice)
        .maybe(agent)
        .maybe(help)
}

fn add<'a>(p: &'static Palette, form: &'a AddCalendar) -> El<'a, ConnectionsAction> {
    let head = [
        h3(p, "Use an agent’s calendar"),
        para(
            "The agent reads the next 7 days with its own calendar tools. Each check uses its allowance.",
        ),
    ];
    let card = block()
        .pad(16.)
        .radius(13.)
        .border(1., p.line)
        .fill(p.paper)
        .kids(head);
    let back = btn(p, Look::Plain, "Cancel").on(ConnectionsAction::Back);
    let Some(agent) = &form.agent else {
        return card.kid(row().mt(12.).kids([
            btn(p, Look::Soft, "Set up an agent").on(ConnectionsAction::Agents),
            back,
        ]));
    };
    let repeat = match form.repeat {
        Some(on) => row().gap(12.).mt(12.).kids([
            block().grow().kids([
                strong(p, "Check every 30 minutes").px(13.5),
                small(p, &form.detail),
            ]),
            toggle(p, on, "Check every 30 minutes").on(ConnectionsAction::Repeat),
        ]),
        None => small(p, &form.detail).mt(12.),
    };
    card.kid(
        block().mt(12.).kid(titled(
            p,
            "Agent",
            select(p, "Agent", agent, 14.)
                .id("profile")
                .align_self(AlignSelf::STRETCH),
            None,
        )),
    )
    .kid(repeat)
    .maybe(form.limits.as_ref().map(|all| limits(p, all).mt(12.)))
    .kid(
        row().mt(14.).kids([
            btn(p, Look::Primary, "Check calendar")
                .disabled(!form.ready)
                .on(ConnectionsAction::Check),
            back,
        ]),
    )
}
