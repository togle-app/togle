//! Goals that two agents work on: the card on Today, the dialog that reviews a
//! goal before it starts and the one that shows how far it is.
use crate::{
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::*,
};
use egui::{Color32, Context, Id};
use taffy::prelude::{AlignItems, JustifyContent, fr, length, minmax};
use togle_session::plans::Role;

pub mod choose;
pub mod of;

/// How far a plan is, which sets its color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Working,
    Waiting,
    Ready,
}

impl Tone {
    fn color(self, p: &Palette) -> Color32 {
        match self {
            Self::Working => p.accent,
            Self::Waiting => p.warn,
            Self::Ready => p.ok,
        }
    }

    fn state(self) -> State {
        match self {
            Self::Working => State::Working,
            Self::Waiting => State::Waiting,
            Self::Ready => State::Ready,
        }
    }
}

/// What a button of a plan does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalAct {
    /// Shows both steps.
    Open,
    Pause,
    Resume,
    Stop,
    /// Marks the goal done.
    Finish,
    /// Goes to the computer that does not answer.
    Reconnect,
    Close,
}

#[derive(Clone, Debug)]
pub struct Button {
    pub act: GoalAct,
    pub words: &'static str,
    pub look: Look,
    /// Before the words.
    pub symbol: Option<Symbol>,
    /// An arrow after them.
    pub arrow: bool,
    pub enabled: bool,
}

/// A plan on Today.
#[derive(Clone, Debug)]
pub struct Card {
    /// What the caller knows the plan by.
    pub key: String,
    pub tone: Tone,
    pub label: String,
    /// The computer that keeps it.
    pub computer: String,
    pub symbol: Symbol,
    pub title: String,
    pub body: String,
    pub buttons: Vec<Button>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepState {
    Queued,
    Working,
    Waiting,
    Done,
}

#[derive(Clone, Debug)]
pub struct Step {
    pub role: Role,
    pub title: String,
    pub detail: String,
    pub state: StepState,
    /// Its task can be opened.
    pub opens: bool,
}

/// Both steps of a plan.
#[derive(Clone, Debug)]
pub struct Progress {
    pub label: String,
    pub title: String,
    pub summary: String,
    pub steps: Vec<Step>,
    pub buttons: Vec<Button>,
}

fn action<'a, A>(p: &'static Palette, button: &'a Button, narrow: bool) -> El<'a, A> {
    let el = match button.symbol {
        Some(symbol) => btn_with(p, button.look, symbol, button.words),
        None => btn(p, button.look, button.words),
    };
    el.kid_if(
        button.arrow && !(narrow && button.look == Look::Text),
        || icon(Symbol::ArrowRight, 14.),
    )
    .when(button.look == Look::Text, |el| el.ink(p.body))
    .disabled(!button.enabled)
}

/// `width` is the one of the whole page, and `short` a window with little
/// height on a desktop.
pub fn card<'a>(p: &'static Palette, card: &'a Card, width: f32, short: bool) -> El<'a, GoalAct> {
    let narrow = width <= 545.;
    let tone = card.tone.color(p);
    let (edge, from, to, degrees) = match card.tone {
        Tone::Working => (
            p.accent_line,
            mix(p.tint, p.paper, 0.72),
            mix(p.raised, p.paper, 0.67),
            103.,
        ),
        Tone::Waiting => (
            mix(p.warn, p.line, 0.32),
            mix(p.warn_bg, p.paper, 0.52),
            p.paper,
            110.,
        ),
        Tone::Ready => (
            mix(p.ok, p.line, 0.32),
            mix(p.ok_bg, p.paper, 0.48),
            p.paper,
            110.,
        ),
    };
    let (top, sides, bottom) = if narrow {
        (13., 14., 14.)
    } else if short {
        (12., 21., 14.)
    } else if width <= 990. {
        (15., 16., 16.)
    } else {
        (17., 21., 19.)
    };
    let sides = if width <= 365. { 12. } else { sides };
    let radius = if narrow { 13. } else { 15. };
    let label = if narrow { 11.5 } else { 12. };
    let head = row()
        .gap(if width <= 365. { 4. } else { 7. })
        .min_h(23.)
        .kids([
            // The marks of work and of a result are a pixel larger than others.
            state_mark_in(
                p,
                card.tone.state(),
                if card.tone == Tone::Waiting { 16. } else { 17. },
                0.,
                tone,
            ),
            text(&card.label).font(label, 610).spacing(0.08).ink(tone),
            space(),
            row()
                .gap(6.)
                // It sits a little higher than the words on the left.
                .mb(4.5)
                .font(label, 480)
                .ink(p.muted)
                .kids([icon(card.symbol, 15.), text(&card.computer)]),
        ]);
    let (size, over, under) = if narrow {
        (18., 7., 4.)
    } else if short {
        (21., 5., 4.)
    } else {
        (21., 9., 5.)
    };
    let title = press(p)
        .justify(JustifyContent::FLEX_START)
        .text_align(egui::Align::Min)
        .m((over, 0., under))
        .max_w_part(1.)
        .face(Face::Head)
        .font(size, 650)
        .line(1.24)
        .spacing(-0.45)
        .ink(p.ink)
        .words(Wrap::Lines(2))
        .hover(move |skin| {
            skin.ink(tone);
        })
        .kid(text(&card.title).words(Wrap::Lines(2)))
        .id(("goal-title", card.key.as_str()))
        .on(GoalAct::Open);
    let words = para(&card.body)
        .px(if width <= 990. { 13. } else { 13.5 })
        .line(if narrow { 1.45 } else { 1.55 })
        .words(Wrap::Pretty)
        .ink(p.body)
        .when(width > 860., |el| el.max_w(575.));
    let buttons = card.buttons.iter().map(|button| {
        let el = action(p, button, narrow)
            .min_h(if narrow { 37. } else { 33. })
            .px(if narrow { 12. } else { 12.5 });
        let el = el.when(narrow, |el| el.pad((7., 8.)).gap(4.));
        el.on(button.act)
    });
    let actions = row().wrap().gap(if narrow { 3. } else { 7. }).kids(buttons);
    let gaps = if narrow { (4., 8.) } else { (10., 10.) };
    block()
        .mb(if narrow || short { 9. } else { 15. })
        .pad((top, sides, bottom))
        .radius(radius)
        .border(1., edge)
        .wash(Wash::Linear { degrees, from, to })
        .clip()
        // The glow at its top, from the right.
        .kid(
            block()
                .at(Some(0.), Some(0.), Some(0.), Some(0.))
                .radius(radius)
                .wash(Wash::Radial {
                    center: [0.99, -0.3],
                    radius: [0.84, 1.1],
                    from: veil(tone, 20),
                    to: Color32::TRANSPARENT,
                }),
        )
        .kid(head)
        .kid(title)
        .kid(words)
        .kid(
            row()
                .wrap()
                .justify(JustifyContent::SPACE_BETWEEN)
                .gaps(gaps.0, gaps.1)
                .mt(if narrow {
                    11.
                } else if short {
                    12.
                } else {
                    16.
                })
                .kid(actions),
        )
}

/// What someone did in the dialog that shows both steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgressAction {
    Close,
    /// Opens the task of a step.
    Step(Role),
    Goal(GoalAct),
}

