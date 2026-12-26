//! Makes a Geni session, turns an agent into one, or changes one. A new one
//! is the third choice of New session. It needs at least one child, which is
//! an agent that exists or one that starts when the form is saved.
use super::agent_in;
use crate::{
    pages::{
        route::warning,
        tree::{
            form::{Choices, Fields, Took},
            start::{Kind, kinds},
        },
    },
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::*,
};
use egui::{Context, Id};
use taffy::prelude::{AlignItems, Dimension, JustifyContent, LengthPercentage, fr, length, minmax};

/// The most that a name and a goal can have.
pub const NAME: usize = 80;
pub const PURPOSE: usize = 480;

/// An agent as a dialog names it.
#[derive(Clone, PartialEq)]
pub struct Agent {
    pub mark: AgentMark,
    pub title: String,
    /// "Codex · Studio PC".
    pub detail: String,
}

pub enum Subject {
    /// A new session on a computer, in one of its folders.
    New(Setup),
    /// An agent that becomes a Geni session, and the sessions that it leaves
    /// to do so.
    Agent(Agent, Vec<String>),
    /// A Geni session, and whether it can become a regular agent again.
    Session(Agent, bool),
}

/// Where an agent starts and what runs there, folded into one line.
pub struct Setup {
    /// "Studio PC · storefront · Work · Codex".
    pub words: String,
    pub open: bool,
    pub projects: Choices,
    pub profiles: Choices,
}

/// A child that starts when the form is saved.
pub struct Draft<'a> {
    pub key: String,
    pub title: &'a mut String,
    pub setup: Setup,
    pub access: Access,
    /// The one just added, which scrolls into view.
    pub fresh: bool,
}

pub struct Editor<'a> {
    pub subject: Subject,
    /// What someone can start instead of a new Geni session.
    pub kinds: Vec<Kind>,
    pub name: &'a mut String,
    pub purpose: &'a mut String,
    /// "Work", when the computer knows its account.
    pub account: String,
    pub drafts: Vec<Draft<'a>>,
    /// There is a folder where a child can start.
    pub adds: bool,
    pub agents: Vec<Candidate>,
    /// Why it can't be saved.
    pub problem: Option<String>,
    pub ready: bool,
    /// The computer was asked and has not answered yet.
    pub waits: bool,
}

/// An agent that can be linked.
pub struct Candidate {
    pub key: String,
    pub agent: Agent,
    pub computer: String,
    pub chosen: bool,
    pub access: Access,
}

/// What Geni may do with a linked agent.
#[derive(Clone, Debug, PartialEq)]
pub enum Access {
    Message,
    Read,
    /// It can only read it now, and why.
    Closed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum EditorAction {
    /// Turns New session into a terminal or an agent.
    Kind(Kind),
    Project(usize),
    Profile(usize),
    /// Opens or closes where the session or a child starts. The empty key is
    /// the session.
    Setup(String),
    ChildProject(String, usize),
    ChildProfile(String, usize),
    ChildAccess(String, bool),
    AddChild,
    RemoveChild(String),
    /// Links an agent or takes the link away.
    Choose(String),
    /// Whether Geni may message it.
    Access(String, bool),
    Save,
    /// Asks whether it should become a regular agent again.
    Return,
    Close,
}

type Part<'a> = El<'a, EditorAction>;

pub fn id() -> Id {
    Id::new("team-editor")
}

/// Where the name is written.
pub fn name() -> Id {
    id().with("name")
}

/// Where the goal is written.
pub fn purpose() -> Id {
    id().with("purpose")
}

/// Where the name of a child is written.
pub fn child(key: &str) -> Id {
    id().with(("child", key))
}

/// The line under the heading of the child sessions.
fn hint(chosen: usize, editing: bool, problem: bool) -> &'static str {
    match () {
        () if chosen > 0 => {
            "Geni can read each selected session. You review messages before sending."
        }
        () if editing && !problem => {
            "This device can’t see the remaining children. You can add another here."
        }
        () => "Choose at least one existing session or create a child.",
    }
}

