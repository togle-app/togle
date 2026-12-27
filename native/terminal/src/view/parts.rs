//! The parts that every page of the design shares: buttons, choices, marks,
//! faces and titles. The names and values are the ones of its style sheets.
use super::{
    El, Face, Type, Wash, Wrap, block, col, draw, drawn, flex, icon, inline, mix, row, sign, text,
    widget,
};
use crate::{
    theme::Palette,
    ui::{AgentMark, GeniMark, Symbol, activity::clock},
};
use egui::{Align, Color32, Rect, Stroke, StrokeKind, WidgetType, pos2, vec2};
use taffy::prelude::{AlignItems, AlignSelf, JustifyContent};

/// A color with this part of its strength, as `#rrggbbaa`.
pub fn veil(color: Color32, alpha: u8) -> Color32 {
    let [r, g, b, _] = color.to_array();
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

/// The kinds of `.btn`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    #[default]
    Plain,
    Primary,
    Soft,
    Outline,
    Text,
    Quiet,
    Danger,
    Send,
    Stop,
}

/// `button` without a class: words in the middle, brighter under the pointer.
pub fn press<'a, A>(p: &'static Palette) -> El<'a, A> {
    let mut el = flex()
        .align(AlignItems::CENTER)
        .justify(JustifyContent::CENTER)
        .gap(7.)
        .line(1.3)
        .weight(530)
        .ink(p.body)
        .radius(7.)
        .hover(|skin| {
            skin.fill(p.strong).ink(p.ink);
        });
    // It is as wide as its words, also in a block.
    el = el.css(|css| css.justify_self = Some(AlignSelf::START));
    el.role(WidgetType::Button)
}

/// What every `.btn` has. The style sheet gives a button with only an icon
/// its size first and its kind after that, so the kind comes last here too.
fn base<'a, A>(p: &'static Palette, look: Look, icon_only: bool) -> El<'a, A> {
    let el = press(p)
        .px(13.)
        .min_h(34.)
        .pad((7., 11.))
        .border(1., Color32::TRANSPARENT)
        .no_shrink()
        .nowrap()
        .radius(8.)
        .when(icon_only, |el| el.w(32.).min_h(32.).pad(0.).ink(p.muted));
    match look {
        Look::Plain => el,
        Look::Primary => main(p, el).min_h(36.),
        Look::Send => main(p, el).radius(99.),
        Look::Soft => el
            .fill(p.tint)
            .ink(p.accent)
            .hover(|skin| skin.fill = p.tint2),
        Look::Outline => el
            .border(1., p.border)
            .fill(p.paper.gamma_multiply(0.55))
            .hover(|skin| {
                skin.edge(p.faint).fill(p.raised).ink(p.ink);
            }),
        Look::Text => el
            .ink(p.accent)
            .pad((5., 7.))
            .min_h(30.)
            .hover(|skin| skin.fill = p.tint),
        Look::Quiet => el.ink(p.muted).pad((5., 7.)).min_h(30.).px(12.5),
        Look::Danger => el.ink(p.bad).fill(p.bad_bg).hover(|_| {}),
        Look::Stop => el.ink(p.bad).fill(p.bad_bg).radius(99.).hover(|_| {}),
    }
}

fn main<'a, A>(p: &'static Palette, el: El<'a, A>) -> El<'a, A> {
    el.fill(p.btn)
        .ink(Color32::WHITE)
        .weight(590)
        .border(1., veil(Color32::WHITE, 0x11))
        .inset(0., 1., 0., veil(Color32::WHITE, 0x1b))
        .shadow(0., 1., 2., 0., veil(Color32::from_rgb(9, 11, 33), 0x1a))
        .hover(|skin| skin.fill = p.btn_hover)
}

/// `<Btn kind=..>Words</Btn>`.
pub fn btn<'a, A>(p: &'static Palette, look: Look, words: impl Into<String>) -> El<'a, A> {
    base(p, look, false).kid(text(words))
}

/// `<Btn icon=.. kind=..>Words</Btn>`.
pub fn btn_with<'a, A>(
    p: &'static Palette,
    look: Look,
    symbol: Symbol,
    words: impl Into<String>,
) -> El<'a, A> {
    base(p, look, false).kids([icon(symbol, 16.), text(words)])
}

/// `<Btn kind=..>` with anything in it.
pub fn btn_of<'a, A>(
    p: &'static Palette,
    look: Look,
    kids: impl IntoIterator<Item = El<'a, A>>,
) -> El<'a, A> {
    base(p, look, false).kids(kids)
}