fn step<'a>(p: &'static Palette, step: &'a Step, last: bool) -> El<'a, ProgressAction> {
    let (fill, ink) = match step.state {
        StepState::Queued => (p.strong, p.muted),
        StepState::Working => (p.tint, p.accent),
        StepState::Waiting => (p.warn_bg, p.warn),
        StepState::Done => (p.ok_bg, p.ok),
    };
    let mark = match step.state {
        StepState::Done => icon(Symbol::Check, 17.),
        StepState::Working => state_mark_in(p, State::Working, 17., 0., ink),
        _ => icon(Symbol::Terminal, 17.),
    };
    let circle = flex()
        .center()
        .square(31.)
        .fixed()
        .radius(15.5)
        .mt(10.)
        .fill(fill)
        .ink(ink)
        .kid(mark);
    // The line to the next step runs below the circle.
    let line = (!last).then(|| {
        block()
            .at(Some(35.), None, Some(-14.), Some(15.))
            .w(1.)
            .fill(p.border)
    });
    let words = block().grow().min_w(0.).kids([
        strong(p, &step.title).font(14., 570),
        small(p, &step.detail).mt(4.).line(1.5),
    ]);
    let body = press(p)
        .justify(JustifyContent::FLEX_START)
        .text_align(egui::Align::Min)
        .grow()
        .min_w(0.)
        .gap(10.)
        .pad((9., 7., 12.))
        .kid(words)
        .kid_if(step.opens, || icon(Symbol::ArrowNe, 15.).ink(p.accent))
        .label(format!("{} {}", step.title, step.detail))
        .id(("goal-step", step.role.title()))
        .when(step.opens, |el| el.on(ProgressAction::Step(step.role)));
    row()
        .align(AlignItems::STRETCH)
        .gap(10.)
        .maybe(line)
        .kids([block().kid(circle), body])
}

