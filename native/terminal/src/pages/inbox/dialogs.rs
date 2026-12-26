//! The dialogs of the Inbox: a reply before someone confirms it, a new
//! message, what went out, and until when a message waits.
use super::*;
use crate::{
    pages::{
        choices::option,
        limits::{Limits, limits},
        route::{note, route_line, rows, warning},
    },
    view::Message as Lines,
};

/// `<MailReview>` and `<ChannelReview>`: what someone confirms.
pub struct Review {
    /// Such as "Review email".
    pub title: String,
    /// The account that it goes out from.
    pub from: String,
    /// Its address, or the channel and the subject.
    pub address: String,
    pub route: Way,
    /// The agent may do it once someone confirms.
    pub confirm: bool,
    /// To whom, and the subject.
    pub to: Option<(String, String)>,
    pub note: String,
    /// Why someone can't confirm it now.
    pub problem: Option<String>,
    /// The text no longer fits, so only the problem shows.
    pub changed: bool,
    /// The words of the last button and its icon.
    pub act: (String, Option<Symbol>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewAction {
    Edit,
    Confirm,
    Close,
}

/// `app` is the width of the whole window.
pub fn review<'a>(
    p: &'static Palette,
    page: &'a Review,
    words: &'a str,
    app: f32,
) -> Dialog<'a, ReviewAction> {
    let box_ = block()
        .pad(16.)
        .radius(13.)
        .border(1., p.accent_line)
        .fill(p.tint)
        .kids([
            small(p, &page.from).weight(530).ink(p.accent).mb(4.),
            strong(p, &page.address),
        ]);
    let route = page.route.as_ref();
    let mut body = rows(app).kid(box_);
    if !page.changed {
        body =
            body.maybe(route.and_then(|route| route_line(p, route, page.confirm)))
                .maybe(page.to.as_ref().map(|(to, subject)| {
                    block().kids([small(p, format!("To {to}")), h3(p, subject)])
                }))
                .kid(text(words).selectable())
                .kid(note(p, Symbol::Shield, &page.note));
    }
    let body = body.maybe(page.problem.as_ref().map(|problem| warning(p, problem)));
    let (act, symbol) = &page.act;
    let confirm = btn_of(
        p,
        Look::Primary,
        [text(act)]
            .into_iter()
            .chain(symbol.map(|symbol| icon(symbol, 14.))),
    );
    Dialog {
        title: page.title.clone(),
        width: 478.,
        body,
        footer: vec![
            btn(p, Look::Plain, "Back to edit").on(ReviewAction::Edit),
            confirm
                .disabled(page.problem.is_some())
                .on(ReviewAction::Confirm),
        ],
        close: ReviewAction::Close,
    }
}

/// `<MailReview>` while someone writes.
pub struct Compose {
    pub title: String,
    /// The addresses that it can go out from.
    pub from: Vec<String>,
    pub chosen: usize,
    /// It answers a message, so only the text can change.
    pub answer: bool,
    pub ready: bool,
    pub problem: Option<String>,
}

pub struct Fields<'a> {
    pub to: &'a mut String,
    pub subject: &'a mut String,
    pub words: &'a mut String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposeAction {
    Review,
    Close,
}

/// The field that has the cursor when the dialog opens.
pub fn compose_start(answer: bool) -> Id {
    Id::new(if answer { "mail-words" } else { "mail-to" })
}

