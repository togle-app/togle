//! One task: the bar over it, its text, what its agent said and the reply box.
use super::{Conversation, Names, Part, Room, Slot, TasksAction, Wide};
use crate::{
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::{self, *},
};
use egui::{Align, Id};
use taffy::prelude::{AlignItems, AlignSelf, JustifyContent};

pub struct Task<'a> {
    /// Each one keeps the place where someone left its conversation.
    pub key: String,
    pub bar: Bar,
    pub title: String,
    pub text: String,
    pub state: State,
    /// The state in words.
    pub words: String,
    pub phase: f32,
    /// When something last happened.
    pub age: String,
    /// What it came from or belongs to.
    pub links: Vec<(Symbol, String)>,
    pub turns: Vec<Turn<'a>>,
    /// The answers that its agent offers, and whether one can be given now.
    pub choices: (Vec<String>, bool),
    /// What the agent does now.
    pub progress: Option<String>,
    /// Why nothing reaches the agent.
    pub warning: Option<String>,
    /// The button at the end, and whether it works now.
    pub decision: Option<(Decision, bool)>,
    pub foot: Option<Foot<'a>>,
    /// The terminal of the agent in the place of everything below the bar.
    pub screen: Option<Slot<'a>>,
    /// The conversation starts at its end and stays there while more comes in.
    pub stick: bool,
    /// Someone reads older messages, so the way to the newest one shows.
    pub away: bool,
    /// Where the conversation moves in this frame.
    pub jump: Option<Jump>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Jump {
    End,
    /// The message with this key comes to the top.
    To(String),
}

/// Whether the button closes the task or opens it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Done,
    Reopen,
}

pub struct Bar {
    /// The icon and the name of the computer.
    pub device: (Symbol, String),
    /// The program of the agent and the name beside it.
    pub agent: (Option<AgentMark>, String),
    /// The name is an account without a program, so its color marks it.
    pub dot: bool,
    /// Its place in the list, from one, and how many there are.
    pub place: Option<(usize, usize)>,
    /// The button that leads to the agent.
    pub open: Option<String>,
    /// The button with more to do, where the page below has no room for it.
    pub more: bool,
}

/// A part of the conversation.
pub enum Turn<'a> {
    /// What the agent did before the answer that follows.
    Steps {
        key: String,
        open: bool,
        lines: Vec<String>,
    },
    Said(Said<'a>),
    /// A new day begins.
    Day(String),
    /// Older messages can be shown. False while they load.
    Earlier(bool),
    /// Something about the conversation as a whole.
    Note(String),
}

pub struct Said<'a> {
    pub key: String,
    pub me: bool,
    /// The session that wrote it, when no person did.
    pub from: Option<String>,
    pub text: Vec<Bit<'a>>,
    /// A long message shows its first lines until someone asks for the rest.
    /// `None` for one that always shows as a whole.
    pub whole: Option<bool>,
    /// What to know about a message that may not have arrived.
    pub remark: Option<Remark>,
    /// When it was said. It shows while the pointer is over it.
    pub time: String,
    /// Where it is while it is on its way to the agent. A phone has no
    /// pointer, so it says this below the message.
    pub way: Option<&'static str>,
    pub copy: bool,
    /// Its words can be quoted in a reply.
    pub quote: bool,
}

/// A part of a message.
pub enum Bit<'a> {
    Words(String),
    /// The first lines of a long message.
    Cut(String),
    List(Vec<String>),
    /// The words that this message answers.
    Quote(String),
    /// Something that needs more than plain words.
    Slot(Wide<'a>),
}

pub struct Remark {
    pub words: String,
    pub buttons: Vec<String>,
}

/// The part below the conversation that never scrolls away.
pub struct Foot<'a> {
    /// What waits for an answer or needs to be known before a reply.
    pub above: Option<Slot<'a>>,
    pub reply: Option<Reply<'a>>,
    /// Why the reply can't go out as it is.
    pub problem: Option<String>,
}