/// `<SessionEditor>`
pub fn dialog<'a>(form: Fields, tiny: bool, page: &'a mut Editor<'_>) -> Dialog<'a, EditorAction> {
    let p = form.p;
    let new = matches!(page.subject, Subject::New(_));
    let kinds = kinds(form, Kind::Geni, &page.kinds, EditorAction::Kind).filter(|_| new);
    let about = match &page.subject {
        Subject::New(at) => setup(form, "", "Geni", at, ("team-project", "team-profile")),
        Subject::Agent(agent, _) | Subject::Session(agent, _) => {
            source(form, agent, form.face()).kid(orb(25.))
        }
    };
    let becomes = match &page.subject {
        Subject::Agent(_, leaves) => {
            let mut words =
                "This agent keeps its terminal history, tabs and any linked task.".to_owned();
            if !leaves.is_empty() {
                let names = leaves.join(", ");
                words += &format!(" Converting it removes it from {names}.");
            }
            Some(small(p, words))
        }
        _ => None,
    };
    let (title, verb) = match (&page.subject, page.waits) {
        (Subject::New(_), false) => ("New Geni session", "Create Geni session"),
        (Subject::New(_), true) => ("New Geni session", "Creating…"),
        (Subject::Agent(..), false) => ("Make this a Geni session", "Make Geni session"),
        (Subject::Agent(..), true) => ("Make this a Geni session", "Saving…"),
        (Subject::Session(..), false) => ("Manage Geni session", "Save changes"),
        (Subject::Session(..), true) => ("Manage Geni session", "Saving…"),
    };
    let editing = matches!(page.subject, Subject::Session(..));
    let returns = match page.subject {
        Subject::Session(_, can) => Some(can && !page.waits),
        _ => None,
    };
    let chosen = page.agents.iter().filter(|one| one.chosen).count() + page.drafts.len();
    let words = hint(chosen, editing, page.problem.is_some());
    // The line under the heading already says that a child is missing.
    let problem = page
        .problem
        .as_ref()
        .filter(|words| *words != "Choose at least one existing session or create a child.");
    let problem = problem.map(|words| warning(p, words));
    let drafted = !page.drafts.is_empty();
    let children = children(
        form,
        tiny,
        chosen,
        words,
        page.adds,
        &page.account,
        &mut page.drafts,
        &page.agents,
    );
    let rows = form
        .rows()
        .gap(13.)
        .maybe(kinds)
        .kid(form.lines(
            purpose(),
            "What should Geni coordinate?",
            page.purpose,
            "Describe the outcome and any constraints (optional)…",
        ))
        .kid(form.line(
            name(),
            "Session name",
            page.name,
            "For example, Storefront launch",
        ))
        .kid(about)
        .maybe(becomes)
        .maybe(problem)
        .kid(children)
        .kid_if(drafted, || {
            note(
                p,
                "New children start when you save. They appear in Sessions with their own terminals.",
            )
        });
    let ready = page.ready && !page.waits;
    let buttons = [
        returns.map(|can| {
            close_up(form.narrow, btn(p, Look::Quiet, "Return to agent"))
                .disabled(!can)
                .on(EditorAction::Return)
        }),
        Some(space()),
        Some(close_up(form.narrow, btn(p, Look::Plain, "Cancel")).on(EditorAction::Close)),
        Some(
            close_up(form.narrow, btn(p, Look::Primary, verb))
                .disabled(!ready)
                .on(EditorAction::Save),
        ),
    ];
    Dialog {
        title: title.to_owned(),
        width: 548.,
        body: rows,
        footer: footer(form.narrow, tiny, buttons.into_iter().flatten()),
        close: EditorAction::Close,
    }
}