/// Shows both steps of a plan and what a person can do with it.
pub fn progress(ctx: &Context, narrow: bool, progress: &Progress) -> Seen<ProgressAction> {
    let p = crate::theme::palette(&ctx.style().visuals);
    let last = progress.steps.len().saturating_sub(1);
    let steps = progress
        .steps
        .iter()
        .enumerate()
        .map(|(at, one)| step(p, one, at == last));
    let body = block().kids([
        row().gap(9.).kids([
            orb(23.),
            text(&progress.label)
                .font(12., 610)
                .spacing(0.08)
                .ink(p.accent),
        ]),
        h3(p, &progress.title).px(18.).m((10., 0., 7.)),
        para(&progress.summary).px(13.5).ink(p.body),
        block().mt(16.).kids(steps),
    ]);
    let footer = footer_of(
        narrow,
        progress
            .buttons
            .iter()
            .map(|button| {
                action(p, button, narrow)
                    .id(("goal-button", button.words))
                    .on(ProgressAction::Goal(button.act))
            })
            .collect(),
    );
    let shown = Dialog {
        title: "Goal progress".to_owned(),
        width: 550.,
        body,
        footer,
        close: ProgressAction::Close,
    };
    dialog(ctx, Id::new("goal-progress"), narrow, shown)
}

/// The buttons below a dialog of a goal. A phone gives them more room.
fn footer_of<'a, A>(narrow: bool, buttons: Vec<El<'a, A>>) -> Vec<El<'a, A>> {
    if !narrow {
        return buttons;
    }
    let larger = buttons.into_iter().map(|button| button.min_h(39.).px(13.));
    vec![row().gap(6.).kids(larger)]
}

/// What a plan that nobody can see any more says.
pub fn unavailable(ctx: &Context, narrow: bool, title: &str, words: &str) -> Seen<ProgressAction> {
    let shown = Dialog {
        title: title.to_owned(),
        width: 550.,
        body: block().kid(para(words).alert()),
        footer: Vec::new(),
        close: ProgressAction::Close,
    };
    dialog(ctx, Id::new("goal-unavailable"), narrow, shown)
}

/// An agent that can take a step.
#[derive(Clone)]
pub struct Choice {
    /// "Claude Code", or with its account when there are several of one.
    pub name: String,
    pub mark: Option<AgentMark>,
}

/// A goal that someone reviews before it starts.
pub struct Planner<'a> {
    pub goal: &'a mut String,
    /// The folder of the project as someone types it.
    pub folder: &'a mut String,
    /// Its name, for the line that says where the work happens.
    pub project: String,
    pub computers: Vec<String>,
    pub computer: usize,
    pub agents: Vec<Choice>,
    pub implement: Option<usize>,
    pub review: Option<usize>,
    /// Someone named the agents, so the dialog says who does what.
    pub named: bool,
    /// The words for each agent, as they are sent.
    pub words: [&'a mut String; 2],
    pub edited: bool,
    /// The part with the choices is open.
    pub more: bool,
    /// And the words for the agents.
    pub instructions: bool,
    /// Why it can't start.
    pub problem: Option<String>,
    /// It is on its way to the computer.
    pub starting: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlannerAction {
    Start,
    Close,
    More,
    Instructions,
    Computer(usize),
    Implement(usize),
    Review(usize),
    Restore,
}

/// The field that has the cursor when the dialog opens.
pub fn goal_field() -> Id {
    Id::new("goal-words")
}

/// A field with its title, in text of this size.
fn labelled<'a, A>(title: &str, size: f32, control: El<'a, A>) -> El<'a, A> {
    col()
        .align(AlignItems::STRETCH)
        .grow()
        .min_w(0.)
        .kids([text(title).font(size, 580).mb(7.), control])
}

/// The role of a step, with the agent that takes it.
fn role<'a, A>(
    p: &'static Palette,
    title: &str,
    key: &str,
    agents: &[Choice],
    chosen: Option<usize>,
    size: f32,
    narrow: bool,
) -> El<'a, A> {
    let current = chosen.and_then(|at| agents.get(at));
    let value = current.map_or("Choose a profile", |one| one.name.as_str());
    let mark = current.and_then(|one| one.mark);
    let (end, words) = if narrow { (23., 35.) } else { (28., 42.) };
    let el = select(p, title, value, size)
        .weight(580)
        .pad((10., end, 10., words))
        .id(key);
    let mark = mark.map(|mark| {
        let (top, left, side) = if narrow {
            (11.5, 8., 16.)
        } else {
            (11., 11., 18.)
        };
        block()
            .at(Some(top), None, None, Some(left))
            .kid(tool_mark(p, mark, side))
    });
    // A phone shows the title of a field a little smaller.
    let label = if narrow { 12.5 } else { 13. };
    labelled(title, label, block().kid(el).maybe(mark))
}