pub struct Reply<'a> {
    pub id: Id,
    pub text: &'a mut String,
    pub hint: String,
    pub names: Names,
    pub focused: bool,
    pub tools: Vec<Tool>,
    pub button: Button,
    /// The words of the agent that the reply answers.
    pub quote: Option<Quoted>,
    /// How much of the reply's room is used, once that matters.
    pub length: Option<String>,
}

/// What a reply answers.
pub struct Quoted {
    pub words: String,
    /// The message changed since someone quoted it.
    pub stale: bool,
}

pub struct Tool {
    pub symbol: Symbol,
    pub label: String,
    pub tip: String,
    pub enabled: bool,
    /// It works at this moment, as a microphone that listens.
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Button {
    /// Sends the reply. It is not ready while there is nothing to send.
    /// `later` says when it goes in while the agent is busy.
    Send { ready: bool, later: Option<String> },
    /// Stops the agent. It is not ready when it can't be reached.
    Stop { ready: bool },
}

pub(super) fn task<'a>(p: &'static Palette, task: Task<'a>, room: Room) -> Part<'a> {
    let bar = bar(p, &task.bar, room);
    if let Some(screen) = task.screen {
        return col().kids([bar, widget(screen).grow()]);
    }
    let foot = task.foot.map(|data| foot(p, data, room));
    let standing = standing(p, task.state, &task.words, task.phase, &task.age);
    let about = (!task.text.is_empty()).then(|| words(task.text).mt(0.));
    let (plan, links) = linked(p, task.links);
    let head = [Some(heading(p, task.title, room)), Some(standing)];
    let head = head.into_iter().chain([about, plan, links]);
    let body = body(
        p,
        Body {
            key: task.key,
            stick: task.stick,
            jump: task.jump,
            head: head.flatten().collect(),
            turns: task.turns,
            choices: task.choices,
            progress: task.progress,
            warning: task.warning,
            decision: task.decision,
        },
        room,
    );
    let latest = task.away.then(|| latest(p));
    col().kids([bar, body]).maybe(latest).maybe(foot)
}

/// The conversation of a session, which has its own header over it. It keeps
/// the place where someone left the one with this key.
pub(in crate::pages) fn conversation<'a>(
    p: &'static Palette,
    key: String,
    shown: Conversation<'a>,
    (away, jump): (bool, Option<Jump>),
    room: Room,
) -> Part<'a> {
    let foot = shown.foot.map(|data| foot(p, data, room));
    let about = (!shown.text.is_empty()).then(|| words(shown.text).mt(0.));
    let body = body(
        p,
        Body {
            key,
            stick: true,
            jump,
            head: about.into_iter().collect(),
            turns: shown.turns,
            choices: shown.choices,
            progress: shown.progress,
            warning: shown.warning,
            decision: None,
        },
        room,
    );
    let latest = away.then(|| latest(p));
    col().kid(body).maybe(latest).maybe(foot)
}

/// The way to the newest message. It stands over the end of the conversation
/// and takes no room.
fn latest<'a>(p: &'static Palette) -> Part<'a> {
    let button = btn_with(p, Look::Outline, Symbol::Down, "Latest")
        .fill(p.raised)
        .floating(p)
        .mb(8.)
        .on(TasksAction::Latest);
    flex()
        .h(0.)
        .fixed()
        .align(AlignItems::FLEX_END)
        .justify(JustifyContent::CENTER)
        .kid(button)
}

/// The bar over a page: where it is, and the ways to other pages.
pub(super) fn bar<'a>(p: &'static Palette, bar: &Bar, room: Room) -> Part<'a> {
    bar_of(p, bar, "task", room)
}