/// `.mobile-geni`: opens Geni from the top of a page on the phone.
pub fn mobile_geni<'a, A>(p: &'static Palette) -> El<'a, A> {
    press(p)
        .w(40.)
        .h(40.)
        .fixed()
        .radius(20.)
        .to_end()
        .hover(|skin| skin.fill = p.tint)
        .kid(orb(25.))
        .label("Ask Geni")
        .tip("Ask Geni")
}

/// `<Badge>`: an account with its color.
pub fn badge<'a, A>(p: &Palette, color: Color32, words: impl Into<String>) -> El<'a, A> {
    inline()
        .font(12., 480)
        .line(1.45)
        .ink(p.muted)
        .min_w(0.)
        .kids([dot(color), text(words)])
}

/// The color of an account, the same on every page.
pub fn account_color(p: &Palette, account: &str) -> Color32 {
    let name = account.trim().to_lowercase();
    match name.as_str() {
        "work" => p.accent,
        "personal" => p.peach,
        _ => [p.ok, p.violet, p.warn, p.accent, p.peach][spread(&name) as usize % 5],
    }
}

/// Where the spinner of an agent starts, so that they don't all turn together.
pub fn phase(agent: impl std::hash::Hash) -> f32 {
    use std::hash::{DefaultHasher, Hasher};
    let mut state = DefaultHasher::new();
    agent.hash(&mut state);
    (state.finish() % 997) as f32 / 997.
}

/// `<Btn icon=.. label=..>`: only an icon. The label shows beside the pointer.
pub fn btn_icon<'a, A>(
    p: &'static Palette,
    look: Look,
    symbol: Symbol,
    size: f32,
    label: impl Into<String>,
) -> El<'a, A> {
    let label = label.into();
    base(p, look, true)
        .kid(icon(symbol, size))
        .label(label.clone())
        .tip(label)
}

/// `.btn.send`, which stays readable while there is nothing to send.
pub fn btn_send<'a, A>(p: &'static Palette, label: &str, ready: bool) -> El<'a, A> {
    let el = btn_icon(p, Look::Send, Symbol::ArrowUp, 16., label);
    if ready {
        return el;
    }
    let mut el = el.disabled(true).opacity(1.).fill(p.strong).ink(p.faint);
    el.0.skin.edge = [Color32::TRANSPARENT; 4];
    el
}

/// `<Seg>`: one of a few choices, all in sight.
pub fn seg<'a, A, V: PartialEq + Clone>(
    p: &'static Palette,
    value: &V,
    options: impl IntoIterator<Item = (V, &'a str, Option<Symbol>)>,
    set: impl Fn(V) -> A,
) -> El<'a, A> {
    let options = options.into_iter().map(|(option, words, symbol)| {
        let on = option == *value;
        press(p)
            .pad((6., 12.))
            .ink(p.muted)
            .px(12.5)
            .min_h(29.)
            .nowrap()
            .maybe(symbol.map(|symbol| icon(symbol, 16.)))
            .kid(text(words))
            .when(on, |el| {
                el.fill(p.strong)
                    .ink(p.ink)
                    .shadow(0., 1., 3., 0., veil(Color32::BLACK, 0x11))
                    .inset(0., 0., 1., veil(Color32::WHITE, 0x05))
            })
            .label(words)
            .selected(on)
            .on(set(option))
    });
    flex()
        .pad(3.)
        .gap(2.)
        .radius(10.)
        .fill(p.field)
        .border(1., p.line)
        .align(AlignItems::STRETCH)
        .kids(options)
}

/// `<Toggle>`.
pub fn toggle<'a, A>(p: &'static Palette, on: bool, label: impl Into<String>) -> El<'a, A> {
    let knob = Color32::from_rgb(0x13, 0x17, 0x27);
    press(p)
        .w(37.)
        .h(22.)
        .radius(99.)
        .no_shrink()
        .fill(if on { p.btn } else { p.border })
        .hover(|_| {})
        .role(WidgetType::Checkbox)
        .selected(on)
        .label(label)
        .kid(
            block()
                .at(Some(3.), None, None, Some(if on { 18. } else { 3. }))
                .square(16.)
                .radius(8.)
                .fill(Color32::WHITE)
                .shadow(0., 1., 2., 0., veil(knob, 0x33)),
        )
}

