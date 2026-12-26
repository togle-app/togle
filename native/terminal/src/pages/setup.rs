//! The first steps: which agent reaches an account, and a briefing for the
//! morning. Geni shows them in its panel.
use super::{
    limits::{Limits, limits},
    route::{Fix, Route, fix_agent, note, select, warning},
};
use crate::{
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::*,
};
use egui::{Align, Id};
use taffy::prelude::{AlignItems, AlignSelf, JustifyContent};

/// What someone did in a form. The caller shows the lists of accounts and
/// agents at the keys "account" and "agent".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupAction {
    /// Takes one of the accounts, by its place.
    Account(usize),
    /// Goes back to the accounts.
    Switch,
    /// Uses the agent for a tool or leaves it out, by its place.
    Tool(usize),
    Fix(Fix),
    /// Turns the weekday briefing on or off.
    Briefing,
    /// Uses the plan as it is.
    Apply,
    /// Looks for agents that reach the account.
    Find,
    /// Keeps the request for another time.
    Later,
    /// Closes the plan without an agent.
    Skip,
    /// Plans the sample goal for two agents.
    Goal,
    /// Goes on to the tools of the inbox and the calendar.
    Connect,
    /// Goes back to the first question.
    Back,
    /// Sends what is in the first box.
    Submit,
    /// Shows which agent is chosen, or hides it.
    Settings,
    /// Shows the tools that a check may use, or hides them.
    Limits,
}

type Piece<'a> = El<'a, SetupAction>;

/// One agent for the tools of an account.
pub struct AgentPlan {
    pub mark: AgentMark,
    /// The chosen agent, as the list names it.
    pub agent: String,
    pub tools: Vec<PlanTool>,
    pub warning: Option<String>,
    /// "Connection settings" is open.
    pub settings: bool,
    /// What the agent gets in the checks of these tools. The list can take
    /// much room, so one press shows it.
    pub limits: Option<Limits>,
    pub listed: bool,
}

pub struct PlanTool {
    pub symbol: Symbol,
    pub name: String,
    pub on: bool,
    /// This plan leaves it as it is.
    pub fixed: bool,
    /// What the agent may do with it, or what is in the way.
    pub detail: String,
    /// The detail names a problem.
    pub problem: bool,
    /// The way to the tool, when something can be done about the problem.
    pub fix: Option<Route>,
}

/// A time of the day that someone can change.
pub struct TimeField<'a> {
    pub id: Id,
    pub label: String,
    pub text: &'a mut String,
    pub focused: bool,
}

/// Before the first agent has an account.
// One is built for each frame and drawn at once.
#[allow(clippy::large_enum_variant)]
pub enum LaunchPlan<'a> {
    Start(Opening<'a>),
    Connect(Connecting<'a>),
}

/// What someone would like to do first.
pub struct Opening<'a> {
    pub id: Id,
    pub draft: &'a mut String,
    pub focused: bool,
    pub hint: String,
    /// The window is at most 800 high, so the box is closer.
    pub low: bool,
}

/// The tools of one account.
pub struct Connecting<'a> {
    /// The account as the list names it.
    pub account: String,
    /// None when no agent on this computer can be used.
    pub plan: Option<AgentPlan>,
    /// The plan reads both the mail and the calendar.
    pub brief: bool,
    /// Every weekday at this time, when someone wants it.
    pub time: Option<TimeField<'a>>,
    pub problem: Option<String>,
    pub ready: bool,
    /// The computer connects the tools now.
    pub busy: bool,
}

/// An account and what reaches it.
pub struct Starter {
    pub name: String,
    pub address: String,
    pub agents: Vec<String>,
}

/// The agent for one account, in the conversation.
pub struct Assign {
    pub name: String,
    pub address: String,
    /// There are other accounts.
    pub others: bool,
    /// A briefing waits for this, so it needs the mail and the calendar.
    pub briefing: bool,
    pub plan: Option<AgentPlan>,
    pub problem: Option<String>,
    pub button: String,
    pub ready: bool,
}