/// The bar over a page that steps through entries of one kind.
pub(super) fn bar_of<'a>(p: &'static Palette, bar: &Bar, item: &str, room: Room) -> Part<'a> {
    let width = room.detail();
    let tool = |symbol, label: &str| bar_icon(p, symbol, label, room);
    let counter = bar.place.filter(|_| !room.narrow);
    top(p, room)
        .kid_if(room.narrow, || {
            tool(Symbol::Back, "Back to list").on(TasksAction::Back)
        })
        .kid(context(p, bar, width))
        .kid(space())
        .maybe(counter.filter(|_| width > 545.).map(|(at, all)| {
            time(p, format!("{at} of {all}"))
                .px(if width <= 660. { 11.5 } else { 12. })
                .m((0., if width <= 660. { 3. } else { 6. }))
                .no_shrink()
        }))
        .kids(counter.into_iter().flat_map(|(at, all)| {
            [
                tool(Symbol::Left, &format!("Previous {item}"))
                    .on(TasksAction::Step(false))
                    .disabled(at <= 1),
                tool(Symbol::Right, &format!("Next {item}"))
                    .on(TasksAction::Step(true))
                    .disabled(at >= all),
            ]
        }))
        .kid_if(bar.more, || {
            tool(Symbol::More, "More").id("more").on(TasksAction::More)
        })
        .maybe(bar.open.as_ref().map(|words| {
            btn_of(p, Look::Text, [text(words), icon(Symbol::ArrowNe, 14.)])
                .when(width <= 660., |el| el.pad((5., 8.)))
                .id("agent")
                .on(TasksAction::Agent)
        }))
        .kid_if(room.phone, || mobile_geni(p).ml(0.).on(TasksAction::Geni))
}

/// `.top`: the bar itself.
pub(super) fn top<'a>(p: &'static Palette, room: Room) -> Part<'a> {
    let width = room.detail();
    let side = match () {
        () if width <= 395. => 8.,
        () if width <= 660. => 14.,
        () => 22.,
    };
    let low = room.window.y <= 500.;
    let least = match () {
        () if low => 40.,
        () if width <= 545. => 55.,
        () => 61.,
    };
    row()
        .fixed()
        .gap(if width <= 660. { 3. } else { 4. })
        .min_h(least)
        .pad((if low { 3. } else { 10. }, side))
        .border_b(1., p.line)
}

/// A button in the bar with only an icon.
pub(super) fn bar_icon<'a>(
    p: &'static Palette,
    symbol: Symbol,
    label: &str,
    room: Room,
) -> Part<'a> {
    let width = room.detail();
    let size = if width <= 545. { 18. } else { 16. };
    let el = btn_icon(p, Look::Plain, symbol, size, label);
    match () {
        () if room.narrow => {
            let width = if room.window.x <= 380. { 33. } else { 38. };
            el.w(width).min_h(40.)
        }
        () if width <= 350. => el.w(32.).min_h(34.),
        () if width <= 545. => el.w(34.).min_h(34.),
        () if width <= 660. => el.w(29.),
        () => el,
    }
}

/// `.mini-context`: the computer, and the agent on it.
fn context<'a>(p: &'static Palette, bar: &Bar, width: f32) -> Part<'a> {
    // A page no wider than a phone has no room for both in one line.
    let stacked = width <= 430.;
    let small = width <= 545.;
    let gap = match () {
        () if stacked => 3.,
        () if small => 7.,
        () if width <= 660. => 8.,
        () => 13.,
    };
    let (symbol, device) = &bar.device;
    let part = || inline().gap(if small { 4. } else { 6. }).nowrap().min_w(0.);
    let (mark, name) = &bar.agent;
    let agent = (mark.is_some() || !name.is_empty()).then(|| {
        // `.top .account`
        let words = || match bar.dot {
            true => badge(p, account_color(p, name), name).px(13.),
            false => text(name).ellipsis().min_w(0.),
        };
        part()
            .maybe(mark.map(|mark| tool_mark(p, mark, 16.)))
            .kid_if(!name.is_empty(), words)
            .when(width <= 395., |el| el.px(11.5))
            .when(!stacked, |el| {
                let left = if width <= 660. { 8. } else { 13. };
                el.border_l(1., p.border).pad((0., 0., 0., left))
            })
    });
    let device = part().kids([
        icon(*symbol, if small { 13. } else { 15. }),
        text(device).ellipsis().min_w(0.),
    ]);
    flex()
        .min_w(0.)
        .mr(5.)
        .gap(gap)
        .px(if small { 12. } else { 12.5 })
        .line(1.4)
        .ink(p.muted)
        .when(stacked, |el| {
            el.css(|css| css.flex_direction = taffy::FlexDirection::Column)
                .align(AlignItems::FLEX_START)
        })
        .when(!stacked, |el| el.align(AlignItems::CENTER))
        .kid(device)
        .maybe(agent)
}