/// The caller opens the list of addresses at the key "mail-from".
pub fn compose<'a>(
    p: &'static Palette,
    page: &'a Compose,
    fields: Fields<'a>,
    app: f32,
    focused: Option<Id>,
) -> Dialog<'a, ComposeAction> {
    let narrow = app < 740.;
    let size = if narrow { 13. } else { 14. };
    let sides = if narrow { 7. } else { 12. };
    let has = |name: &str| focused == Some(Id::new(name));
    let from = page.from.get(page.chosen).cloned().unwrap_or_default();
    let line = |name: &'static str, title: &'static str, value: &'a mut String, hint: &str| {
        let id = Id::new(name);
        let inside = if page.answer {
            text(value.as_str()).px(size).line(1.48).ellipsis()
        } else {
            input_in(p, p.body, id, title, value, hint, size)
        };
        field(p, has(name)).pad((10., sides)).kid(inside)
    };
    let lines = Lines {
        id: Id::new("mail-words"),
        name: "Message",
        hint: "Write a message…",
        size: 14.,
        line: 1.48,
        pad: 0.,
        tallest: 168.,
    };
    let words = field(p, has("mail-words"))
        .align(AlignItems::START)
        .min_h(146.3)
        .kid(message_in(p, p.body, lines, fields.words));
    let body = rows(app).kids([
        titled(
            p,
            "From",
            select(p, "From", from, size)
                .pad((10., sides + 16., 10., sides + 4.))
                .disabled(page.answer)
                .id("mail-from"),
            None,
        ),
        titled(
            p,
            "To",
            line("mail-to", "To", fields.to, "maya@northstar.example"),
            None,
        ),
        titled(
            p,
            "Subject",
            line("mail-subject", "Subject", fields.subject, ""),
            None,
        ),
        titled(p, "Message", words, None),
    ]);
    Dialog {
        title: page.title.clone(),
        width: 478.,
        body: body.maybe(page.problem.as_ref().map(|problem| warning(p, problem))),
        footer: vec![
            btn(p, Look::Plain, "Cancel").on(ComposeAction::Close),
            btn_of(
                p,
                Look::Primary,
                [text("Review email"), icon(Symbol::ArrowRight, 14.)],
            )
            .disabled(!page.ready)
            .on(ComposeAction::Review),
        ],
        close: ComposeAction::Close,
    }
}

/// The form for one more agent that reads a service.
pub struct Connection {
    pub services: Vec<&'static str>,
    pub service: usize,
    /// The chosen agent. The caller opens the list at the key "profile". None
    /// while this computer has no agents.
    pub agent: Option<String>,
    /// Where the checks of GitHub read. Empty while there is no choice. The
    /// caller shows the list at the key "source".
    pub source: Option<String>,
    /// It checks again on weekdays. None when this agent can't.
    pub repeat: Option<bool>,
    /// What checking again means, or why it is not possible.
    pub detail: String,
    /// What the chosen agent gets in a check.
    pub limits: Option<Limits>,
    /// What the chosen source means, or why there is no other one.
    pub about: Option<String>,
    pub ready: bool,
    pub problem: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionAction {
    Service(usize),
    Repeat,
    Check,
    /// There is no agent to choose yet.
    Agents,
    Close,
}

pub fn connection<'a>(
    p: &'static Palette,
    page: &'a Connection,
    app: f32,
) -> Dialog<'a, ConnectionAction> {
    let services = page.services.iter().enumerate();
    let services = services.map(|(at, name)| (at, *name, None));
    let mut body = rows(app).kids([
        para(
            "Choose a service and the agent that reads it. Each check uses the agent’s allowance.",
        ),
        flex().kid(seg(p, &page.service, services, ConnectionAction::Service)),
    ]);
    let next = if let Some(agent) = &page.agent {
        body = body.kid(titled(
            p,
            "Agent",
            select(p, "Agent", agent, 14.)
                .id("profile")
                .align_self(AlignSelf::STRETCH),
            None,
        ));
        let source = page.source.as_ref().map(|source| {
            let choice = select(p, "Source", source, 14.).id("source");
            titled(p, "Source", choice.align_self(AlignSelf::STRETCH), None)
        });
        body = body
            .maybe(source)
            .maybe(page.about.as_ref().map(|about| small(p, about)));
        body = match page.repeat {
            Some(on) => body.kid(row().gap(12.).kids([
                block().grow().kids([
                    strong(p, "Check at 9:00 AM on weekdays").px(13.5),
                    small(p, &page.detail),
                ]),
                toggle(p, on, "Check at 9:00 AM on weekdays").on(ConnectionAction::Repeat),
            ])),
            None => body.kid_if(!page.detail.is_empty(), || small(p, &page.detail)),
        };
        body = body.maybe(page.limits.as_ref().map(|all| limits(p, all)));
        btn(p, Look::Primary, "Connect and check")
            .disabled(!page.ready)
            .on(ConnectionAction::Check)
    } else {
        body = body.kid(para("This computer has no agent profile yet."));
        btn(p, Look::Primary, "Set up an agent").on(ConnectionAction::Agents)
    };
    Dialog {
        title: "Add connection".to_owned(),
        width: 478.,
        body: body.maybe(page.problem.as_ref().map(|problem| warning(p, problem))),
        footer: vec![
            btn(p, Look::Plain, "Cancel").on(ConnectionAction::Close),
            next,
        ],
        close: ConnectionAction::Close,
    }
}