/// The briefing before the day starts, in the conversation.
pub struct Routine<'a, A> {
    pub account: String,
    /// The agents that read the mail and the calendar, when one of them is
    /// read at all.
    pub agents: Option<El<'a, A>>,
    /// "Connected sources" is open.
    pub open: bool,
    pub time: TimeField<'a>,
    /// Why it can't be scheduled yet, or None when it can.
    pub missing: Option<String>,
    pub problem: Option<String>,
    pub button: String,
    pub ready: bool,
}

/// `<LaunchPlan>`: takes the place of the conversation.
pub fn launch_plan<'a>(p: &'static Palette, page: LaunchPlan<'a>) -> Piece<'a> {
    match page {
        LaunchPlan::Start(page) => opening(p, page),
        LaunchPlan::Connect(page) => connecting(p, page),
    }
}

/// The first of its two screens.
fn opening<'a>(p: &'static Palette, page: Opening<'a>) -> Piece<'a> {
    let edge = if page.focused { p.accent } else { p.border };
    let ready = !page.draft.trim().is_empty();
    // `.day-compose.welcome-compose`
    let (tall, y, below) = match page.low {
        true => (51., 5., 14.),
        false => (58., 8., 19.),
    };
    let composer = row()
        .gap(8.)
        .min_h(tall)
        .pad((y, 11.))
        .radius(15.)
        .fill(p.field)
        .border(1., edge)
        .mb(below)
        .when(page.focused, |el| el.shadow(0., 0., 0., 3., p.glow))
        .kids([
            input(p, page.id, page.draft, &page.hint, 14.).grow(),
            btn_send(p, "Submit to Geni", ready).on(SetupAction::Submit),
        ]);
    // `.launch-goal`
    let card = |symbol, title: &str, words: &str| {
        press(p)
            .wide()
            .align(AlignItems::FLEX_START)
            .justify(JustifyContent::START)
            .text_align(Align::Min)
            .gap(10.)
            .pad((12., 13.))
            .mb(12.)
            .radius(12.)
            .kids([
                icon(symbol, 17.).mt(2.),
                block()
                    .grow()
                    .kid(strong(p, title).px(14.).line(1.3))
                    .kid(small(p, words).mt(4.)),
                icon(Symbol::ArrowRight, 17.).mt(2.),
            ])
    };
    let goal = card(
        Symbol::Branch,
        "Try a two-agent goal",
        "Fix a sample checkout page and have the changes reviewed.",
    )
    .ink(p.accent)
    .fill(p.tint)
    .border(1., p.accent_line)
    .hover(|skin| {
        skin.fill(p.tint2);
    });
    let connect = card(
        Symbol::Plug,
        "Connect Inbox and Calendar",
        "Choose an account and the tools you want to use.",
    )
    .ink(p.ink)
    .fill(p.field)
    .border(1., p.line)
    .hover(|skin| {
        skin.fill(p.raised).edge(p.border);
    });
    let terminal = btn_of(
        p,
        Look::Quiet,
        [icon(Symbol::Terminal, 16.), text("Only use the terminal")],
    );
    block()
        .id("plan")
        .grow()
        .scroll()
        .pad((24., 21.))
        .kid(h2(p, "What would you like to do?"))
        .kid(quiet(
            p,
            "Ask a question or tell me what you want done. You can use the terminal right away.",
        ))
        .kid(composer)
        .kid(goal.on(SetupAction::Goal))
        .kid(connect.on(SetupAction::Connect))
        .kid(flex().kid(terminal.on(SetupAction::Skip)))
}