/// The room that a page leaves above, beside and below what stands in it.
fn sides(room: Room) -> (f32, f32, f32) {
    let width = room.detail();
    let cq = width / 100.;
    match () {
        () if width <= 395. => (18., 16., 18.),
        () if width <= 545. => (22., 20., 19.),
        () if width <= 660. => (27., 28., 24.),
        () => (clamp(26., 4.7 * cq, 56.), clamp(26., 7. * cq, 77.), 28.),
    }
}

/// `.content`: how a page starts from its sides.
pub(super) fn content<'a>(room: Room) -> Part<'a> {
    let most = if room.window.x >= 1780. { 938. } else { 862. };
    col()
        .scroll()
        .grow()
        .wide()
        .max_w(most)
        .centered()
        .pad(sides(room))
        .px(15.)
}

/// Whether the newest words of the task with this key are out of sight.
pub fn away(seen: &Seen<TasksAction>, key: &str) -> bool {
    let place = |name| seen.place((name, key));
    let shown = place("conversation").zip(place("end"));
    shown.is_some_and(|(page, end)| end.bottom() > page.bottom() + 60.)
}

/// `.content h1`.
pub(super) fn heading<'a>(p: &'static Palette, words: String, room: Room) -> Part<'a> {
    h1(p, words)
        .when(room.detail() <= 545., |el| el.px(25.))
        .selectable()
}

struct Body<'a> {
    key: String,
    stick: bool,
    jump: Option<Jump>,
    /// What stands before the first message.
    head: Vec<Part<'a>>,
    turns: Vec<Turn<'a>>,
    choices: (Vec<String>, bool),
    progress: Option<String>,
    warning: Option<String>,
    decision: Option<(Decision, bool)>,
}

fn body<'a>(p: &'static Palette, body: Body<'a>, room: Room) -> Part<'a> {
    let small = room.detail() <= 545.;
    let (choices, enabled) = body.choices;
    let mut turns = body.turns;
    if !choices.is_empty() {
        // The buttons below a question answer it, so it needs no menu.
        let asked = turns.iter_mut().rev().find_map(|turn| match turn {
            Turn::Said(said) if !said.me => Some(said),
            _ => None,
        });
        if let Some(asked) = asked {
            (asked.copy, asked.quote) = (false, false);
        }
    }
    let choices = (!choices.is_empty()).then(|| {
        row()
            .wide()
            .wrap()
            .kids(choices.into_iter().enumerate().map(|(index, words)| {
                btn(p, Look::Outline, words)
                    .on(TasksAction::Choose(index))
                    .disabled(!enabled)
            }))
    });
    let decision = body.decision.map(|(decision, ready)| {
        let button = match decision {
            Decision::Done => btn_with(p, Look::Primary, Symbol::Check, "Mark as done"),
            Decision::Reopen => btn_with(p, Look::Outline, Symbol::Retry, "Reopen task"),
        };
        let button = button.on(TasksAction::Decide).disabled(!ready);
        row().mt(10.).kid(button)
    });
    let (top, across, bottom) = sides(room);
    // The room below the last words belongs to them, so a jump to the end
    // shows it too.
    let end = block()
        .h(bottom)
        .fixed()
        .id(("end", &body.key))
        .when(body.jump == Some(Jump::End), |el| {
            el.reveal(Some(Align::Max))
        });
    let jump = body.jump.as_ref();
    content(room)
        .pad((top, across, 0.))
        .id(("conversation", &body.key))
        .scrolls(Scroll {
            stick: body.stick,
            ..Scroll::default()
        })
        .align(AlignItems::FLEX_START)
        .kids(body.head)
        .kids(turns.into_iter().map(|part| {
            let top = match (&part, jump) {
                (Turn::Said(said), Some(Jump::To(key))) => said.key == *key,
                _ => false,
            };
            turn(p, part, small, room.narrow).when(top, |el| el.reveal(Some(Align::Min)))
        }))
        .maybe(choices)
        .maybe(body.progress.map(|words| progress(p, words)))
        .maybe(body.warning.map(|words| warning(p, words)))
        .maybe(decision)
        .kid(end)
}