/// A switch that nobody can change here. One that is off keeps only its edge.
pub fn locked_toggle<'a, A>(p: &'static Palette, on: bool, label: impl Into<String>) -> El<'a, A> {
    let edge = || {
        block()
            .at(Some(0.), Some(0.), Some(0.), Some(0.))
            .radius(99.)
            .border(1., p.border)
    };
    toggle(p, on, label)
        .disabled(true)
        .when(!on, |el| el.fill(Color32::TRANSPARENT).kid(edge()))
}

/// `input[type=checkbox]` as a browser draws it, with the margins that it
/// has there. `color` fills it while it is on. The row around it takes the
/// press and says its name.
pub fn checkbox<'a, A>(p: &Palette, on: bool, size: f32, color: Color32) -> El<'a, A> {
    let (edge, back) = if p.dark { (0x85, 0x3b) } else { (0x76, 0xff) };
    draw(size, size, move |painter, rect, _| {
        if !on {
            let line = Stroke::new(1_f32, Color32::from_gray(edge));
            let back = Color32::from_gray(back);
            painter.rect(rect, 3, back, line, StrokeKind::Inside);
            return;
        }
        painter.rect_filled(rect, 2, color);
        let at = |x: f32, y: f32| rect.min + vec2(x, y) * rect.width();
        let tick = vec![at(0.2, 0.5), at(0.4, 0.7), at(0.8, 0.2)];
        let line = Stroke::new(0.16 * rect.width(), Color32::WHITE);
        painter.add(egui::Shape::line(tick, line));
    })
    .m((3., 3., 3., 4.))
}

/// `<Choice>`: shows what is chosen and opens the list of all.
pub fn choice<'a, A>(
    p: &'static Palette,
    label: &str,
    value: impl Into<String>,
    symbol: Option<Symbol>,
    compact: bool,
) -> El<'a, A> {
    let value = value.into();
    let el = press(p)
        .line(1.4)
        .ink(p.muted)
        .weight(510)
        .px(13.)
        .pad((5., 6.))
        .nowrap()
        .maybe(symbol.map(|symbol| icon(symbol, 15.)))
        .kids([text(value.clone()), icon(Symbol::Chevron, 14.)])
        .role(WidgetType::ComboBox)
        .label(format!("{label}: {value}"))
        .sense(egui::Sense::click());
    if compact {
        el.border(1., p.line).pad((6., 10.)).ink(p.body).px(12.)
    } else {
        el.ml(-5.)
    }
}

/// `<select>` with text of this size: shows what is chosen, and [`pick`] opens
/// the list of all. It takes the width it gets. With [`El::fits`] it is as
/// wide as its widest choice.
pub fn select<'a, A>(
    p: &'static Palette,
    label: &str,
    value: impl Into<String>,
    size: f32,
) -> El<'a, A> {
    let value = value.into();
    let (up, down) = crate::theme::fonts::reach(&Type::default().font());
    let edge = p.accent;
    flex()
        .align(AlignItems::CENTER)
        .pad((10., 28., 10., 16.))
        .radius(9.)
        .fill(p.field)
        .border(1., p.border)
        .px(size)
        .weight(440)
        .line_px((up * size).round() + (down * size).round() + 2.)
        .focus(false, move |skin| {
            skin.edge(edge);
        })
        .like_select()
        .label(format!("{label}: {value}"))
        .sense(egui::Sense::click())
        .kids([
            text(value).ellipsis().grow(),
            select_arrow().at(None, Some(4.), None, None).mt(4.),
        ])
}

/// The arrow that a browser draws in a [`select`].
pub fn select_arrow<'a, A>() -> El<'a, A> {
    draw(8., 8., |painter, rect, ink| {
        Symbol::SelectArrow.paint(painter, rect, ink);
    })
}

/// The list of a [`select`] or a [`choice`], which a press on it opens.
/// Returns the number of the one that someone took.
pub fn pick(
    answer: Option<&egui::Response>,
    options: &[impl AsRef<str>],
    chosen: Option<usize>,
) -> Option<usize> {
    let answer = answer?;
    let wide = (answer.rect.width() - 14.).max(170.);
    let popup = egui::Popup::menu(answer).gap(4.);
    crate::ui::wide_menu(popup, answer, wide, |ui| {
        let mut taken = None;
        for (index, option) in options.iter().enumerate() {
            let item = crate::ui::MenuItem::new(option.as_ref());
            if item.checked(chosen == Some(index)).show(ui, true) {
                taken = Some(index);
            }
        }
        taken
    })?
}

