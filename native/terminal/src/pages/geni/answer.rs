//! What an answer is made of: words, results that open something, reviews
//! that wait for a yes, and forms.
use super::{GeniAction, Piece, line};
use crate::{
    pages::route::{Route, agent_tag, warning},
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::*,
};
use egui::{Align, Color32, Id};
use taffy::prelude::{AlignItems, JustifyContent};

/// A part of an answer. They stand below each other. The ones that are as
/// narrow as their words share a line while they fit.
pub enum Part<'a, A> {
    Title(String),
    /// A paragraph.
    Words(Vec<Span>),
    /// What a model wrote, with its lists and headings. The key tells it
    /// from the other answers.
    Prose(Id, String),
    /// A quiet line.
    Small(String),
    /// Text that someone can use as it is, such as a reply.
    Quote(String),
    Warning(String),
    /// Something is set up.
    Ready(String),
    /// What Geni does now.
    Working {
        words: String,
        phase: f32,
    },
    /// The agents that reach each account.
    Agents(Vec<Account<A>>),
    /// `.area-inputs`: each account and the tools that are read for it.
    Inputs(Vec<(String, String)>),
    Review(Review<A>),
    /// A form that takes most of the panel.
    Form(Piece<'a, A>),
    /// Anything else that takes the whole width.
    Own(Piece<'a, A>),
    /// A few words that stand out in a line of their own.
    Strong(String),
    /// A computer.
    Host(Symbol, String),
    /// An address in the color of its account.
    Address(Color32, String),
    /// The agent that brought the answer.
    Via(Route, A),
    Row(Row<A>),
    Step(Step<A>),
    Button(Button<A>),
    /// Buttons beside each other.
    Buttons(Vec<Button<A>>),
}

/// Words without any other look.
pub fn plain<'a, A>(words: impl Into<String>) -> Part<'a, A> {
    Part::Words(vec![span(words)])
}

/// `.g-result`: something that a press opens.
pub struct Row<A> {
    pub mark: Mark,
    pub title: String,
    /// The title is brighter than other text.
    pub strong: bool,
    pub detail: String,
    pub end: End,
    pub press: A,
}

#[derive(Clone)]
pub enum Mark {
    /// What an agent or a task does, and where its spinner starts.
    State(State, f32),
    /// The letters of a person and their color.
    Face(String, Color32),
    /// The smaller face in a list to choose from.
    Choice(String, Color32),
    Time(String),
    Icon(Symbol),
    Tool(AgentMark),
}

pub enum End {
    /// An arrow of this size.
    Arrow(f32),
    Words(String),
}

/// `.subaction`: something else to do from here.
pub struct Step<A> {
    pub words: String,
    pub symbol: Symbol,
    pub size: f32,
    pub press: A,
}

pub struct Button<A> {
    pub look: Look,
    /// Before its words.
    pub lead: Option<Symbol>,
    pub words: String,
    /// Behind its words, in this size.
    pub tail: Option<(Symbol, f32)>,
    pub enabled: bool,
    pub press: A,
}

impl<A> Button<A> {
    pub fn new(look: Look, words: impl Into<String>, press: A) -> Self {
        Self {
            look,
            lead: None,
            words: words.into(),
            tail: None,
            enabled: true,
            press,
        }
    }

    pub fn lead(mut self, symbol: Symbol) -> Self {
        self.lead = Some(symbol);
        self
    }

    pub fn tail(mut self, symbol: Symbol, size: f32) -> Self {
        self.tail = Some((symbol, size));
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// An account and the agents that use its tools.
pub struct Account<A> {
    pub name: String,
    pub agents: Vec<Service<A>>,
    /// Tools that no agent reaches now.
    pub problems: Vec<Problem<A>>,
}

pub struct Service<A> {
    pub mark: AgentMark,
    /// The agent and its computer.
    pub name: String,
    /// What it reaches.
    pub tools: String,
    pub press: A,
}

pub struct Problem<A> {
    pub symbol: Symbol,
    pub words: String,
    pub press: A,
}

/// Something that Geni does only after a yes.
pub struct Review<A> {
    pub title: String,
    /// They stand in one line, with dots between them.
    pub facts: Vec<String>,
    /// One of these is chosen.
    pub choices: Vec<Choice<A>>,
    pub buttons: Vec<Button<A>>,
}

pub struct Choice<A> {
    pub words: String,
    pub on: bool,
    pub press: A,
}

impl<A> Part<'_, A> {
    /// Whether it shares a line with the parts beside it.
    fn inline(&self) -> bool {
        matches!(
            self,
            Self::Strong(_)
                | Self::Host(..)
                | Self::Address(..)
                | Self::Via(..)
                | Self::Row(_)
                | Self::Step(_)
                | Self::Button(_)
        )
    }

    fn is_button(&self) -> bool {
        matches!(
            self,
            Self::Via(..) | Self::Row(_) | Self::Step(_) | Self::Button(_)
        )
    }
}

/// The parts of an answer as boxes of the design.
pub(super) fn answer<'a, A: 'a>(p: &'static Palette, parts: Vec<Part<'a, A>>) -> Vec<Piece<'a, A>> {
    let last = parts.iter().rposition(Part::is_button);
    let mut boxes = Vec::new();
    let mut run: Vec<Piece<'a, A>> = Vec::new();
    for (index, part) in parts.into_iter().enumerate() {
        if part.inline() {
            run.push(inline_part(p, part, Some(index) == last));
            // An empty word keeps every line as tall as the text around it.
            run.push(text(""));
            continue;
        }
        if !run.is_empty() {
            boxes.push(line().kids(std::mem::take(&mut run)));
        }
        boxes.push(block_part(p, part));
    }
    if !run.is_empty() {
        boxes.push(line().kids(run));
    }
    boxes
}

/// What a model wrote, with its lists and headings.
pub(in crate::pages) fn written<'a, A>(key: Id, words: String) -> El<'a, A> {
    flow(key, move |ui| crate::ui::assistant::answer(ui, &words))
}

/// `.g-quote`.
pub(in crate::pages) fn quoted<'a, A>(p: &'static Palette, words: String) -> El<'a, A> {
    text(words).border_l(2., p.accent_line).pad((5., 12.))
}

