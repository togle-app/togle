//! Direct agent messages. Sharing the rest of a conversation is optional
//! and lives on a separate page. Opening either page changes nothing.
mod teams;
#[cfg(test)]
mod tests;

use super::tree::form::Fields;
use crate::{ui::Symbol, view::*};
use egui::{Context, Id};
use togle_session::{
    collab::{Browse, Letter, Partner, Receipt, Request, Right, View},
    team::Key,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Press {
    Teams,
    Sharing,
    Previous,
    Next,
    Select(Key),
    Back,
    Manage,
    Request(Request),
    Close,
}

#[derive(Default)]
pub struct Selection {
    teams: bool,
    editor: teams::Editor,
    pub sharing: bool,
    pub session: Option<Key>,
    pub filter: String,
    pub page: u32,
    pub searching: bool,
}

impl Selection {
    pub fn browse(&self) -> Option<Browse> {
        (self.sharing || self.session.is_some()).then(|| Browse {
            filter: self.filter.trim().chars().take(180).collect(),
            page: self.page,
            selected: self.session.clone(),
        })
    }

    pub fn choose(&mut self, press: Press) {
        match press {
            Press::Teams => self.teams = true,
            Press::Back if self.teams => self.teams = false,
            Press::Sharing => self.sharing = true,
            Press::Previous => self.page = self.page.saturating_sub(1),
            Press::Next => self.page = self.page.saturating_add(1),
            Press::Back if self.session.is_some() => self.session = None,
            Press::Back => *self = Self::default(),
            Press::Select(key) => self.session = Some(key),
            _ => {}
        }
    }
}

pub struct Panel<'a> {
    pub title: &'a str,
    pub view: Option<&'a View>,
    pub selection: &'a mut Selection,
    pub busy: bool,
    pub problem: Option<&'a str>,
}

fn identity(one: &Partner) -> String {
    let party = &one.party;
    let mut place = party.provider.label().to_owned();
    for part in one.account.iter().chain([&party.computer]) {
        place.push_str(" · ");
        place.push_str(part);
    }
    if !one.project.is_empty() {
        place.push_str(" · ");
        place.push_str(&one.project);
    }
    place
}

fn summary(one: &Partner) -> String {
    let mut parts = vec![identity(one)];
    if one.by_lead {
        parts.push("Geni link".to_owned());
    }
    match (one.may.is_some(), one.lets.is_some()) {
        (true, true) => parts.push("Sharing progress both ways".to_owned()),
        (true, false) => parts.push("Shares progress with this session".to_owned()),
        (false, true) => parts.push("Can read this session’s progress".to_owned()),
        _ => {}
    }
    if one.pending {
        parts.push("Waiting for the other computer".to_owned());
    }
    parts.join("\n")
}

fn partner<'a>(form: Fields, one: &Partner, shared: bool) -> El<'a, Press> {
    let p = form.p;
    let key = one.party.key.clone();
    let verb = if shared { "Details" } else { "Choose" };
    row().gap(10.).kids([
        block()
            .grow()
            .kids([strong(p, &one.party.title), small(p, summary(one))]),
        btn(p, Look::Soft, verb)
            .label(format!("{verb} · {}", one.party.place()))
            .id(("partner", key.clone()))
            .on(Press::Select(key)),
    ])
}

fn changes<'a>(
    form: Fields,
    view: &View,
    session: &str,
    one: &Partner,
    outgoing: bool,
    busy: bool,
) -> El<'a, Press> {
    let p = form.p;
    let me = Key::here(view.session);
    let other = one.party.key.clone();
    let (here, there) = if session == one.party.title {
        (
            "This session",
            format!("{} · {}", one.party.title, one.party.computer),
        )
    } else {
        (session, one.party.title.clone())
    };
    // Request::Allow grants the reader (from) access to the author (to).
    // Show the direction the private information would actually travel.
    let (from, to, now, subject) = if outgoing {
        (me, other, one.may, format!("{there} → {here}"))
    } else {
        (other, me, one.lets, format!("{here} → {there}"))
    };
    let card = block().kid(strong(p, &subject));
    if (outgoing && view.leads) || (!outgoing && !view.leads && one.by_lead && one.lets.is_some()) {
        let state = if now.is_some() { "Shared" } else { "Private" };
        return card.kid(small(p, format!("{state} · Managed in the Geni session")));
    }
    let mut options = row().wrap().gap(6.).mt(7.);
    // An older saved Send grant also shared progress. Never create one.
    for (right, name) in [(None, "Private"), (Some(Right::Read), "Share progress")] {
        let active = now.is_some() == right.is_some();
        let button = if active {
            btn_with(p, Look::Soft, Symbol::Check, name)
                .gap(4.)
                .border(1., p.accent)
                .hover(|_| {})
                .label(format!("{subject} · {name} · Selected"))
        } else {
            btn(p, Look::Outline, name)
                .label(format!("{subject} · {name}"))
                .disabled(busy)
                .on(Press::Request(Request::Allow {
                    from: from.clone(),
                    to: to.clone(),
                    right,
                }))
        }
        .pad((7., 7.))
        .selected(active)
        .id(("access", &from, &to, name));
        options = options.kid(button);
    }
    card.kid(options)
}