/// `<Field>`: a control below its title, with a few words of help below it.
pub fn titled<'a, A>(
    p: &Palette,
    title: impl Into<String>,
    control: El<'a, A>,
    help: Option<&str>,
) -> El<'a, A> {
    col()
        .align(AlignItems::STRETCH)
        .grow()
        .kids([text(title).font(13., 580).mb(7.), control])
        .maybe(help.map(|words| small(p, words).pad((5., 0., 0., 0.))))
}

/// `small`, `.meta` and `.hint`.
pub fn small<'a, A>(p: &Palette, words: impl Into<String>) -> El<'a, A> {
    text(words).ink(p.muted).px(12.).line(1.45).weight(450)
}

/// `time`: `small` whose digits all have one width.
pub fn time<'a, A>(p: &Palette, words: impl Into<String>) -> El<'a, A> {
    small(p, words).tabular().nowrap()
}

/// `b` and `strong` in body text.
pub fn strong<'a, A>(p: &Palette, words: impl Into<String>) -> El<'a, A> {
    text(words).ink(p.ink).weight(610)
}

/// `p`.
pub fn para<'a, A>(words: impl Into<String>) -> El<'a, A> {
    text(words).line(1.6)
}

pub fn h1<'a, A>(p: &Palette, words: impl Into<String>) -> El<'a, A> {
    text(words)
        .face(Face::Head)
        .font(27., 670)
        .line(1.18)
        .spacing(-0.8)
        .words(Wrap::Pretty)
        .ink(p.ink)
}

pub fn h2<'a, A>(p: &Palette, words: impl Into<String>) -> El<'a, A> {
    h1(p, words).px(21.).spacing(-0.5)
}

pub fn h3<'a, A>(p: &Palette, words: impl Into<String>) -> El<'a, A> {
    text(words)
        .font(15., 640)
        .line(1.36)
        .spacing(-0.24)
        .words(Wrap::Pretty)
        .ink(p.ink)
}

/// `kbd`.
pub fn kbd<'a, A>(p: &Palette, words: impl Into<String>) -> El<'a, A> {
    text(words)
        .font(11., 500)
        .line(1.2)
        .nowrap()
        .ink(p.muted)
        .pad((3., 5.))
        .border(1., p.line)
        .radius(5.)
}

/// `<Dot>`.
pub fn dot<'a, A>(color: Color32) -> El<'a, A> {
    block().square(7.).fixed().radius(3.5).fill(color)
}

/// The colors that stand for people. Any name gets one of them for good.
const FACES: [u32; 7] = [
    0x97e1ce, 0xffbd8c, 0xd2b3ff, 0xf7bbca, 0x8dcefa, 0xe7cf91, 0xa8b5fd,
];

pub fn face_of(name: &str) -> Color32 {
    let [_, r, g, b] = FACES[spread(name) as usize % FACES.len()].to_be_bytes();
    Color32::from_rgb(r, g, b)
}

/// A number that stays the same for a name.
fn spread(name: &str) -> u32 {
    name.bytes().fold(7_u32, |sum, byte| {
        sum.wrapping_mul(31).wrapping_add(u32::from(byte))
    })
}

/// The first letters of the first two words of a name.
pub fn initials(name: &str) -> String {
    let words = name.split(|c: char| !c.is_alphanumeric());
    let firsts = words.filter_map(|word| word.chars().next());
    firsts.take(2).flat_map(char::to_uppercase).collect()
}

/// `<Avatar>`: two letters on the color of a person.
pub fn avatar<'a, A>(letters: impl Into<String>, tone: Color32, size: f32) -> El<'a, A> {
    flex()
        .center()
        .square(size)
        .fixed()
        .radius(size / 2.)
        .px(size * 0.345)
        .weight(650)
        .spacing(-0.45)
        .nowrap()
        .ink(mix(tone, Color32::from_rgb(0x14, 0x20, 0x35), 0.26))
        .wash(Wash::Linear {
            degrees: 130.,
            from: mix(tone, Color32::WHITE, 0.73),
            to: tone,
        })
        .inset(0., 0., 1., veil(Color32::WHITE, 0x23))
        .kid(text(letters))
}