/// `.bodytext`.
pub(super) fn words<'a>(words: String) -> Part<'a> {
    text(words).px(15.).line(1.65).m((14., 0.)).selectable()
}

/// `.task-meta`: what the task does, and since when.
fn standing<'a>(p: &'static Palette, state: State, words: &str, phase: f32, age: &str) -> Part<'a> {
    let state = row()
        .gap(7.)
        .font(13., 525)
        .nowrap()
        .ink(state.color(p))
        .kids([state_mark(p, state, 17., phase), text(words)]);
    row()
        .wide()
        .wrap()
        .gap(8.)
        .m((10., 0., 15.))
        .kid(state)
        .kid_if(!age.is_empty(), || {
            text("·").weight(450).line(1.45).ink(p.muted)
        })
        .kid_if(!age.is_empty(), || small(p, age))
}

/// The plan of the task, and `.task-links` below it: where the task comes from
/// and what belongs to it.
fn linked<'a>(
    p: &'static Palette,
    links: Vec<(Symbol, String)>,
) -> (Option<Part<'a>>, Option<Part<'a>>) {
    let mut plan = None;
    let mut rest = Vec::new();
    for (index, (symbol, words)) in links.into_iter().enumerate() {
        let to = TasksAction::Link(index);
        if symbol == Symbol::Branch {
            plan = Some(row().kid(btn_with(p, Look::Soft, symbol, words).on(to)));
            continue;
        }
        let link = btn_with(p, Look::Quiet, symbol, words)
            .pad((4., 7.))
            .min_h(30.)
            .hover(|skin| {
                skin.ink(p.accent);
            })
            .on(to);
        rest.push(link);
    }
    let rest = (!rest.is_empty()).then(|| row().wide().wrap().gap(5.).ml(-7.).kids(rest));
    (plan, rest)
}

fn turn<'a>(p: &'static Palette, turn: Turn<'a>, small: bool, narrow: bool) -> Part<'a> {
    match turn {
        Turn::Steps { key, open, lines } => steps(p, key, open, lines),
        Turn::Said(said) => bubble(p, said, small, narrow),
        Turn::Day(words) => row().wide().m((6., 0., 16.)).gap(12.).kids([
            block().grow().h(1.).fill(p.line),
            time(p, words).ink(p.faint),
            block().grow().h(1.).fill(p.line),
        ]),
        Turn::Earlier(ready) => {
            view::earlier(p, "messages", !ready, narrow, TasksAction::Earlier).mb(16.)
        }
        Turn::Note(words) => text(words).px(13.).line(1.6).ink(p.muted).mb(16.),
    }
}

/// `.steps`: opens and closes something in the conversation.
fn fold<'a>(p: &'static Palette, symbol: Symbol, words: &str) -> Part<'a> {
    press(p)
        .px(12.5)
        .ink(p.muted)
        .m((25., 0., 11., -4.))
        .pad((5., 7.))
        .kids([icon(symbol, 14.), text(words)])
}

fn steps<'a>(p: &'static Palette, key: String, open: bool, lines: Vec<String>) -> Part<'a> {
    let symbol = if open { Symbol::Chevron } else { Symbol::Right };
    let button = fold(p, symbol, "Earlier steps")
        .mt(14.)
        .selected(open)
        .label("Earlier steps")
        .on(TasksAction::Steps(key));
    let lines = open.then(|| {
        block()
            .border_l(2., p.border)
            .m((3., 0., 16., 8.))
            .pad((0., 0., 0., 14.))
            .px(13.)
            .ink(p.muted)
            .kids(lines.into_iter().map(|line| para(line).selectable()))
    });
    col().align(AlignItems::FLEX_START).kid(button).maybe(lines)
}