/// `<SessionSetup>`: one line that says where it starts, which opens into the
/// two choices.
fn setup<'a>(
    form: Fields,
    key: &str,
    label: &str,
    at: &Setup,
    (projects, profiles): (&'static str, &'static str),
) -> Part<'a> {
    let p = form.p;
    let arrow = if at.open {
        Symbol::Chevron
    } else {
        Symbol::Right
    };
    let line = press(p)
        .css(|css| css.justify_self = None)
        .justify(JustifyContent::FLEX_START)
        .text_align(egui::Align::Min)
        .gap(7.)
        .pad((8., 9.))
        .px(12.5)
        .line(1.5)
        .ink(p.muted)
        .border(1., p.line)
        .radius(9.)
        .hover(|skin| {
            skin.ink = Some(p.accent);
            skin.fill = p.tint;
        })
        .when(at.open, |el| el.ink(p.accent).fill(p.tint))
        .kids([
            icon(Symbol::Folder, 15.),
            text(&at.words).grow(),
            icon(arrow, 14.),
        ])
        .label(format!("Change {label} setup"))
        .selected(at.open)
        .id(("team-setup", key))
        .on(EditorAction::Setup(key.to_owned()));
    let choices = at.open.then(|| {
        let columns = if form.narrow {
            grid([minmax(length(0.), fr(1.))]).gap(10.)
        } else {
            grid([minmax(length(0.), fr(1.3)), minmax(length(0.), fr(1.))]).gap(12.)
        };
        let run = if key.is_empty() {
            "Run Geni with"
        } else {
            "Agent profile"
        };
        columns.mt(9.).kids([
            form.list_of(projects, key, "Project", &at.projects),
            form.list_of(profiles, key, run, &at.profiles),
        ])
    });
    block().kid(line).maybe(choices)
}

impl Fields {
    /// A labelled list whose answer is told apart by a key.
    pub(super) fn list_of<'a, A>(
        self,
        name: &'static str,
        key: &str,
        title: &str,
        of: &Choices,
    ) -> El<'a, A> {
        titled(
            self.p,
            title,
            self.choose(name, title, of).id((name, key)),
            None,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn children<'a>(
    form: Fields,
    tiny: bool,
    count: usize,
    words: &str,
    adds: bool,
    account: &str,
    drafts: &'a mut [Draft<'_>],
    all: &[Candidate],
) -> Part<'a> {
    let p = form.p;
    let badge = flex()
        .center()
        .min_w(20.)
        .pad((0., 5.))
        .radius(7.)
        .fill(p.tint)
        .kid(
            text(count.to_string())
                .ink(p.accent)
                .font(12., 620)
                .line(1.56),
        );
    let add = btn_with(p, Look::Soft, Symbol::Plus, "New child")
        .px(13.)
        .pad(if form.narrow { (6., 7.) } else { (6., 10.) })
        .gap(5.)
        .nowrap()
        .disabled(!adds)
        .on(EditorAction::AddChild);
    let heading = row().gap(if form.narrow { 5. } else { 8. }).kids([
        h3(p, "Child sessions"),
        badge,
        space(),
        add,
    ]);
    let existing = row().m((13., 0., 6.)).font(13., 440).ink(p.muted).kids([
        text("Existing sessions").ink(p.ink).weight(610).grow(),
        small(p, account),
    ]);
    let list = if all.is_empty() {
        let none = if account.is_empty() {
            "No eligible agents. Choose New child to start one here.".to_owned()
        } else {
            format!("No eligible {account} agents. Choose New child to start one here.")
        };
        small(p, none)
    } else {
        let last = all.len() - 1;
        let rows = all.iter().enumerate().map(|(index, one)| {
            // The corners of the list are round.
            let top = if index == 0 { 11. } else { 0. };
            let bottom = if index == last { 11. } else { 0. };
            candidate(form, tiny, one)
                .radii([top, top, bottom, bottom])
                .when(index > 0, |el| el.border_t(1., p.line))
        });
        col()
            .align(AlignItems::STRETCH)
            .radius(12.)
            .border(1., p.line)
            .kids(rows)
    };
    let drafts = drafts
        .iter_mut()
        .enumerate()
        .map(|(index, one)| draft(form, index, one));
    block()
        .pad((13., 0., 0.))
        .border_t(1., p.line)
        .kid(heading)
        .kid(
            text(words)
                .ink(p.muted)
                .font(13., 440)
                .line(1.6)
                .m((5., 0., 10.)),
        )
        .kids(drafts)
        .kid(existing)
        .kid(list)
}