/// The line that moves while an answer is on its way.
pub(in crate::pages) fn at_work<'a, A>(
    p: &'static Palette,
    words: String,
    phase: f32,
) -> El<'a, A> {
    row()
        .gap(7.)
        .m((9., 0., 13.))
        .font(12.5, 525)
        .ink(p.accent)
        .kids([state_mark(p, State::Working, 17., phase), text(words)])
}

fn block_part<'a, A: 'a>(p: &'static Palette, part: Part<'a, A>) -> Piece<'a, A> {
    match part {
        Part::Title(words) => h3(p, words).m((9., 0.)),
        Part::Words(spans) => rich(spans).px(13.5).line(1.6).m((9., 0., 13.)),
        Part::Prose(key, words) => written(key, words).m((9., 0., 13.)),
        Part::Small(words) => small(p, words),
        Part::Inputs(rows) => col()
            .align(AlignItems::STRETCH)
            .gap(7.)
            .kids(rows.into_iter().map(|(account, tools)| {
                rich(vec![
                    span(account).weight(590).ink(p.body),
                    span(format!(" · {tools}")),
                ])
                .px(12.)
                .line(1.45)
                .weight(440)
                .ink(p.muted)
            })),
        Part::Quote(words) => quoted(p, words).m((15., 0.)),
        Part::Warning(words) => warning(p, words),
        Part::Ready(words) => flex()
            .align(AlignItems::CENTER)
            .gap(7.)
            .m((10., 0.))
            .ink(p.ok)
            .kids([icon(Symbol::CheckCircle, 15.), text(words)]),
        Part::Working { words, phase } => at_work(p, words, phase),
        Part::Agents(accounts) => agent_groups(p, accounts),
        Part::Review(one) => card(p, one),
        Part::Form(el) => col()
            .pad((12., 14.))
            .fill(p.paper)
            .border(1., p.line)
            .radius(13.)
            .kid(el),
        Part::Own(el) => el,
        Part::Buttons(all) => {
            let all = all.into_iter().map(|one| button(p, one));
            row().wrap().gap(9.).kids(all)
        }
        _ => nothing(),
    }
}