/// A message that went out.
pub struct Sent {
    pub account: Account,
    pub subject: String,
    pub to: String,
    pub words: String,
}

pub fn sent<'a, A>(p: &'static Palette, sent: &'a [Sent], app: f32, close: A) -> Dialog<'a, A> {
    let pad = if app < 740. { 12. } else { 16. };
    let one = |one: &'a Sent| {
        block()
            .pad(pad)
            .radius(13.)
            .border(1., p.line)
            .fill(p.paper)
            .kids([
                flex().kid(badge(p, one.account.color, &one.account.name)),
                h3(p, &one.subject).m((8., 0.)),
                small(p, format!("To {}", one.to)),
                para(&one.words).mt(8.),
            ])
    };
    let body = rows(app)
        .kids(sent.iter().map(one))
        .kid_if(sent.is_empty(), || para("No messages sent yet."));
    Dialog {
        title: "Sent in preview".to_owned(),
        width: 478.,
        body,
        footer: Vec::new(),
        close,
    }
}

/// Until when a message waits.
pub struct Snooze {
    pub words: String,
    /// Such as "Tomorrow · 9 AM".
    pub options: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnoozeAction {
    /// One of the options, by its place.
    Until(usize),
    Close,
}

pub fn snooze<'a>(p: &'static Palette, page: &'a Snooze) -> Dialog<'a, SnoozeAction> {
    let last = page.options.len().saturating_sub(1);
    let time = |(index, words): (usize, &'a String)| {
        option(p, Symbol::Clock, text(words))
            .mb(if index == last { 13. } else { 8. })
            .on(SnoozeAction::Until(index))
    };
    Dialog {
        title: "Snooze in Togle".to_owned(),
        width: 478.,
        body: block()
            .kid(para(&page.words).mb(12.))
            .kids(page.options.iter().enumerate().map(time)),
        footer: Vec::new(),
        close: SnoozeAction::Close,
    }
}

/// A task from one message.
pub struct NewTask {
    /// The computer that keeps the message, and so the task.
    pub host: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewTaskAction {
    Create,
    Close,
}

/// The field that has the cursor when the dialog opens.
pub fn new_task_start() -> Id {
    Id::new("task-name")
}

pub fn new_task<'a>(
    p: &'static Palette,
    page: &'a NewTask,
    title: &'a mut String,
    focused: Option<Id>,
) -> Dialog<'a, NewTaskAction> {
    let ready = !title.trim().is_empty();
    let id = new_task_start();
    let name = field(p, focused == Some(id)).pad((10., 12.)).kid(input_in(
        p,
        p.body,
        id,
        "Task name",
        title,
        "What needs to be done?",
        14.,
    ));
    let words = format!("Saved on {} and linked to this message.", page.host);
    Dialog {
        title: "New task".to_owned(),
        width: 478.,
        body: block().kids([titled(p, "Task name", name, None), small(p, words).mt(10.)]),
        footer: vec![
            btn(p, Look::Plain, "Cancel").on(NewTaskAction::Close),
            btn(p, Look::Primary, "Create task")
                .disabled(!ready)
                .on(NewTaskAction::Create),
        ],
        close: NewTaskAction::Close,
    }
}