/// The field for a line or for several.
fn boxed<'a, A>(p: &'static Palette, id: Id, focused: Option<Id>, inside: El<'a, A>) -> El<'a, A> {
    field(p, focused == Some(id)).kid(inside)
}

/// Two columns of the same width, or one.
fn columns<'a, A>(single: bool) -> El<'a, A> {
    let part = || minmax(length(0.), fr(1.));
    if single {
        grid([part()])
    } else {
        grid([part(), part()])
    }
}

/// A text of several lines that grows with them, up to the height of a few.
fn lines_of<'a, A>(
    p: &'static Palette,
    id: Id,
    name: &str,
    hint: &str,
    size: f32,
    line: f32,
    value: &'a mut String,
) -> El<'a, A> {
    let field = Message {
        id,
        name,
        hint,
        size,
        line,
        pad: 0.,
        tallest: 128.,
    };
    message_in(p, p.body, field, value)
}

/// Shows the dialog that reviews a goal.
pub fn planner<'a>(ctx: &Context, narrow: bool, page: Planner<'a>) -> Seen<PlannerAction> {
    let p = crate::theme::palette(&ctx.style().visuals);
    let focused = ctx.memory(|memory| memory.focused());
    // What someone picks, the titles of fields, and the room between fields.
    let (size, title, gap) = match narrow {
        true => (12.5, 12.5, 13.),
        false => (13., 13., 12.),
    };
    let Planner {
        goal,
        folder,
        project,
        computers,
        computer,
        agents,
        implement,
        review,
        named,
        words,
        edited,
        more,
        instructions,
        problem,
        starting,
    } = page;
    let [implement_words, review_words] = words;
    let name = |at: Option<usize>| {
        at.and_then(|at| agents.get(at))
            .map_or("Agent", |one| one.name.as_str())
            .to_owned()
    };
    let (writer, reviewer) = (name(implement), name(review));
    let project = if project.trim().is_empty() {
        "Choose a project".to_owned()
    } else {
        project
    };
    let computer_name = computers.get(computer).cloned().unwrap_or_default();
    let titled_goal = !goal.trim().is_empty();
    let goal_words = lines_of(
        p,
        goal_field(),
        "What should Geni do?",
        "For example, fix the checkout layout and review the changes.",
        14.,
        1.48,
        goal,
    );
    let scope = block().px(13.).ink(p.muted).kid(
        row().align(AlignItems::FLEX_START).gap(7.).kids([
            icon(Symbol::Folder, 17.).mt(1.),
            rich([
                span(project).weight(610).ink(p.ink),
                span(format!(" · {computer_name}")),
            ])
            .grow()
            .min_w(0.),
        ]),
    );
    let both = named.then(|| {
        row()
            .align(AlignItems::FLEX_START)
            .gap(7.)
            .px(13.)
            .ink(p.muted)
            .mt(-7.)
            .kids([
                icon(Symbol::Branch, 17.).mt(1.),
                text(format!("{writer} implements · {reviewer} reviews"))
                    .grow()
                    .min_w(0.),
            ])
    });
    let agreement = flex()
        .gap(10.)
        .pad(if narrow { 11. } else { 14. })
        .fill(p.field)
        .border(1., p.line)
        .radius(11.)
        .px(13.)
        .kids([
            icon(Symbol::Shield, 18.).ink(p.ok).mt(2.).fixed(),
            block().grow().min_w(0.).kids([
                strong(p, "Geni will coordinate the work and review"),
                para("You’ll see the change and an independent review before you mark the goal done.")
                    .mt(6.),
            ]),
        ]);
    let summary = press(p)
        .justify(JustifyContent::FLEX_START)
        .gap(0.)
        .pad((4., 0.))
        .px(13.)
        .line(1.56)
        .weight(550)
        .ink(p.accent)
        .kids([
            marker(more, 13., 1.56),
            text(if edited {
                "Customize plan · Instructions edited"
            } else {
                "Customize plan"
            }),
        ])
        .id("goal-more")
        .on(PlannerAction::More);
    // A very narrow window has one column.
    let single = narrow && ctx.content_rect().width() < 372.;
    let computer_select = labelled(
        "Computer",
        title,
        select(p, "Computer", computer_name.clone(), size)
            .when(narrow, |el| el.pad((10., 23., 10., 11.)))
            .id("goal-computer"),
    );
    let folder_field = labelled(
        "Project folder",
        title,
        boxed(
            p,
            Id::new("goal-folder"),
            focused,
            input_in(
                p,
                p.body,
                Id::new("goal-folder"),
                "Project folder",
                folder,
                "Path of the project",
                if narrow { 13. } else { 14. },
            ),
        )
        .when(narrow, |el| el.pad((10., 7.))),
    );
    let label_size = title;
    let lines = |title: String, id: Id, value: &'a mut String| {
        let words = lines_of(p, id, &title, "", 13., 1.55, value);
        labelled(
            &title,
            label_size,
            boxed(p, id, focused, words)
                .align(AlignItems::START)
                .min_h(66.),
        )
    };
    let instruction_part = block().kid(
        press(p)
            .justify(JustifyContent::FLEX_START)
            .gap(7.)
            .pad((3., 0.))
            .min_h(24.8)
            .px(12.5)
            .ink(p.accent)
            .kids([
                icon(
                    if instructions {
                        Symbol::Chevron
                    } else {
                        Symbol::Right
                    },
                    14.,
                ),
                text(if edited {
                    "Agent instructions · Edited"
                } else {
                    "Agent instructions"
                }),
            ])
            .id("goal-instructions")
            .on(PlannerAction::Instructions),
    );
    let instruction_part = instruction_part.maybe(instructions.then(|| {
        col().align(AlignItems::STRETCH).gap(gap).mt(9.).kids([
            lines(
                format!("Implementation · {writer}"),
                Id::new("goal-implement-words"),
                implement_words,
            ),
            lines(
                format!("Review · {reviewer}"),
                Id::new("goal-review-words"),
                review_words,
            ),
            btn(p, Look::Text, "Restore suggested text")
                .disabled(!edited)
                .on(PlannerAction::Restore),
        ])
    }));
    let open_part = more.then(|| {
        col().align(AlignItems::STRETCH).gap(gap).mt(12.).kids([
            computer_select,
            folder_field,
            columns(single).gap(if narrow { 9. } else { 14. }).kids([
                role(
                    p,
                    "1 · Implement",
                    "goal-implement",
                    &agents,
                    implement,
                    size,
                    narrow,
                ),
                role(
                    p,
                    "2 · Review",
                    "goal-review",
                    &agents,
                    review,
                    size,
                    narrow,
                ),
            ]),
            instruction_part,
        ])
    });
    let customize = block()
        .border_t(1., p.line)
        .pad((11., 0., 0.))
        .kid(summary)
        .maybe(open_part);
    let warning = problem.as_deref().filter(|_| titled_goal).map(|words| {
        block()
            .pad(12.)
            .radius(9.)
            .fill(p.warn_bg)
            .ink(p.warn)
            .px(13.)
            .alert()
            .kid(para(words))
    });
    let body = col()
        .align(AlignItems::STRETCH)
        .gap(13.)
        .kids([
            labelled(
                "What should Geni do?",
                title,
                boxed(p, goal_field(), focused, goal_words)
                    .align(AlignItems::START)
                    .min_h(66.),
            ),
            scope,
        ])
        .maybe(both)
        .kids([agreement, customize])
        .maybe(warning);
    let footer = footer_of(
        narrow,
        vec![
            btn(p, Look::Plain, "Cancel").on(PlannerAction::Close),
            btn(p, Look::Primary, "Start plan")
                .kid(icon(Symbol::ArrowRight, 15.))
                .disabled(problem.is_some() || starting)
                .id("goal-start")
                .on(PlannerAction::Start),
        ],
    );
    let shown = Dialog {
        title: "Review goal".to_owned(),
        width: 550.,
        body,
        footer,
        close: PlannerAction::Close,
    };
    let form = Form {
        pad: None,
        start: Some(goal_field()),
        ..Form::default()
    };
    let id = Id::new("goal-planner");
    let mut seen = dialog_as(ctx, id, narrow, shown, form);
    let picked = |key: &str, options: &[String], chosen: Option<usize>| {
        pick(seen.answer(key), options, chosen)
    };
    let names: Vec<String> = agents.iter().map(|one| one.name.clone()).collect();
    let found = [
        picked("goal-computer", &computers, Some(computer)).map(PlannerAction::Computer),
        picked("goal-implement", &names, implement).map(PlannerAction::Implement),
        picked("goal-review", &names, review).map(PlannerAction::Review),
    ];
    seen.actions.extend(found.into_iter().flatten());
    seen
}