fn letter<'a>(form: Fields, one: &Letter, busy: bool, view: &View) -> El<'a, Press> {
    let p = form.p;
    let status = one.receipt.words();
    let heading = format!("{} → {}", one.from.title, one.to.title);
    let time = i64::try_from(one.at)
        .ok()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|time| {
            time.with_timezone(&chrono::Local)
                .format(" · %b %d, %H:%M")
                .to_string()
        })
        .unwrap_or_default();
    let mut card = form.review().kids([
        strong(p, heading),
        small(
            p,
            format!(
                "{} → {} · {status}{time}",
                one.from.computer, one.to.computer
            ),
        ),
        para(&one.text).mt(7.),
    ]);
    match &one.receipt {
        Receipt::Held { why } => {
            let decide = |send, name, look| {
                btn(p, look, name)
                    .id(("decide", &one.id, send))
                    .disabled(busy)
                    .on(Press::Request(Request::Decide {
                        message: one.id.clone(),
                        send,
                    }))
            };
            card = card.kids([
                small(p, why.for_person()).mt(7.),
                row().gap(8.).mt(8.).kids([
                    decide(false, "Dismiss", Look::Plain),
                    decide(true, "Send once", Look::Primary),
                ]),
            ]);
        }
        Receipt::Waiting => {
            if let Some(reason) = view.waiting.get(&one.id) {
                card = card.kid(small(p, reason).mt(7.));
            }
        }
        Receipt::Unknown => {
            card = card.kid(
                small(
                    p,
                    "Delivery is unconfirmed. Check the receiving session before sending again.",
                )
                .ink(p.warn),
            );
        }
        Receipt::Refused { text } => card = card.kid(small(p, text).ink(p.warn)),
        _ => {}
    }
    card
}

