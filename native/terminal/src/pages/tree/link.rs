//! Links the agent of a session to a task, and shows the link that it has.
use super::{
    form::*,
    task::{Master, Review, Trouble},
};
use crate::{
    ui::AgentMark,
    view::{Look, *},
};
use egui::{Context, Id};

pub struct LinkTask<'a> {
    pub place: Place,
    /// The open tasks after "Create a new task". No options, no list.
    pub tasks: Choices,
    /// The instructions of the chosen task. None for a new one.
    pub instructions: Option<String>,
    pub name: &'a mut String,
    pub details: &'a mut String,
    pub agents: Choices,
    pub mark: Option<AgentMark>,
    /// The agent that runs there already.
    pub master: Option<Master>,
    /// Where a new agent opens.
    pub note: Option<String>,
    pub trouble: Option<Trouble>,
    pub ready: bool,
    pub waits: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LinkAction {
    Task(Took),
    Agent(Took),
    AddAgent,
    /// Does what the trouble offers.
    Repair,
    Start,
    Close,
}

pub fn id() -> Id {
    Id::new("link-task")
}

/// Where the name of a new task is written.
pub fn name() -> Id {
    id().with("name")
}

/// Where the instructions of a new task are written.
pub fn details() -> Id {
    id().with("details")
}

/// `<LinkTask>`
pub fn dialog<'a>(form: Fields, page: &'a mut LinkTask<'_>) -> Dialog<'a, LinkAction> {
    let p = form.p;
    let new = page.instructions.is_none();
    let mut rows = form.rows().kid(form.place(&page.place));
    rows = if page.tasks.options.is_empty() {
        rows.kid(small(
            p,
            "Create a task for this group. Available tasks on the same computer and account also appear here.",
        ))
    } else {
        rows.kid(form.list("task", "Task", &page.tasks))
    };
    rows = match &page.instructions {
        Some(words) => rows.kid(
            form.review()
                .kids([form.quiet("Instructions"), para(words)]),
        ),
        None => rows.kids([
            form.line(name(), "Task name", page.name, ""),
            form.lines(
                details(),
                "Instructions (optional)",
                page.details,
                "What should the agent do?",
            ),
        ]),
    };
    rows = rows
        .kid(match &page.master {
            Some(master) => form.master(master),
            None if page.agents.options.is_empty() => {
                row().kid(btn(p, Look::Soft, "Add an agent profile").on(LinkAction::AddAgent))
            }
            None => form.agent("agent", "Master agent profile", &page.agents, page.mark),
        })
        .maybe(page.note.as_ref().map(|words| small(p, words)))
        .maybe(
            page.trouble
                .as_ref()
                .map(|trouble| form.trouble(trouble, LinkAction::Repair)),
        );
    let verb = match (page.waits, new) {
        (true, _) => "Starting…",
        (false, true) => "Create and start",
        (false, false) => "Link and start",
    };
    Dialog {
        title: "Link task".to_owned(),
        width: 478.,
        body: rows,
        footer: answers(
            p,
            &LinkAction::Close,
            verb,
            page.ready && !page.waits,
            LinkAction::Start,
        ),
        close: LinkAction::Close,
    }
}

/// Shows the dialog and returns what someone did in it.
pub fn show(ctx: &Context, page: &mut LinkTask<'_>) -> Vec<LinkAction> {
    let form = Fields::new(ctx);
    let entered = form.entered(ctx, name());
    let mut seen = crate::view::dialog(ctx, id(), form.narrow, dialog(form, page));
    if page.instructions.is_none() {
        starts_in(ctx, id(), name());
    }
    let task = page.tasks.pick(seen.answer("task"));
    let agent = page.agents.pick(seen.answer("agent"));
    seen.actions.extend(task.map(LinkAction::Task));
    seen.actions.extend(agent.map(LinkAction::Agent));
    if entered && page.ready && !page.waits {
        seen.actions.push(LinkAction::Start);
    }
    seen.actions
}

/// What unlinking means for the agent, or what keeps the task there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tie {
    /// The agent goes on without the task.
    Agent,
    /// The Geni session keeps the agents that it leads.
    Geni,
    /// The agent still works on it.
    Working,
    /// Its checks stopped before the end.
    Stopped,
}

impl Tie {
    fn words(self) -> &'static str {
        match self {
            Self::Agent => {
                "The task and its conversation stay in Tasks. The agent stays open in this group as an independent tab."
            }
            Self::Geni => {
                "The task stays in Tasks. Your Geni session and its linked agents stay together."
            }
            Self::Working => "Finish or stop the current work in Tasks before unlinking.",
            Self::Stopped => "Resume checks from this task and finish them before unlinking.",
        }
    }

    fn holds(self) -> bool {
        matches!(self, Self::Working | Self::Stopped)
    }
}

/// The task that an agent works on.
pub struct TaskLink {
    pub task: Review,
    pub tie: Tie,
    pub trouble: Option<Trouble>,
    pub waits: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlinkAction {
    Unlink,
    /// Shows the task in Tasks.
    Open,
    Repair,
    Close,
}

/// `<UnlinkTask>`
pub fn unlink(form: Fields, page: &TaskLink) -> Dialog<'_, UnlinkAction> {
    let p = form.p;
    let review = form
        .review()
        .kids([strong(p, &page.task.title), form.quiet(&page.task.place)]);
    let words = para(page.tie.words());
    let rows = form.rows().kids([review, words]).maybe(
        page.trouble
            .as_ref()
            .map(|trouble| form.trouble(trouble, UnlinkAction::Repair)),
    );
    let yes = if page.tie.holds() {
        btn(p, Look::Soft, "Open task").on(UnlinkAction::Open)
    } else {
        btn(p, Look::Primary, "Unlink task")
            .disabled(page.waits)
            .on(UnlinkAction::Unlink)
    };
    Dialog {
        title: "Task link".to_owned(),
        width: 478.,
        body: rows,
        footer: vec![btn(p, Look::Plain, "Cancel").on(UnlinkAction::Close), yes],
        close: UnlinkAction::Close,
    }
}

/// Shows the link and returns what someone did about it.
pub fn show_link(ctx: &Context, page: &TaskLink) -> Vec<UnlinkAction> {
    let form = Fields::new(ctx);
    let id = Id::new("task-link");
    crate::view::dialog(ctx, id, form.narrow, unlink(form, page)).actions
}