/// `<People>`: up to four faces, each a little over the one before it.
pub fn people<'a, A>(
    p: &Palette,
    faces: impl IntoIterator<Item = (String, Color32)>,
    size: f32,
) -> El<'a, A> {
    let paper = p.paper;
    let faces = faces.into_iter().take(4).map(move |(letters, tone)| {
        avatar(letters, tone, size)
            .ml(-6.)
            .shadow(0., 0., 0., 2., paper)
    });
    flex()
        .align(AlignItems::CENTER)
        .pad((0., 0., 0., 6.))
        .kids(faces)
}

/// How much room the layers of the mark need around its orb.
const ORB: f32 = 21. / 32.;

/// `<Orb>`: Geni's mark in a box of this size.
pub fn orb<'a, A>(size: f32) -> El<'a, A> {
    widget(move |ui| {
        let center = ui.max_rect().center();
        GeniMark::Online { turning: true }.paint(ui, center, size * ORB);
    })
    .square(size)
    .fixed()
}

/// `<ToolMark>`: the mark of the program that an agent runs in.
pub fn tool_mark<'a, A>(p: &'static Palette, mark: AgentMark, size: f32) -> El<'a, A> {
    widget(move |ui| mark.paint(ui, ui.max_rect(), mark.color(p)))
        .square(size)
        .fixed()
}

/// What an agent or a task does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Working,
    /// It needs an answer or a decision of a person.
    Waiting,
    /// Its turn is over, and a command that it started still runs.
    Watching,
    Ready,
    Done,
    Todo,
    Idle,
    /// Someone paused it. It goes on when they say so.
    Paused,
    /// Its computer can't be reached.
    Offline,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Working => "Working",
            Self::Waiting => "Needs input",
            Self::Watching => "Waiting",
            Self::Ready => "Ready for review",
            Self::Done => "Done",
            Self::Todo => "To do",
            Self::Idle => "Idle",
            Self::Paused => "Paused",
            Self::Offline => "Offline",
        }
    }

    /// What someone calls it when they look for it.
    pub fn words(self) -> &'static str {
        match self {
            Self::Waiting => "waiting needs input",
            Self::Watching => "waiting for a command",
            Self::Ready => "ready for review done",
            state => state.name(),
        }
    }

    /// Its place in an answer: what waits comes first, then what works.
    pub fn rank(self) -> u8 {
        match self {
            Self::Waiting => 0,
            Self::Working | Self::Watching => 1,
            Self::Offline => 3,
            _ => 2,
        }
    }

    pub fn color(self, p: &Palette) -> Color32 {
        match self {
            Self::Working => p.accent,
            Self::Waiting | Self::Paused => p.warn,
            Self::Ready | Self::Done => p.ok,
            Self::Watching | Self::Todo | Self::Idle | Self::Offline => p.muted,
        }
    }
}

/// The mark of `<Status>`. `phase` lets each agent turn at its own time.
pub fn state_mark<'a, A>(p: &Palette, state: State, size: f32, phase: f32) -> El<'a, A> {
    state_mark_in(p, state, size, phase, state.color(p))
}

/// The same in a color of its own. Only the mark of an agent that waits
/// always keeps its color.
pub fn state_mark_in<'a, A>(
    p: &Palette,
    state: State,
    size: f32,
    phase: f32,
    ink: Color32,
) -> El<'a, A> {
    let el = match state {
        State::Working => sign(move |ui| {
            let rect = ui.max_rect();
            let time = clock(ui, rect).unwrap_or_default();
            let turn = ((time / 1.4).fract() as f32 + phase) * std::f32::consts::TAU;
            Symbol::WorkingDots.paint(ui.painter(), rect, ink);
            Symbol::WorkingArc.paint_turned(ui.painter(), rect, ink, turn);
        })
        .square(size)
        .fixed(),
        State::Ready => drawn(size, size, |painter, rect, ink| {
            Symbol::ReadyRing.paint(painter, rect, ink);
            Symbol::ReadyArc.paint(painter, rect, ink);
        }),
        State::Done => icon(Symbol::CheckCircle, size.min(16.)),
        State::Paused => icon(Symbol::Paused, size.min(16.)),
        State::Watching => icon(Symbol::Clock, size.min(16.)),
        State::Offline => icon(Symbol::Offline, size.min(16.)),
        State::Waiting => ring(p.warn, 1.).kids([
            block()
                .at(Some(2.), None, None, Some(5.5))
                .w(2.)
                .h(6.)
                .radius(1.)
                .fill(p.warn),
            block()
                .at(Some(9.), None, None, Some(5.5))
                .square(2.)
                .radius(1.)
                .fill(p.warn),
        ]),
        State::Todo | State::Idle => ring(p.muted, 0.7),
    };
    el.ink(ink)
}