fn body<'a>(form: Fields, page: Panel<'a>) -> Dialog<'a, Press> {
    let p = form.p;
    let selected = page.selection.session.as_ref();
    let mut rows = form.rows().gap(13.).kid(strong(p, page.title));
    if let Some(reason) = page.problem {
        rows = rows.kid(small(p, reason).ink(p.warn));
    }
    let mut footer = Vec::new();
    let sharing = selected.is_some() || page.selection.sharing;
    if sharing {
        footer.push(btn(p, Look::Plain, "Back").on(Press::Back));
    } else if page.view.is_some() {
        rows = rows.kid(row().kid(btn(p, Look::Soft, "Teams").on(Press::Teams)));
        footer.push(btn(p, Look::Plain, "Progress sharing").on(Press::Sharing));
    }
    footer.push(btn(p, Look::Outline, "Done").on(Press::Close));
    if let Some(view) = page.view {
        if !sharing && (view.no_tools || !view.tools) {
            let note = if view.no_tools {
                "This agent can’t use Togle’s messaging tools."
            } else {
                if view.mailbox == togle_session::collab::Mailbox::Registered {
                    "Messaging tools were registered. Waiting for the agent to connect."
                } else {
                    "This session started without messaging tools. Check Agent messaging in Settings under Tasks & terminal, then reopen the agent."
                }
            };
            rows = rows.kid(small(p, note));
        }
        if !sharing && view.tools {
            let detail = match (view.automatic, view.attached) {
                (Some(true), true) => {
                    "Automatic pickup waits for a verified idle prompt. Stop, drafts and approvals take priority."
                }
                (Some(true), false) => {
                    "Mailbox only. Continue a saved conversation with a supported Codex or Claude Code build to enable idle pickup."
                }
                _ => "Messages wait for the agent to check its mailbox. No reminders are typed.",
            };
            rows = rows.kid(small(p, detail));
            if let Some(on) = view.automatic {
                let label = if on {
                    "Pause automatic pickup"
                } else {
                    "Enable automatic pickup"
                };
                rows = rows.kid(row().kid(btn(p, Look::Soft, label).on(Press::Request(
                    Request::Automatic {
                        session: view.session,
                        enabled: !on,
                    },
                ))));
                if !on {
                    rows=rows.kid(small(p,"Applies on Continue with Codex 0.180.0 or Windows Claude Code 2.1.358. Claude waits up to 10 minutes after startup or a turn. Automatic turns use account allowance."));
                }
            }
        }
        if let Some(key) = selected {
            let paired = view
                .partners
                .iter()
                .chain(&view.others)
                .find(|one| one.party.key == *key);
            if let Some(one) = paired {
                rows = rows.kids([
                    form.review().kids([strong(p, &one.party.title), small(p, identity(one))]),
                    small(p, "Sharing progress lets the receiving agent read recent chat and the latest reply. Agents can still message each other when progress is private."),
                    changes(form, view, page.title, one, false, page.busy),
                    changes(form, view, page.title, one, true, page.busy),
                ]);
                if one.party.key.host.is_some() {
                    rows = rows.kid(small(p, "Either computer can stop sharing progress."));
                }
                if one.pending {
                    rows = rows
                        .kid(small(p, "Waiting for the other computer to confirm.").ink(p.warn));
                }
            } else {
                rows = rows.kid(para("This session is no longer available."));
            }
        } else if page.selection.sharing {
            let browse = page.selection.browse().unwrap_or_default();
            rows = rows.kid(small(p, "Optional. Choose who can read recent chat and the latest reply. Messages work without sharing progress."));
            if view.leads {
                rows = rows
                    .kid(row().kid(btn(p, Look::Soft, "Manage linked sessions").on(Press::Manage)));
            }
            let shared = view
                .partners
                .iter()
                .filter(|_| browse.page == 0)
                .map(|one| (one, true));
            let matches = shared
                .chain(view.others.iter().map(|one| (one, false)))
                .filter(|(one, _)| browse.matches(&one.party, &one.project));
            rows = rows.kid(form.input(
                Id::new(("partner-filter", view.session)),
                "Find a session",
                &mut page.selection.filter,
                "Search sessions or computers",
            ));
            if page.selection.searching {
                rows = rows.kid(small(p, "Searching…"));
            } else {
                if browse.page > 0 || view.more {
                    rows = rows.kid(
                        row().wrap().gap(6.).kids([
                            btn(p, Look::Outline, "Previous")
                                .disabled(browse.page == 0)
                                .on(Press::Previous),
                            small(p, format!("Page {}", browse.page.saturating_add(1))),
                            btn(p, Look::Outline, "Next")
                                .disabled(!view.more)
                                .on(Press::Next),
                        ]),
                    );
                }
                let mut any = false;
                for (one, shared) in matches {
                    any = true;
                    rows = rows.kid(partner(form, one, shared));
                }
                if !any {
                    let none = if browse.page > 0 {
                        "No more sessions. Go back one page."
                    } else if browse.filter.is_empty() {
                        "Start another agent here or on a paired computer."
                    } else {
                        "No matching sessions."
                    };
                    rows = rows.kid(small(p, none));
                }
            }
        } else {
            if view.letters.is_empty() {
                rows = rows.kid(para("No agent messages yet."));
                if view.tools && !view.no_tools {
                    rows = rows.kid(small(
                        p,
                        "Ask this agent to work with another session by name.",
                    ));
                }
            }
            let held = |one: &&Letter| matches!(one.receipt, Receipt::Held { .. });
            let history = view
                .letters
                .iter()
                .filter(held)
                .chain(view.letters.iter().filter(|one| !held(one)));
            for one in history {
                rows = rows.kid(letter(form, one, page.busy, view));
            }
        }
    } else if page.problem.is_none() {
        rows = rows.kid(small(p, "Loading…"));
    }
    Dialog {
        title: if sharing {
            "Progress sharing"
        } else {
            "Agent messages"
        }
        .into(),
        width: 536.,
        body: rows,
        footer,
        close: Press::Close,
    }
}

pub fn show(ctx: &Context, session: u64, page: Panel<'_>) -> Vec<Press> {
    if page.selection.teams {
        return teams::show(ctx, session, page);
    }
    let form = Fields::new(ctx);
    let id = Id::new((
        "session-partners",
        session,
        page.selection.sharing,
        &page.selection.session,
    ));
    dialog(ctx, id, form.narrow, body(form, page)).actions
}