fn inline_part<'a, A: 'a>(p: &'static Palette, part: Part<'a, A>, last: bool) -> Piece<'a, A> {
    match part {
        Part::Strong(words) => strong(p, words),
        Part::Host(symbol, name) => inline().kids([icon(symbol, 15.), text(name)]),
        Part::Address(color, words) => badge(p, color, words),
        Part::Via(route, press) => agent_tag(p, &route, false).on(GeniAction::Do(press)),
        Part::Row(one) => result(p, one).mb(if last { 13. } else { 8. }),
        Part::Step(one) => step(p, one),
        Part::Button(one) => button(p, one),
        _ => nothing(),
    }
}

/// Any [`Button`], with the size that it has in an answer.
pub fn button<'a, A>(p: &'static Palette, one: Button<A>) -> Piece<'a, A> {
    let lead = one.lead.map(|symbol| icon(symbol, 16.));
    let tail = one.tail.map(|(symbol, size)| icon(symbol, size));
    let kids = lead.into_iter().chain([text(one.words)]).chain(tail);
    btn_of(p, one.look, kids)
        .disabled(!one.enabled)
        .on(GeniAction::Do(one.press))
}

/// How many of the sessions that fit an answer lists.
const MATCHES: usize = 24;

/// The answer to a request for updates: the sessions that fit it.
pub fn updates<'a, A>(rows: impl ExactSizeIterator<Item = Row<A>>) -> Vec<Part<'a, A>> {
    let count = rows.len();
    let words = match count {
        0 => "No matching sessions. Try a project, agent or computer name.".to_owned(),
        1 => "1 matching session".to_owned(),
        count => format!("{count} matching sessions"),
    };
    let mut parts = vec![plain(words)];
    parts.extend(rows.take(MATCHES).map(Part::Row));
    if count > MATCHES {
        let words = format!("These are {MATCHES} of them. Add a word to find the others.");
        parts.push(Part::Small(words));
    }
    parts
}

/// `.g-result`.
pub(super) fn result<'a, A>(p: &'static Palette, one: Row<A>) -> Piece<'a, A> {
    let mark = match one.mark {
        Mark::State(state, phase) => state_mark_in(p, state, 17., phase, p.muted),
        Mark::Face(letters, tone) => avatar(letters, tone, 29.),
        Mark::Choice(letters, tone) => avatar(letters, tone, 26.),
        Mark::Time(words) => text(words).min_w(60.).no_shrink().px(12.).ink(p.accent),
        Mark::Icon(symbol) => icon(symbol, 17.).ink(p.muted),
        Mark::Tool(mark) => tool_mark(p, mark, 17.),
    };
    let title = text(one.title).when(one.strong, |el| el.weight(610).ink(p.ink));
    let end = match one.end {
        End::Arrow(size) => icon(Symbol::Right, size).ink(p.muted),
        End::Words(words) => text(words).no_shrink(),
    };
    press(p)
        .wide()
        .justify(JustifyContent::START)
        .text_align(Align::Min)
        .px(13.)
        .pad((11., 12.))
        .gap(10.)
        .radius(10.)
        .fill(p.paper)
        .border(1., p.line)
        .hover(|skin| {
            skin.fill(p.raised).edge(p.border).ink(p.ink);
        })
        .kids([
            mark,
            block()
                .grow()
                .kid(title)
                .kid_if(!one.detail.is_empty(), || small(p, one.detail).mt(3.)),
            end,
        ])
        .on(GeniAction::Do(one.press))
}

fn step<'a, A>(p: &'static Palette, one: Step<A>) -> Piece<'a, A> {
    press(p)
        .wide()
        .justify(JustifyContent::SPACE_BETWEEN)
        .text_align(Align::Min)
        .px(13.)
        .pad((11., 6.))
        .gap(10.)
        .mb(8.)
        .radius(10.)
        .ink(p.accent)
        .border(1., Color32::TRANSPARENT)
        .kids([text(one.words).min_w(0.), icon(one.symbol, one.size)])
        .on(GeniAction::Do(one.press))
}