fn ring<'a, A>(color: Color32, opacity: f32) -> El<'a, A> {
    block()
        .square(16.)
        .fixed()
        .radius(8.)
        .border(1.8, color)
        .opacity(opacity)
}

/// `<Status>` with its words.
pub fn status<'a, A>(p: &Palette, state: State, phase: f32) -> El<'a, A> {
    row()
        .gap(7.)
        .font(12.5, 525)
        .nowrap()
        .ink(state.color(p))
        .kids([state_mark(p, state, 17., phase), text(state.name())])
}

/// `.sectionCap`: a quiet title over a part of a list.
pub fn cap<'a, A>(p: &Palette, words: impl Into<String>) -> El<'a, A> {
    row()
        .gap(8.)
        .pad((17., 20., 8.))
        .font(11., 635)
        .line(1.4)
        .spacing(0.65)
        .upper()
        .ink(p.muted)
        .kid(text(words))
}

/// The triangle that a browser puts before a `summary` with text of this size
/// and line height, and the space behind it.
pub fn marker<'a, A>(open: bool, size: f32, line: f32) -> El<'a, A> {
    let kind = Type {
        size,
        line,
        ..Default::default()
    };
    let side = 0.66 * size;
    draw(side, kind.line_height(), move |painter, rect, ink| {
        // Its box stands on the baseline of the text.
        let ppp = painter.pixels_per_point();
        let foot = ((rect.top() + kind.drop(ppp)) * ppp + 0.5).floor() / ppp;
        let corner = pos2(rect.left(), foot - side);
        let at = |x: f32, y: f32| corner + vec2(x, y) * side;
        let points = match open {
            true => vec![at(0., 0.07), at(1., 0.07), at(0.5, 0.93)],
            false => vec![at(0., 0.), at(0.86, 0.5), at(0., 1.)],
        };
        painter.add(egui::Shape::convex_polygon(points, ink, Stroke::NONE));
    })
    .mr(0.4 * size)
}

/// `<Empty>`: what a page says when it has nothing to show.
pub fn empty<'a, A>(p: &'static Palette, mark: El<'a, A>, title: &str, words: &str) -> El<'a, A> {
    col()
        .grow()
        .center()
        .text_align(Align::Center)
        .gap(14.)
        .css(|css| css.margin = taffy::geometry::Rect::auto())
        .pad((30., 20.))
        .max_w(395.)
        .kids([
            flex()
                .center()
                .square(68.)
                .fixed()
                .radius(24.)
                .fill(p.tint)
                .ink(p.accent)
                .kid(mark),
            h2(p, title).px(24.),
            para(words).ink(p.muted),
        ])
}

/// The box of a text field. What someone types into is put in by [`input`].
pub fn field<'a, A>(p: &'static Palette, focused: bool) -> El<'a, A> {
    let edge = if focused { p.accent } else { p.border };
    row()
        .pad((10., 12.))
        .radius(9.)
        .fill(p.field)
        .border(1., edge)
}

/// A line of text that someone can change, without a box of its own. It sits
/// where a browser puts the text of an `input`.
pub fn input<'a, A>(
    p: &'static Palette,
    id: egui::Id,
    value: &'a mut String,
    hint: &str,
    size: f32,
) -> El<'a, A> {
    edit(p, p.ink, id, hint, value, hint, size, false)
}

/// [`input`] with a name for a screen reader and the text color of what is
/// around it, as in a dialog.
pub fn input_in<'a, A>(
    p: &'static Palette,
    ink: Color32,
    id: egui::Id,
    name: &str,
    value: &'a mut String,
    hint: &str,
    size: f32,
) -> El<'a, A> {
    edit(p, ink, id, name, value, hint, size, false)
}

/// Several lines of text that someone can change.
pub fn textarea<'a, A>(
    p: &'static Palette,
    id: egui::Id,
    value: &'a mut String,
    hint: &str,
    size: f32,
) -> El<'a, A> {
    edit(p, p.ink, id, hint, value, hint, size, true)
}

/// [`textarea`] with the text color of what is around it.
pub fn textarea_in<'a, A>(
    p: &'static Palette,
    ink: Color32,
    id: egui::Id,
    value: &'a mut String,
    hint: &str,
    size: f32,
) -> El<'a, A> {
    edit(p, ink, id, hint, value, hint, size, true)
}