/// The second screen: which account and which tools.
fn connecting<'a>(p: &'static Palette, page: Connecting<'a>) -> Piece<'a> {
    let on = page.time.is_some();
    let account = labeled("Account", 0., picker(p, "Account", page.account, 13.))
        .id("accounts")
        .m((10., 0.));
    let plan = match page.plan {
        Some(plan) => agent_plan(p, plan, true),
        None => quiet(p, "Choose agents for individual tools in Settings."),
    };
    // `.plan-role`
    let brief = page.brief.then(|| {
        let role = block().pad((10., 0.)).border_t(1., p.line).kid(
            row()
                .mb(5.)
                .kids([
                    checkbox(p, on, 16., p.violet),
                    strong(p, "Weekday briefing").px(13.),
                ])
                .role(egui::WidgetType::Checkbox)
                .label("Weekday briefing")
                .selected(on)
                .on(SetupAction::Briefing),
        );
        match page.time {
            Some(time) => role.kid(time_field(p, time, 13.).m((10., 0., 10., 31.))),
            None => role.kid(small(p, "Priority email and today’s agenda.").ml(31.)),
        }
    });
    let button = match on && page.brief {
        _ if page.busy => "Connecting…",
        true => "Connect and schedule",
        false => "Connect selected tools",
    };
    col()
        .grow()
        .kid(
            block()
                .id("plan")
                .grow()
                .scroll()
                .pad((18., 21., 9., 21.))
                .kid(h2(p, "Connect Inbox and Calendar"))
                .kid(
                    quiet(
                        p,
                        "I’ll ask before sending messages or changing your calendar.",
                    )
                    .mb(13.),
                )
                .kid(account)
                .kid(plan)
                .maybe(brief)
                .maybe(page.problem.map(|words| warning(p, words))),
        )
        .kid(
            row()
                .wrap()
                .no_shrink()
                .justify(JustifyContent::SPACE_BETWEEN)
                .pad((12., 16.))
                .border_t(1., p.line)
                .kids([
                    btn(p, Look::Quiet, "Back").on(SetupAction::Back),
                    btn(p, Look::Primary, button)
                        .min_h(36.)
                        .px(12.5)
                        .disabled(!page.ready)
                        .on(SetupAction::Apply),
                ]),
        )
}

/// A paragraph of the plan.
fn quiet<'a, A>(p: &Palette, words: &str) -> El<'a, A> {
    text(words).px(13.).line(1.53).ink(p.muted).m((9., 0., 19.))
}

/// `summary`: a line that shows or hides what is below it.
fn summary<'a>(p: &'static Palette, words: &str, open: bool, action: SetupAction) -> Piece<'a> {
    press(p)
        .justify(JustifyContent::START)
        .gap(0.)
        .min_h(24.5)
        .pad((3., 0.))
        .ink(p.accent)
        .kids([
            marker(open, 12.5, 1.48),
            text(words).font(12.5, 540).line(1.48),
        ])
        .label(words)
        .selected(open)
        .on(action)
}

/// `<Field>`: a title and what someone can change below it.
fn labeled<'a, A>(title: &str, gap: f32, control: El<'a, A>) -> El<'a, A> {
    col()
        .align(AlignItems::STRETCH)
        .gap(gap)
        .kids([text(title).font(13., 580).mb(7.), control])
}

/// A list to choose from, in the sizes of a form.
fn picker<'a, A>(p: &'static Palette, label: &str, value: String, size: f32) -> El<'a, A> {
    let (tall, y, x) = if size < 14. {
        (36., 8., 10.)
    } else {
        (41., 10., 12.)
    };
    select(p, label, value)
        .id(label.to_lowercase())
        .px(size)
        .h(tall)
        .radius(9.)
        .pad((y, 22., y, x + 4.))
        .fill(p.field)
        .ink(p.body)
        .css(|css| css.min_size.width = taffy::prelude::length(0.))
}

fn time_field<'a, A>(p: &'static Palette, time: TimeField<'a>, size: f32) -> El<'a, A> {
    let (tall, y, x) = if size < 14. {
        (39.25, 8., 10.)
    } else {
        (44.72, 10., 12.)
    };
    let edge = if time.focused { p.accent } else { p.border };
    let control = row()
        .gap(0.)
        .h(tall)
        .pad((y, x))
        .radius(9.)
        .fill(p.field)
        .border(1., edge)
        .ink(p.body)
        .kids([
            input(p, time.id, time.text, "8:30 AM", size),
            icon(Symbol::Clock, 14.).mr(if size < 14. { 5. } else { 4. }),
        ]);
    labeled(&time.label, 0., control)
}