/// `.bubble`: what someone said.
fn bubble<'a>(p: &'static Palette, said: Said<'a>, small: bool, narrow: bool) -> Part<'a> {
    let (top, side, tall) = match narrow {
        true => (1., 2., 35.),
        false => (5., 5., 30.),
    };
    let size = if small { 14. } else { 14.5 };
    let me = said.me;
    let options = !me && (said.copy || said.quote);
    let tools = tools(p, &said).filter(|_| !options);
    let options = options.then(|| {
        btn(p, Look::Quiet, "•••")
            .spacing(1.)
            .pad((4., 7.))
            .min_h(tall)
            .label("Message options")
            .tip("Message options")
            .at(Some(top), Some(side), None, None)
            .id(("options", &said.key))
            .on(TasksAction::Options(said.key.clone()))
    });
    // Another agent wrote it into this conversation.
    let own = me && said.from.is_none();
    let from = said.from.map(|from| {
        text(format!("Agent · {from}"))
            .px(12.)
            .line(1.4)
            .weight(600)
            .ink(p.accent)
            .mb(6.)
            .min_w(0.)
    });
    let bits = said
        .text
        .into_iter()
        .enumerate()
        .map(|(index, bit)| match bit {
            Bit::Words(words) => text(words).selectable().when(index > 0, |el| el.mt(10.)),
            Bit::Cut(words) => text(words).words(Wrap::Lines(CUT)),
            Bit::Quote(quote) => text(quote)
                .px(12.)
                .line(1.4)
                .ink(p.muted)
                .ellipsis()
                .pad((0., 0., 0., 9.))
                .border_l(2., p.accent.gamma_multiply(0.6))
                .m((if index > 0 { 10. } else { 0. }, 0., 6.)),
            Bit::List(points) => block()
                .m((if index > 0 { 10. } else { 0. }, 0., 3.))
                .pad((0., 0., 0., 19.))
                .kids(points.into_iter().map(|point| {
                    block().mt(5.).kids([
                        block()
                            .at(Some(if small { 9. } else { 10. }), None, None, Some(-16.))
                            .square(5.)
                            .radius(2.5)
                            .fill(p.body),
                        text(point).selectable(),
                    ])
                })),
            Bit::Slot((wide, slot)) => flow((said.key.clone(), index), slot)
                .wants(wide)
                .when(index > 0, |el| el.mt(10.)),
        });
    let whole = said.whole.map(|whole| {
        press(p)
            .px(12.5)
            .weight(560)
            .ink(p.accent)
            .mt(7.)
            .kid(text(if whole { "Show less" } else { "Show all" }))
            .on(TasksAction::Whole(said.key.clone()))
    });
    let body = block()
        .px(size)
        .line(1.62)
        .radius(16.)
        .pad(if small { (12., 16.) } else { (14., 18.) })
        .when(options.is_some(), |el| {
            let (tall, side) = if small { (12., 16.) } else { (14., 18.) };
            el.pad((tall, 45., tall, side))
        })
        .fill(if own { p.tint2 } else { p.raised })
        .ink(if own { p.ink } else { p.body })
        .maybe(from)
        .kids(bits)
        .maybe(whole);
    let remark = said.remark;
    let way = said.way.filter(|_| narrow && remark.is_none());
    let alone = remark.is_none() && way.is_none();
    let bubble = block()
        .group()
        .kid(body)
        .maybe(options)
        .maybe(tools)
        .max_w_part(if small { 0.92 } else { 0.87 })
        .mb(if alone { 16. } else { 5. })
        .when(me, |el| el.align_self(AlignSelf::FLEX_END));
    let side = if me {
        AlignItems::FLEX_END
    } else {
        AlignItems::FLEX_START
    };
    let Some(remark) = remark else {
        let Some(way) = way else {
            return bubble;
        };
        let way = time(p, way).m((0., 4.));
        return col().wide().align(side).mb(16.).kids([bubble, way]);
    };
    let buttons = remark
        .buttons
        .into_iter()
        .enumerate()
        .map(|(index, words)| {
            btn(p, Look::Text, words)
                .px(12.)
                .pad((3., 6.))
                .on(TasksAction::Remark(said.key.clone(), index))
        });
    let note = row()
        .wrap()
        .gap(4.)
        .max_w_part(if small { 0.92 } else { 0.87 })
        .kid(text(remark.words).px(12.).line(1.5).ink(p.warn).min_w(0.))
        .kids(buttons);
    col().wide().align(side).mb(16.).kids([bubble, note])
}