/// `<ChildDraft>`
fn draft<'a>(form: Fields, index: usize, one: &'a mut Draft<'_>) -> Part<'a> {
    let (p, narrow) = (form.p, form.narrow);
    let number = index + 1;
    let access = match &one.access {
        Access::Closed(reason) => small(p, reason).nowrap(),
        access => {
            let name = format!("Access to new child {number}");
            child_rights(form, &name, *access == Access::Read).id(("team-child-access", &one.key))
        }
    };
    let remove = btn_icon(
        p,
        Look::Plain,
        Symbol::SmallX,
        14.,
        format!("Remove new child {number}"),
    )
    .min_h(26.)
    .w(26.)
    .pad(0.)
    .on(EditorAction::RemoveChild(one.key.clone()));
    let head = row()
        .gap(6.)
        .ink(p.accent)
        .font(13., 440)
        .kid_if(!narrow, || icon(Symbol::Bot, 15.))
        .kid(
            text(format!("New child {number}"))
                .ink(p.ink)
                .weight(610)
                .nowrap()
                .grow(),
        )
        .kids([access, remove]);
    let id = child(&one.key);
    let title = "Child name";
    // Its title stands closer to it than elsewhere.
    let field = col().align(AlignItems::STRETCH).kids([
        text(title).font(13., 580).mb(4.),
        form.input(id, title, one.title, "For example, Review the export"),
    ]);
    let at = setup(
        form,
        &one.key,
        &format!("child {number}"),
        &one.setup,
        ("team-child-project", "team-child-profile"),
    );
    let card = col()
        .align(AlignItems::STRETCH)
        .gap(9.)
        .pad((10., if narrow { 10. } else { 13. }, 13.))
        .border(1., p.accent_line)
        .fill(p.picked)
        .radius(12.)
        .id(("team-draft", index))
        .kids([head, field, at]);
    // The room below it that stays free when it scrolls into view.
    let around = col()
        .align(AlignItems::STRETCH)
        .mt(10.)
        .pad((0., 0., ROOM))
        .mb(-ROOM)
        .kid(card);
    match one.fresh {
        true => around.reveal(None),
        false => around,
    }
}

fn child_rights<'a>(form: Fields, name: &str, reads: bool) -> Part<'a> {
    let (p, narrow) = (form.p, form.narrow);
    let words = ACCESS[usize::from(reads)];
    select(p, name, words, if narrow { 11. } else { 12. })
        .ink(p.body)
        .fill(p.paper)
        .radius(7.)
        .pad(if narrow {
            (5., 17., 5., 9.)
        } else {
            (5., 22., 5., 10.)
        })
        .w(if narrow { 118. } else { 129. })
        .fixed()
}

/// The buttons of a wide dialog, which stand closer together on a phone.
pub(super) fn footer<'a, A>(
    narrow: bool,
    tiny: bool,
    buttons: impl IntoIterator<Item = El<'a, A>>,
) -> Vec<El<'a, A>> {
    let buttons = row().grow().justify(JustifyContent::FLEX_END).kids(buttons);
    let sides = if tiny { -5. } else { 0. };
    vec![buttons.when(narrow, |el| el.wrap().gap(6.).m((0., sides)))]
}

/// A button of such a dialog, which is smaller on a phone.
pub(super) fn close_up<'a, A>(narrow: bool, button: El<'a, A>) -> El<'a, A> {
    button.when(narrow, |el| {
        el.px(12.5).css(|css| {
            css.padding.left = LengthPercentage::length(8.);
            css.padding.right = LengthPercentage::length(8.);
        })
    })
}