/// `<AgentPlan>`, the short form: which agent stays behind a line. `launch`
/// has the closer spaces of the first screens.
pub fn agent_plan<'a>(p: &'static Palette, plan: AgentPlan, launch: bool) -> Piece<'a> {
    plan_box(p, plan, launch, true)
}

/// `<AgentPlan>` with the agent always in view, as the dialog of one account
/// shows it.
pub fn account_plan<'a>(p: &'static Palette, plan: AgentPlan) -> Piece<'a> {
    plan_box(p, plan, false, false)
}

/// `folded` keeps the choice of the agent behind "Connection settings".
fn plan_box<'a>(p: &'static Palette, plan: AgentPlan, launch: bool, folded: bool) -> Piece<'a> {
    let size = if launch { 13. } else { 14. };
    let chosen = row().kids([
        tool_mark(p, plan.mark, 19.),
        picker(p, "Agent", plan.agent, size).grow(),
    ]);
    let open = folded && plan.settings;
    let picker = (open || !folded).then(|| {
        let field = labeled("One agent for these tools", 6., chosen);
        match folded {
            true => field.ink(p.muted).m((9., 0., 7.)),
            false => field,
        }
    });
    let settings = folded.then(|| {
        flex().kid(summary(
            p,
            "Connection settings",
            open,
            SetupAction::Settings,
        ))
    });
    let tall = if launch { 36. } else { 40. };
    let tools = plan.tools.into_iter().enumerate().map(|(index, one)| {
        let name = one.name.clone();
        let ink = if one.problem { p.warn } else { p.muted };
        let fix = one.fix.as_ref().filter(|_| one.on);
        let fix = fix.and_then(|route| fix_agent(p, route, SetupAction::Fix));
        block()
            .when(index > 0, |el| el.border_t(1., p.line))
            .kid(
                row()
                    .gap(8.)
                    .min_h(tall)
                    .px(13.)
                    .kids([
                        checkbox(p, one.on, 15., p.btn),
                        icon(one.symbol, 16.),
                        strong(p, one.name),
                        small(p, one.detail)
                            .px(11.)
                            .ink(ink)
                            .text_align(Align::Max)
                            .grow(),
                    ])
                    .role(egui::WidgetType::Checkbox)
                    .label(name)
                    .selected(one.on)
                    .disabled(one.fixed)
                    .on(SetupAction::Tool(index)),
            )
            .maybe(fix.map(|el| el.mb(8.)))
    });
    let (y, space) = match (launch, open) {
        (true, true) => (2., (7., 0., 10.)),
        (true, false) => (2., (0., 0., 10.)),
        (false, false) if folded => (6., (0., 0., 12.)),
        (false, _) => (6., (12., 0., 12.)),
    };
    block()
        .m((12., 0., 5.))
        .maybe(settings)
        .maybe(picker)
        .kid(
            block()
                .pad((y, 11.))
                .m(space)
                .fill(p.field)
                .border(1., p.line)
                .radius(10.)
                .kids(tools),
        )
        .maybe(plan.warning.map(|words| warning(p, words)))
        .maybe(plan.limits.map(|all| allowed(p, all, plan.listed)))
}

/// What the agent gets in a check, with its tools behind one press.
fn allowed<'a>(p: &'static Palette, mut all: Limits, open: bool) -> Piece<'a> {
    let more = all.held && !all.tools.is_empty();
    if !open {
        all.tools.clear();
    }
    block()
        .m((0., 0., 10.))
        .kid(limits(p, &all))
        .kid_if(more, || {
            flex()
                .m((4., 0., 0., 26.))
                .kid(summary(p, "Allowed tools", open, SetupAction::Limits))
        })
}