/// `.geni-routes`: the agents that reach each account.
pub fn agent_groups<'a, A>(p: &'static Palette, accounts: Vec<Account<A>>) -> Piece<'a, A> {
    let lit = |skin: &mut Skin| {
        skin.fill(p.tint).ink(p.accent);
    };
    block().px(12.).kids(accounts.into_iter().map(|account| {
        let agents = account.agents.into_iter().map(|one| {
            press(p)
                .wide()
                .text_align(Align::Min)
                .px(13.)
                .weight(510)
                .pad((11., 8.))
                .gap(10.)
                .m((4., 0.))
                .ink(p.muted)
                .hover(lit)
                .kids([
                    tool_mark(p, one.mark, 18.),
                    block()
                        .grow()
                        .kids([strong(p, one.name), small(p, one.tools).mt(4.)]),
                    icon(Symbol::Right, 14.),
                ])
                .on(GeniAction::Do(one.press))
        });
        let problems = account.problems.into_iter().map(|one| {
            press(p)
                .wide()
                .px(12.)
                .weight(510)
                .pad((7., 6.))
                .gap(6.)
                .ink(p.muted)
                .hover(lit)
                .kids([
                    icon(one.symbol, 14.),
                    text(one.words).min_w(0.),
                    icon(Symbol::Right, 13.),
                ])
                .on(GeniAction::Do(one.press))
        });
        block()
            .m((11., 0.))
            .pad((9., 7.))
            .radius(10.)
            .fill(p.paper)
            .border(1., p.line)
            .kid(strong(p, account.name).pad((1., 6., 4.)))
            .kids(agents)
            .kids(problems)
    }))
}

/// `.suggestion.mini`.
pub fn card<'a, A>(p: &'static Palette, one: Review<A>) -> Piece<'a, A> {
    let facts = one.facts.into_iter().enumerate().flat_map(|(index, fact)| {
        let dot = (index > 0).then(|| text("·"));
        dot.into_iter().chain([text(fact).min_w(0.)])
    });
    let choices = one.choices.into_iter().map(|one| {
        let ring = if one.on { p.accent } else { p.faint };
        press(p)
            .wide()
            .font(13., 550)
            .min_h(35.)
            .pad(7.)
            .gap(10.)
            .radius(9.)
            .fill(if one.on { p.tint2 } else { p.paper })
            .ink(if one.on { p.accent } else { p.body })
            .border(
                1.,
                if one.on {
                    mix(p.accent, p.tint, 0.8)
                } else {
                    p.border
                },
            )
            .hover(|skin| {
                skin.edge(p.accent);
            })
            .kid(
                flex()
                    .center()
                    .square(14.)
                    .fixed()
                    .radius(7.)
                    .border(1.5, ring)
                    .kid_if(one.on, || {
                        block().square(7.).fixed().radius(3.5).fill(p.accent)
                    }),
            )
            .kid(text(one.words).min_w(0.))
            .role(egui::WidgetType::RadioButton)
            .selected(one.on)
            .on(GeniAction::Do(one.press))
    });
    let buttons = one.buttons.into_iter().map(|one| {
        let wide = one.look == Look::Primary;
        // The kind of the button still sets its height and color.
        let el = button(p, one).px(12.);
        el.when(wide, |el| el.pad((9., 7.)))
    });
    block()
        .pad(14.)
        .radius(15.)
        .border(1., p.accent_line)
        .fill(mix(p.paper, p.tint, 0.65))
        .wash(Wash::Radial {
            center: [0., 0.],
            radius: [0.95 * 0.8, 1.6 * 0.8],
            from: p.glow,
            to: Color32::TRANSPARENT,
        })
        .px(14.)
        .kid(
            text(one.title)
                .font(14., 620)
                .line(1.4)
                .spacing(-0.34)
                .ink(p.ink)
                .mb(4.),
        )
        .kid(
            flex()
                .wrap()
                .gaps(0., 6.6)
                .font(13., 440)
                .line(1.55)
                .ink(p.muted)
                .mb(16.)
                .kids(facts),
        )
        .kid(col().gap(7.).m((10., 0.)).kids(choices))
        .kid(row().wrap().gap(3.).kids(buttons))
}