/// How many lines of a long message show at first.
const CUT: usize = 6;

/// The time of a message and what someone can do with it. It shows over the
/// message while the pointer is over it.
fn tools<'a>(p: &'static Palette, said: &Said<'a>) -> Option<Part<'a>> {
    let Said { key, quote, me, .. } = said;
    let (quote, me, copy) = (*quote, *me, said.copy);
    let said = &said.time;
    if said.is_empty() && !quote && !copy {
        return None;
    }
    let tool = |symbol, label: &str, action| {
        btn_icon(p, Look::Plain, symbol, 13., label)
            .w(24.)
            .min_h(22.)
            .radius(6.)
            .on(action)
    };
    let line = row()
        .gap(1.)
        .h(28.)
        .pad((0., 5., 0., 5.))
        .radius(9.)
        .fill(p.float)
        .border(1., p.line)
        .opacity(0.)
        .lit(|skin| {
            skin.opacity(1.);
        })
        .kid_if(!said.is_empty(), || time(p, said).px(11.).m((0., 5.)))
        .kid_if(quote, || {
            tool(Symbol::Quote, "Quote", TasksAction::Quote(key.clone()))
        })
        .kid_if(copy, || {
            tool(Symbol::Copy, "Copy", TasksAction::Copy(key.clone()))
        });
    Some(if me {
        line.at(Some(-14.), None, None, Some(12.)).z(1)
    } else {
        line.at(Some(-14.), Some(12.), None, None).z(1)
    })
}

/// `.progress`: the agent works, and on what.
fn progress<'a>(p: &'static Palette, words: String) -> Part<'a> {
    let accent = p.accent;
    let dots = widget(move |ui| {
        let still = ui.style().animation_time <= 0.;
        let now = ui.input(|input| input.time);
        if !still {
            ui.ctx().request_repaint();
        }
        let dots = [0., 0.14, 0.28].map(|late| {
            let part = if still { 1. } else { pulse(now - late) };
            dot(accent).square(5.).radius(2.5).opacity(part)
        });
        show::<()>(ui, ui.max_rect(), flex().gap(4.).kids(dots));
    })
    .w(23.)
    .h(5.)
    .fixed()
    .m((0., 3.));
    flex()
        .wide()
        .align(AlignItems::BASELINE)
        .gap(11.)
        .pad((6., 0., 0.))
        .px(13.5)
        .ink(p.muted)
        .kids([dots, text(words).min_w(0.)])
}

/// `@keyframes pulse`, 1.15 seconds long.
fn pulse(now: f64) -> f32 {
    let at = (now / 1.15).rem_euclid(1.) as f32;
    match at {
        ..0.32 => 0.42 + 0.58 * at / 0.32,
        ..0.7 => 1. - 0.58 * (at - 0.32) / 0.38,
        _ => 0.42,
    }
}

/// `.warning`.
pub(super) fn warning<'a>(p: &'static Palette, words: String) -> Part<'a> {
    text(words)
        .px(13.)
        .line(1.55)
        .m((12., 0.))
        .pad(12.)
        .radius(9.)
        .fill(p.warn_bg)
        .ink(p.warn)
}

/// `.reply-foot`.
fn foot<'a>(p: &'static Palette, foot: Foot<'a>, room: Room) -> Part<'a> {
    let width = room.detail();
    let sides = match () {
        () if width <= 545. => (9., 16., 15.),
        () if width <= 660. => (8., 28., 21.),
        () => {
            let side = clamp(25., 0.07 * width, 77.);
            if room.window.y <= 840. {
                (9., side, 14.)
            } else {
                (13., side, 25.)
            }
        }
    };
    let most = if room.window.x >= 1780. { 938. } else { 857. };
    col()
        .fixed()
        .wide()
        .max_w(most)
        .centered()
        .gap(9.)
        .pad(sides)
        .maybe(foot.above.map(|above| {
            // A long request scrolls, so the conversation keeps its place.
            block()
                .scroll()
                .fixed()
                .max_h(0.46 * room.window.y)
                .id("above the reply")
                .kid(flow("before the reply", above))
        }))
        .maybe(foot.reply.map(|data| answering(p, data, room)))
        .maybe(foot.problem.map(|words| small(p, words).ink(p.danger)))
}