/// `<Suggestions>`: the accounts to choose from.
pub fn starters<'a>(p: &'static Palette, accounts: Vec<Starter>, narrow: bool) -> Piece<'a> {
    block().kids(accounts.into_iter().enumerate().map(|(index, one)| {
        let line = |words: String| small(p, words).px(12.).mt(4.);
        press(p)
            .wide()
            .justify(JustifyContent::START)
            .text_align(Align::Min)
            .px(14.)
            .min_h(72.)
            .pad((12., if narrow { 14. } else { 12. }))
            .gap(15.)
            .mb(9.)
            .radius(14.)
            .fill(p.raised)
            .border(1., p.border)
            .hover(|skin| {
                skin.fill(p.tint).edge(p.accent).ink(p.ink);
            })
            .kids([
                block()
                    .grow()
                    .kid(strong(p, one.name))
                    .kid_if(!one.address.is_empty(), || line(one.address))
                    .kid(line(one.agents.join(" · "))),
                icon(Symbol::Right, 15.),
            ])
            .on(SetupAction::Account(index))
    }))
}

/// `<Assign>`, without the card around it.
pub fn assign<'a>(p: &'static Palette, page: Assign) -> Piece<'a> {
    let plan = match page.plan {
        Some(plan) => agent_plan(p, plan, false),
        None => para("This account has no matching tools. Try another account.").m((9., 0., 13.)),
    };
    let briefing = page.briefing.then(|| {
        para("Choose both email and calendar for your briefing.")
            .px(13.5)
            .m((9., 0., 13.))
    });
    block()
        .kid(
            row()
                .min_h(if page.others { 30. } else { 0. })
                .kids([strong(p, page.name), space()])
                .kid_if(page.others, || {
                    btn(p, Look::Text, "Switch").on(SetupAction::Switch)
                }),
        )
        .kid_if(!page.address.is_empty(), || small(p, page.address))
        .maybe(briefing)
        .kid(plan)
        .maybe(page.problem.map(|words| warning(p, words)))
        .kid(
            note(
                p,
                Symbol::Shield,
                "You review every message, comment and calendar change.",
            )
            .px(12.)
            .line(1.6)
            .m((8., 0.)),
        )
        .kid(
            btn_of(
                p,
                Look::Primary,
                [text(page.button).min_w(0.), icon(Symbol::ArrowRight, 17.)],
            )
            .wide()
            .min_h(37.)
            .disabled(!page.ready)
            .on(SetupAction::Apply),
        )
        .kid(
            flex()
                .justify(JustifyContent::CENTER)
                .m((4., 0., -5.))
                .kid(btn(p, Look::Text, "Maybe later").on(SetupAction::Later)),
        )
}

/// `<RoutinePlan>`.
pub fn routine<'a, A: 'a>(
    p: &'static Palette,
    page: Routine<'a, A>,
    act: impl Fn(SetupAction) -> A,
) -> El<'a, A> {
    let el = col()
        .align(AlignItems::STRETCH)
        .gap(17.)
        .kid(h3(p, "Morning briefing"))
        .kid(
            para("Priority email and the day’s agenda in one private summary. No automatic replies or invites.")
                .px(13.5),
        )
        .kid(labeled("Account", 0., picker(p, "Account", page.account, 14.)))
        .maybe(page.agents.map(|agents| {
            let summary = summary(p, "Connected sources", page.open, SetupAction::Settings).map(&act);
            block()
                .kid(flex().kid(summary))
                .maybe(page.open.then_some(agents))
        }))
        .kid(time_field(p, page.time, 14.))
        .maybe(page.problem.map(|words| warning(p, words).m(0.)));
    match page.missing {
        Some(words) => el.kid(para(words).px(13.5)).kid(
            btn(p, Look::Soft, "Connect sources")
                .align_self(AlignSelf::STRETCH)
                .on(act(SetupAction::Find)),
        ),
        None => el.kid(
            btn(p, Look::Primary, page.button)
                .align_self(AlignSelf::STRETCH)
                .disabled(!page.ready)
                .on(act(SetupAction::Apply)),
        ),
    }
}
