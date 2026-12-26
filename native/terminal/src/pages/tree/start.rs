//! Starts a terminal or an agent in a folder.
use super::form::*;
use crate::{pages::route::warning, ui::AgentMark, ui::Symbol, view::*};
use egui::{Context, Id};
use taffy::prelude::JustifyContent;

/// What a new session runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    Terminal,
    #[default]
    Agent,
    /// Geni, which leads other agents. Its own form takes over from here.
    Geni,
    /// A program that someone names, with its arguments.
    Program,
}

impl Kind {
    /// The ones that a computer itself offers.
    pub const ALL: [Self; 3] = [Self::Terminal, Self::Agent, Self::Geni];

    fn face(self) -> (&'static str, Symbol) {
        match self {
            Self::Terminal | Self::Program => ("Terminal", Symbol::Terminal),
            Self::Agent => ("Agent", Symbol::Bot),
            Self::Geni => ("Geni", Symbol::GeniSpark),
        }
    }
}

/// Which of the `offered` ones to start. A single one leaves no choice.
pub(in crate::pages) fn kinds<'a, A>(
    form: Fields,
    chosen: Kind,
    offered: &[Kind],
    set: impl Fn(Kind) -> A,
) -> Option<El<'a, A>> {
    let options = offered.iter().map(|&kind| {
        let (words, symbol) = kind.face();
        (kind, words, (!form.narrow).then_some(symbol))
    });
    (offered.len() > 1).then(|| {
        seg(form.p, &chosen, options, set).each(|el| {
            el.stretch()
                .justify(JustifyContent::CENTER)
                .when(form.narrow, |el| el.pad((6., 5.)).px(12.))
        })
    })
}

pub struct Start {
    /// The folder that someone started from. Without it the dialog asks.
    pub place: Option<Place>,
    pub kind: Kind,
    /// What someone can start there instead.
    pub kinds: Vec<Kind>,
    pub folders: Choices,
    /// The title of the session. None, when the computer takes no title.
    pub name: Option<String>,
    pub agents: Choices,
    pub mark: Option<AgentMark>,
    pub program: String,
    pub arguments: String,
    /// What to know about the chosen agent.
    pub note: Option<String>,
    /// Why nothing can start there now, or what went wrong.
    pub warning: Option<String>,
    pub ready: bool,
    /// The computer was asked and has not answered yet.
    pub waits: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StartAction {
    Kind(Kind),
    Folder(Took),
    Agent(Took),
    AddAgent,
    ChooseProgram,
    Start,
    Close,
}

pub fn id() -> Id {
    Id::new("new-session")
}

/// Where the title is written.
pub fn title() -> Id {
    id().with("title")
}

/// A name that none of `taken` has: "storefront", then "storefront 2".
pub fn free_name(base: &str, taken: &[impl AsRef<str>]) -> String {
    let taken = taken.iter().map(|name| name.as_ref().to_lowercase());
    let taken: Vec<_> = taken.collect();
    let base: String = base.chars().take(75).collect();
    let mut name = base.clone();
    let mut number = 2;
    while taken.contains(&name.to_lowercase()) {
        name = format!("{base} {number}");
        number += 1;
    }
    name
}

impl Start {
    fn heading(&self) -> &'static str {
        match (self.kind, &self.place) {
            (Kind::Program, _) => "Run a program",
            (_, None) => "New session",
            (Kind::Terminal, _) => "New terminal",
            (Kind::Agent | Kind::Geni, _) => "New agent",
        }
    }

    fn verb(&self) -> &'static str {
        match self.kind {
            _ if self.waits => "Starting…",
            Kind::Terminal => "Open terminal",
            Kind::Agent | Kind::Geni => "Start agent",
            Kind::Program => "Run in a terminal",
        }
    }
}

/// `<NewSession>`
pub fn dialog(form: Fields, page: &mut Start) -> Dialog<'_, StartAction> {
    let p = form.p;
    let heading = page.heading();
    let verb = page.verb();
    let ready = page.ready && !page.waits;
    let kinds = kinds(form, page.kind, &page.kinds, StartAction::Kind);
    let mut rows = form
        .rows()
        .maybe(kinds.filter(|_| page.kind != Kind::Program));
    rows = match &page.place {
        Some(place) => rows.kid(form.place(place)),
        None => rows.kid(form.list("folder", "Project folder", &page.folders)),
    };
    if page.kind == Kind::Program {
        let input = form
            .input(
                id().with("program"),
                "Program",
                &mut page.program,
                "Its full path",
            )
            .grow();
        let choose = btn(p, Look::Soft, "Choose…").on(StartAction::ChooseProgram);
        rows = rows
            .kid(titled(p, "Program", row().kids([input, choose]), None))
            .kid(form.lines(
                id().with("arguments"),
                "Arguments (optional)",
                &mut page.arguments,
                "One on each line",
            ));
    }
    let agent = page.kind == Kind::Agent;
    let bare = page.agents.options.is_empty();
    rows = rows
        .maybe(
            page.name
                .as_mut()
                .map(|name| form.line(title(), "Title", name, "")),
        )
        .kid_if(agent && !bare, || {
            form.agent("agent", "Agent profile", &page.agents, page.mark)
        })
        .kid_if(agent && bare, || {
            row().kid(btn(p, Look::Soft, "Add an agent profile").on(StartAction::AddAgent))
        })
        .maybe(page.note.as_ref().map(|words| small(p, words)))
        .maybe(page.warning.as_ref().map(|words| warning(p, words).mb(0.)));
    Dialog {
        title: heading.to_owned(),
        width: 412.,
        body: rows,
        footer: vec![
            btn(p, Look::Plain, "Cancel").on(StartAction::Close),
            btn_of(p, Look::Primary, [text(verb), icon(Symbol::Enter, 14.)])
                .label(verb)
                .disabled(!ready)
                .on(StartAction::Start),
        ],
        close: StartAction::Close,
    }
}

/// Shows the dialog and returns what someone did in it.
pub fn show(ctx: &Context, page: &mut Start) -> Vec<StartAction> {
    let form = Fields::new(ctx);
    let entered = form.entered(ctx, title());
    let mut seen = crate::view::dialog(ctx, id(), form.narrow, dialog(form, page));
    // On a phone its keyboard would cover the other fields.
    if page.name.is_some() && !form.narrow {
        starts_in(ctx, id(), title());
    }
    let folder = page.folders.pick(seen.answer("folder"));
    let agent = page.agents.pick(seen.answer("agent"));
    seen.actions.extend(folder.map(StartAction::Folder));
    seen.actions.extend(agent.map(StartAction::Agent));
    if entered && page.ready && !page.waits {
        seen.actions.push(StartAction::Start);
    }
    seen.actions
}