/// `.co-source`: the agent that a dialog is about, with a mark of this size.
pub(super) fn source<'a, A>(form: Fields, agent: &Agent, side: f32) -> El<'a, A> {
    let p = form.p;
    row()
        .pad(12.)
        .radius(12.)
        .border(1., p.line)
        .fill(p.field)
        .kids(agent_in(p, agent, p.paper, side))
}

impl Fields {
    /// The side of the box around an agent's mark.
    pub(super) fn face(self) -> f32 {
        if self.narrow { 27. } else { 32. }
    }
}

/// `.note`: what to know, beside a shield.
pub(super) fn note<'a, A>(p: &'static Palette, words: &str) -> El<'a, A> {
    flex()
        .align(AlignItems::START)
        .gap(9.)
        .ink(p.muted)
        .font(12.5, 450)
        .line(1.5)
        .kids([icon(Symbol::Shield, 17.).mt(2.), text(words).grow()])
}

fn candidate<'a>(form: Fields, tiny: bool, one: &Candidate) -> Part<'a> {
    let (p, narrow) = (form.p, form.narrow);
    // On a phone the list of rights takes the room of the mark.
    let asks = one.chosen && !matches!(one.access, Access::Closed(_));
    let marked = !(narrow && (asks || tiny));
    let [mark, words] = agent_in(p, &one.agent, p.raised, form.face());
    let name = format!("Link {} on {}", one.agent.title, one.computer);
    let choose = row()
        .grow()
        .gap(if narrow { 7. } else { 9. })
        .pad(if narrow {
            (8., 0., 8., 9.)
        } else {
            (8., 0., 8., 13.)
        })
        .kid(checkbox(p, one.chosen, 16., p.btn).m((0., 4., 0., 0.)))
        .maybe(marked.then_some(mark))
        .kid(words)
        .role(egui::WidgetType::Checkbox)
        .selected(one.chosen)
        .label(name)
        .on(EditorAction::Choose(one.key.clone()));
    let end = match &one.access {
        Access::Closed(reason) => Some(small(p, reason).no_shrink()),
        _ if !one.chosen => None,
        access => {
            let name = format!("Access to {}", one.agent.title);
            Some(rights(form, tiny, &name, *access == Access::Read).id(("team-access", &one.key)))
        }
    };
    let fill = if one.chosen { p.picked } else { p.field };
    let el = row()
        .gap(if narrow { 4. } else { 9. })
        .pad((0., if narrow { 8. } else { 12. }, 0., 0.))
        .fill(fill)
        .when(!one.chosen, |el| el.hover(|skin| skin.fill = p.strong))
        .id(("team-candidate", &one.key))
        .kid(choose.when(tiny && asks, |el| whole(el.pad((8., 0., 5., 9.)))))
        .maybe(end);
    el.when(tiny && asks, |el| el.wrap().gap(0.).pad((0., 8., 7., 0.)))
}

