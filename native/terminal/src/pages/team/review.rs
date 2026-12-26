//! What goes to the linked agents, before it goes there.
use super::{
    agent_in,
    editor::{Agent, close_up, cut, footer, note, source},
};
use crate::{
    pages::{route::warning, tree::form::Fields},
    ui::Symbol,
    view::*,
};
use egui::{Context, Id};
use taffy::prelude::{AlignItems, JustifyContent};

/// The most that a message can have.
pub const MESSAGE: usize = 1000;

pub struct Review<'a> {
    /// The agent whose result goes to another one.
    pub from: Option<Agent>,
    pub agents: Vec<Recipient<'a>>,
    /// Why it can't go out, and whether a new review helps.
    pub problem: Option<(String, bool)>,
    pub ready: bool,
    /// The computers were asked and have not answered yet.
    pub waits: bool,
}

pub struct Recipient<'a> {
    pub key: String,
    pub agent: Agent,
    pub chosen: bool,
    /// Why nobody can message it now.
    pub closed: Option<String>,
    pub text: &'a mut String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ReviewAction {
    /// Adds an agent or takes it away.
    Choose(String),
    /// Starts a new review with what the agents say now.
    Refresh,
    Send,
    Close,
}

type Part<'a> = El<'a, ReviewAction>;

pub fn id() -> Id {
    Id::new("team-review")
}

/// Where the message to this agent is written.
pub fn message(key: &str) -> Id {
    id().with(("message", key))
}

/// `<MessageReview>`
pub fn dialog<'a>(
    form: Fields,
    window: egui::Vec2,
    page: &'a mut Review<'_>,
) -> Dialog<'a, ReviewAction> {
    let p = form.p;
    let tiny = form.narrow && window.x <= 380.;
    let count = page.agents.iter().filter(|one| one.chosen).count();
    let handed = page.from.is_some();
    let rows = form.rows().gap(13.);
    let mut rows = match &page.from {
        Some(agent) => rows.kids([
            source(form, agent, form.face()).kid(small(p, "Source")),
            para("Pass this result to another session. Only the text you approve below goes to the selected agents."),
        ]),
        None => rows.kid(para(
            "Each agent receives only the message under its name. Busy agents wait until their turn ends.",
        )),
    };
    let tallest = (0.48 * window.y).min(320.);
    let (ready, waits) = (page.ready && !page.waits, page.waits);
    let foot = match &page.problem {
        Some((words, renews)) => {
            let renew = || {
                flex().kid(
                    btn(p, Look::Text, "Refresh review")
                        .px(12.5)
                        .on(ReviewAction::Refresh),
                )
            };
            // The words stand in the first line of the box.
            block()
                .m((12., 0.))
                .pad(12.)
                .radius(9.)
                .fill(p.warn_bg)
                .kid(warning(p, words).m(0.).pad(0.))
                .kid_if(*renews, renew)
        }
        None => note(
            p,
            "This review expires in 15 minutes. Nothing goes out before you send it.",
        ),
    };
    rows = rows
        .kids(
            page.agents
                .iter_mut()
                .map(|one| recipient(form, one, tallest)),
        )
        .kid(foot);
    let agents = if count == 1 { "agent" } else { "agents" };
    let verb = if waits {
        "Sending…".to_owned()
    } else {
        format!("Send to {count} {agents}")
    };
    Dialog {
        title: if handed {
            "Review handoff"
        } else {
            "Review messages"
        }
        .to_owned(),
        width: 548.,
        body: rows,
        footer: footer(
            form.narrow,
            tiny,
            [
                close_up(form.narrow, btn(p, Look::Plain, "Cancel")).on(ReviewAction::Close),
                close_up(form.narrow, btn_with(p, Look::Primary, Symbol::Send, verb))
                    .disabled(!ready)
                    .on(ReviewAction::Send),
            ],
        ),
        close: ReviewAction::Close,
    }
}

fn recipient<'a>(form: Fields, one: &'a mut Recipient<'_>, tallest: f32) -> Part<'a> {
    let p = form.p;
    let [mark, words] = agent_in(p, &one.agent, p.paper, form.face());
    let locked = !one.chosen && one.closed.is_some();
    let choose = row()
        .kid(checkbox(p, one.chosen, 16., p.btn).m((0., 4., 0., 0.)))
        .kids([mark, words])
        .maybe(
            one.closed
                .as_ref()
                .map(|reason| small(p, reason).no_shrink()),
        )
        .role(egui::WidgetType::Checkbox)
        .selected(one.chosen)
        .label(format!("Send to {}", one.agent.title))
        .on(ReviewAction::Choose(one.key.clone()));
    let choose = if locked {
        choose.disabled(true).opacity(1.)
    } else {
        choose
    };
    let id = message(&one.key);
    let name = format!("Message for {}", one.agent.title);
    let text = one.chosen.then(|| {
        let field = Message {
            id,
            name: &name,
            hint: "",
            size: 14.,
            line: 1.5,
            pad: 10.,
            tallest: tallest - 2.,
        };
        flex()
            .align(AlignItems::START)
            .justify(JustifyContent::START)
            .mt(12.)
            .min_h(78.)
            .radius(8.)
            .fill(p.paper)
            .border(1., if form.has(id) { p.accent } else { p.border })
            .id(("team-message", &one.key))
            .sense(egui::Sense::click())
            .kid(message_in(p, p.body, field, one.text))
    });
    block()
        .pad(12.)
        .radius(12.)
        .border(1., p.line)
        .fill(p.field)
        .id(("team-recipient", &one.key))
        .kid(choose)
        .maybe(text)
}

/// Shows the dialog and returns what someone did in it.
pub fn show(ctx: &Context, page: &mut Review<'_>) -> Vec<ReviewAction> {
    let form = Fields::new(ctx);
    let window = ctx.content_rect().size();
    let seen = crate::view::dialog(ctx, id(), form.narrow, dialog(form, window, page));
    for one in &mut page.agents {
        cut(one.text, MESSAGE);
        // A press below the words also puts the cursor into the field.
        let around = seen.answer(("team-message", &one.key));
        if around.is_some_and(egui::Response::clicked) {
            ctx.memory_mut(|memory| memory.request_focus(message(&one.key)));
        }
    }
    seen.actions
}