/// A text field that grows with its lines, or with those of its hint.
pub struct Message<'h> {
    pub id: egui::Id,
    /// What a screen reader calls it.
    pub name: &'h str,
    pub hint: &'h str,
    pub size: f32,
    /// The height of a line in units of the size.
    pub line: f32,
    /// The room around the text, which belongs to the field.
    pub pad: f32,
    /// It scrolls when it would be higher than this.
    pub tallest: f32,
}

/// Where someone writes a message: as high as its lines, without a box of its
/// own. Enter comes to the caller, so ask for it before this is shown.
pub fn message<'a, A>(p: &'static Palette, field: Message<'_>, value: &'a mut String) -> El<'a, A> {
    message_in(p, p.ink, field, value)
}

/// [`message`] with the text color of what is around it, as in a dialog.
pub fn message_in<'a, A>(
    p: &'static Palette,
    ink: Color32,
    field: Message<'_>,
    value: &'a mut String,
) -> El<'a, A> {
    let Message {
        id,
        line,
        pad,
        tallest,
        ..
    } = field;
    let (name, hint) = (field.name.to_owned(), field.hint.to_owned());
    let kind = super::Type {
        size: field.size,
        line,
        ..Default::default()
    };
    super::flow(id.with("field"), move |ui: &mut egui::Ui| {
        let width = ui.max_rect().width();
        let room = (width - 2. * pad).max(1.);
        let height = kind.line_height();
        let shown = if value.is_empty() { &hint } else { &*value };
        let rows = super::typed_rows(ui.ctx(), &kind, shown, room);
        // The layout keeps whole points, so half a point more would make it
        // lay the page out again in every frame.
        let full = (rows as f32 * height + 2. * pad).ceil();
        let tall = full.min(tallest);
        let (place, _) = ui.allocate_exact_size(egui::vec2(width, tall), egui::Sense::hover());
        let mut lines = |ui: &mut egui::Ui, place: Rect| {
            // A press beside the words puts the cursor there too.
            let whole = ui.interact(place, id.with("around"), egui::Sense::click());
            if whole.clicked() {
                ui.memory_mut(|memory| memory.request_focus(id));
            }
            type_in(
                p,
                ink,
                ui,
                place.shrink(pad),
                id,
                value,
                &hint,
                &name,
                &kind,
                true,
            );
        };
        if full <= tallest {
            // The text may reach a part of a point beside its place. The
            // field keeps its height.
            let mut own = ui.new_child(egui::UiBuilder::new().max_rect(place));
            lines(&mut own, place);
            return;
        }
        let mut own = ui.new_child(egui::UiBuilder::new().max_rect(place));
        own.spacing_mut().scroll = egui::style::ScrollStyle::thin();
        egui::ScrollArea::vertical()
            .id_salt(id.with("scroll"))
            .auto_shrink(false)
            .show(&mut own, |ui| {
                let (place, _) =
                    ui.allocate_exact_size(egui::vec2(width, full), egui::Sense::hover());
                lines(ui, place);
            });
    })
    .grow()
}

#[allow(clippy::too_many_arguments)]
fn edit<'a, A>(
    p: &'static Palette,
    ink: Color32,
    id: egui::Id,
    name: &str,
    value: &'a mut String,
    hint: &str,
    size: f32,
    lines: bool,
) -> El<'a, A> {
    let (name, hint) = (name.to_owned(), hint.to_owned());
    let kind = super::Type {
        size,
        ..Default::default()
    };
    let height = kind.line_height();
    let el = widget(move |ui: &mut egui::Ui| {
        let area = ui.max_rect();
        type_in(p, ink, ui, area, id, value, &hint, &name, &kind, lines);
    });
    el.h(height).grow()
}