/// It takes a line for itself.
fn whole<A>(el: El<'_, A>) -> El<'_, A> {
    el.css(|css| css.flex_basis = Dimension::percent(1.))
}

/// What Geni may do with it, as a small `select`.
fn rights<'a>(form: Fields, tiny: bool, name: &str, reads: bool) -> Part<'a> {
    let (p, narrow) = (form.p, form.narrow);
    let words = ACCESS[usize::from(reads)];
    select(p, name, words, if narrow { 11. } else { 12. })
        .ink(p.body)
        .fill(p.paper)
        .radius(7.)
        .pad((5., if narrow && !tiny { 17. } else { 22. }, 5., 10.))
        .w(match () {
            () if tiny => 130.,
            () if narrow => 118.,
            () => 140.,
        })
        .fixed()
        .when(tiny, |el| el.ml(36.))
}

/// The rights that someone can give.
const ACCESS: [&str; 2] = ["Read & message", "Read only"];
/// `scroll-margin` of a new child, without the 3 px that egui keeps itself.
const ROOM: f32 = 12.;

/// The project that someone took. What stands below the line counts on from
/// the projects.
fn place(projects: &Choices, answer: Option<&egui::Response>) -> Option<usize> {
    match projects.pick(answer)? {
        Took::One(index) => Some(index),
        Took::More(index) => Some(projects.options.len() + index),
    }
}

/// Shows the dialog and returns what someone did in it.
pub fn show(ctx: &Context, page: &mut Editor<'_>) -> Vec<EditorAction> {
    let form = Fields::new(ctx);
    let tiny = form.narrow && ctx.content_rect().width() <= 380.;
    let entered = form.entered(ctx, name());
    let new = matches!(page.subject, Subject::New(_));
    let mut seen = crate::view::dialog(ctx, id(), form.narrow, dialog(form, tiny, page));
    starts_in(ctx, id(), if new { purpose() } else { name() });
    cut(page.name, NAME);
    cut(page.purpose, PURPOSE);
    if let Subject::New(at) = &page.subject {
        if let Some(index) = place(&at.projects, seen.answer(("team-project", ""))) {
            seen.actions.push(EditorAction::Project(index));
        }
        if let Some(Took::One(index)) = at.profiles.pick(seen.answer(("team-profile", ""))) {
            seen.actions.push(EditorAction::Profile(index));
        }
    }
    for one in &mut page.drafts {
        cut(one.title, NAME);
        let key = one.key.as_str();
        let answer = seen.answer(("team-child-project", key));
        if let Some(index) = place(&one.setup.projects, answer) {
            seen.actions
                .push(EditorAction::ChildProject(one.key.clone(), index));
        }
        let answer = seen.answer(("team-child-profile", key));
        if let Some(Took::One(index)) = one.setup.profiles.pick(answer) {
            seen.actions
                .push(EditorAction::ChildProfile(one.key.clone(), index));
        }
        if !matches!(one.access, Access::Closed(_)) {
            let now = usize::from(one.access == Access::Read);
            let answer = seen.answer(("team-child-access", key));
            if let Some(index) = pick(answer, &ACCESS, Some(now)) {
                seen.actions
                    .push(EditorAction::ChildAccess(one.key.clone(), index == 1));
            }
        }
    }
    for one in page.agents.iter().filter(|one| one.chosen) {
        let now = usize::from(one.access == Access::Read);
        let answer = seen.answer(("team-access", &one.key));
        if let Some(index) = pick(answer, &ACCESS, Some(now)) {
            let action = EditorAction::Access(one.key.clone(), index == 0);
            seen.actions.push(action);
        }
    }
    if entered && page.ready && !page.waits {
        seen.actions.push(EditorAction::Save);
    }
    seen.actions
}

/// Takes away what is more than a field can have.
pub(super) fn cut(text: &mut String, most: usize) {
    if let Some((end, _)) = text.char_indices().nth(most) {
        text.truncate(end);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReturnAction {
    Return,
    /// Goes back to the settings of the session.
    Cancel,
    Close,
}

/// Asks before a Geni session becomes a regular agent again. `can` is false
/// when the session changed meanwhile.
pub fn ask_return(ctx: &Context, can: bool, waits: bool) -> Vec<ReturnAction> {
    let form = Fields::new(ctx);
    let p = form.p;
    let words = "The session will stop coordinating other agents. Its terminal, tabs and linked task stay in place. You can enable Geni again later.";
    let changed = (!can).then(|| {
        warning(
            p,
            "The session or its access changed. Reopen its settings to continue.",
        )
        .m((12., 0., 0.))
    });
    let page = Dialog {
        title: "Return to a regular agent?".to_owned(),
        width: 478.,
        body: block().kid(para(words)).maybe(changed),
        footer: vec![
            btn(p, Look::Plain, "Cancel").on(ReturnAction::Cancel),
            btn(
                p,
                Look::Primary,
                if waits {
                    "Saving…"
                } else {
                    "Return to agent"
                },
            )
            .disabled(!can || waits)
            .on(ReturnAction::Return),
        ],
        close: ReturnAction::Close,
    };
    crate::view::dialog(ctx, id().with("return"), form.narrow, page).actions
}