/// The reply box, with the quote over it and its length under it.
fn answering<'a>(p: &'static Palette, mut data: Reply<'a>, room: Room) -> Part<'a> {
    let quote = data.quote.take().map(|quote| quoted(p, quote));
    let length = data.length.take().map(|words| {
        text(words)
            .px(12.)
            .ink(p.muted)
            .text_align(Align::Max)
            .m((5., 4., 0.))
    });
    let box_ = reply(p, data, room);
    col().wide().maybe(quote).kid(box_).maybe(length)
}

/// `.task-quote`: the words that the reply answers.
fn quoted<'a>(p: &'static Palette, quote: Quoted) -> Part<'a> {
    let words = if quote.stale {
        small(p, "The quoted reply changed. Remove it before sending.")
            .role(egui::WidgetType::Label)
    } else {
        text(quote.words).px(13.).line(1.4).words(Wrap::Lines(3))
    };
    row()
        .m((0., 4., 8.))
        .pad((7., 10., 7., 14.))
        .gap(9.)
        .radius(12.)
        .fill(p.tint)
        .ink(p.muted)
        .align(AlignItems::CENTER)
        .kids([
            icon(Symbol::Reply, 16.).ink(p.accent),
            words.grow(),
            btn_icon(p, Look::Quiet, Symbol::SmallX, 16., "Remove quote")
                .w(30.)
                .min_h(30.)
                .on(TasksAction::Unquote),
        ])
}

/// `.taskbox`: where someone writes to the agent.
fn reply<'a>(p: &'static Palette, reply: Reply<'a>, room: Room) -> Part<'a> {
    let width = room.detail();
    let big = |el: Part<'a>| {
        if room.narrow {
            el.w(36.).min_h(36.)
        } else {
            el
        }
    };
    let names = reply.names;
    let button = match reply.button {
        Button::Send { ready, later } => {
            let send = btn_send(p, names.send, ready).on(TasksAction::Send);
            match later {
                Some(when) => send.tip(when),
                None => send,
            }
        }
        Button::Stop { ready } => btn_icon(p, Look::Stop, Symbol::Stop, 16., names.stop)
            .on(TasksAction::Stop)
            .disabled(!ready),
    };
    let tools = reply.tools.into_iter().enumerate().map(|(index, tool)| {
        btn_icon(p, Look::Plain, tool.symbol, 16., tool.label)
            .w(28.)
            .min_h(32.)
            .tip(tool.tip)
            .when(tool.on, |el| el.ink(p.accent))
            .on(TasksAction::Tool(index))
            .disabled(!tool.enabled)
    });
    let tools: Vec<_> = tools.collect();
    let size = if width <= 395. { 13. } else { 14. };
    row()
        .id("reply")
        .min_h(56.)
        .pad(if width <= 545. {
            (7., 9., 7., 9.)
        } else {
            (9., 10., 9., 14.)
        })
        .radius(15.)
        .fill(p.raised)
        .border(1., if reply.focused { p.accent } else { p.border })
        .shadow(0., 4., 12., 0., veil(egui::Color32::BLACK, 0x09))
        .kid(message(
            p,
            Message {
                id: reply.id,
                name: &names.field,
                hint: &reply.hint,
                size,
                line: 1.55,
                pad: 5.,
                tallest: 125.,
            },
            reply.text,
        ))
        .kid_if(!tools.is_empty(), || {
            flex().fixed().gap(1.).mr(-4.).kids(tools)
        })
        .kid(big(button))
}

#[cfg(test)]
mod tests;