/// The text that someone types, with its lines where a browser has them.
#[allow(clippy::too_many_arguments)]
fn type_in(
    p: &'static Palette,
    ink: Color32,
    ui: &mut egui::Ui,
    area: Rect,
    id: egui::Id,
    value: &mut String,
    hint: &str,
    name: &str,
    kind: &super::Type,
    lines: bool,
) {
    let typed = super::text::Typed::new(ui.ctx(), kind, area, lines);
    let rect = typed.field(ui.ctx());
    if value.is_empty() && !hint.is_empty() {
        typed.hint(ui, hint, p.faint);
    }
    let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, width: f32| {
        typed.set(ui.ctx(), text.as_str(), width)
    };
    let edit = if lines {
        egui::TextEdit::multiline(value).desired_rows(1)
    } else {
        egui::TextEdit::singleline(value)
    };
    let edit = edit
        .id(id)
        .frame(false)
        .margin(egui::Margin::ZERO)
        .font(kind.font())
        .text_color(ink)
        .desired_width(rect.width())
        .layouter(&mut layouter);
    let around = ui.visuals().clone();
    super::entry::cursor(ui, id, ink);
    let response = ui.put(rect, edit);
    *ui.visuals_mut() = around;
    field_info(&response, name, value, hint);
}

/// Tells someone who can't see the field what it is called and what stands in
/// it. The field itself only knows its words.
pub fn field_info(response: &egui::Response, name: &str, value: &str, hint: &str) {
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::text_edit(response.enabled(), value, value, hint);
        info.label = Some(name.to_owned());
        info
    });
}

impl<A> El<'_, A> {
    /// `box-shadow: var(--t-shadow)`: it floats over the page.
    pub fn floating(self, p: &Palette) -> Self {
        if p.dark {
            self.shadow(0., 2., 3., 0., veil(Color32::BLACK, 0x22))
                .shadow(0., 18., 48., 0., veil(Color32::from_rgb(5, 8, 21), 0x55))
        } else {
            let ink = Color32::from_rgb(0x1e, 0x2d, 0x55);
            let far = Color32::from_rgb(0x18, 0x27, 0x4c);
            self.shadow(0., 1., 4., 0., veil(ink, 0x10))
                .shadow(0., 15., 48., 0., veil(far, 0x23))
        }
    }
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::{
        ui::{Density, probe::Probe},
        view::{block, colors, show_flow},
    };

    #[test]
    fn a_working_mark_takes_slow_steps_and_only_for_someone_who_sees_it() {
        use std::time::Duration;
        let wait = |motion: f32, focused: bool, top: f32| {
            let ctx = egui::Context::default();
            ctx.style_mut(|style| style.animation_time = motion);
            let frame = |time: f64| {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(400., 300.))),
                    time: Some(time),
                    focused,
                    ..Default::default()
                };
                ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let p = colors(ui);
                        let marks =
                            [0., 0.3].map(|phase| state_mark(p, State::Working, 16., phase));
                        let page: El<()> = block().kid(block().h(top)).kids(marks);
                        show_flow(ui, page);
                    });
                })
            };
            // egui asks for some frames of its own at first.
            for at in 1..5 {
                frame(f64::from(at));
            }
            frame(5.).viewport_output[&egui::ViewportId::ROOT].repaint_delay
        };
        let step = wait(0.2, true, 0.);
        assert!((30..50).contains(&step.as_millis()), "{step:?}");
        let rests = |wait: Duration| wait > Duration::from_secs(60);
        assert!(rests(wait(0.2, false, 0.)), "without the focus");
        assert!(rests(wait(0.2, true, 900.)), "out of sight");
        assert!(rests(wait(0., true, 0.)), "without motion");
    }

    #[test]
    fn a_field_says_its_name_and_the_words_in_it() {
        let show = |ui: &mut egui::Ui, title: &mut String, message: &mut String| {
            let p = colors(ui);
            let id = |name: &str| egui::Id::new(name);
            let line = input_in(p, p.ink, id("title"), "Title", title, "A short title", 14.);
            let field = Message {
                id: id("message"),
                name: "Message to Codex",
                hint: "Write a message",
                size: 14.,
                line: 1.5,
                pad: 4.,
                tallest: 200.,
            };
            let page: El<()> = block()
                .kid(line.w(300.))
                .kid(self::message(p, field, message));
            show_flow(ui, page);
        };
        let mut probe = Probe::new(Density::Touch);
        let (mut title, mut message) = ("web".to_owned(), String::new());
        probe.show(|ui| show(ui, &mut title, &mut message));
        assert_eq!(probe.value("Title"), Some("web"));
        assert_eq!(probe.value("Message to Codex"), Some(""));
        // Also in the frames in which someone writes.
        probe.write("Message to Codex", "Run the tests", |ui| {
            show(ui, &mut title, &mut message);
        });
        assert_eq!(probe.value("Message to Codex"), Some("Run the tests"));
        assert_eq!(probe.value("Title"), Some("web"));
    }
}
