//! The chat of a Geni session: its goal, what its agents reported, what was
//! asked and sent, and the field for the next question.
use super::{
    Chat, Composer, Item, Part, QUESTION, Receipt, Report, Room, Said, Standing, TO, TeamAction,
    Turn, linked,
};
use crate::{
    theme::Palette,
    ui::Symbol,
    view::{self, *},
};
use egui::{Sense, WidgetType};
use taffy::prelude::{AlignItems, AlignSelf, JustifyContent, fr, length, minmax};

/// The chat with the linked sessions beside it, or one of them in a narrow
/// window.
pub(super) fn layout<'a>(
    p: &'static Palette,
    chat: &Chat,
    composer: Composer<'a>,
    room: Room,
) -> Part<'a> {
    let list = || {
        block()
            .id("team-members")
            .scrolls(Scroll::default())
            .min_h(0.)
            .kid(linked::column(p, chat, room))
    };
    if !room.wide() && chat.list {
        return col().grow().align(AlignItems::STRETCH).kid(list().grow());
    }
    let shown = room.wide() && chat.list;
    let beside = shown.then(|| list().border_l(1., p.line).fill(mix(p.list, p.paper, 0.74)));
    let columns = if shown {
        let side = clamp(256., room.part(28.), 324.);
        grid([minmax(length(0.), fr(1.)), length(side)])
    } else {
        grid([minmax(length(0.), fr(1.))])
    };
    columns
        .grow()
        .css(|css| css.grid_template_rows = vec![minmax(length(0.), fr(1.))])
        .kid(
            col()
                .min_h(0.)
                .align(AlignItems::STRETCH)
                .kids([history(p, chat, room), self::composer(p, composer, room)]),
        )
        .maybe(beside)
}

/// The widest that the text and the field get, with the room beside them.
const WIDEST: f32 = 788.;

/// The room beside the text: above, at the sides and below.
fn sides(room: Room) -> f32 {
    if room.width <= 490. {
        15.
    } else {
        clamp(18., room.part(3.15), 42.)
    }
}

fn history<'a>(p: &'static Palette, chat: &Chat, room: Room) -> Part<'a> {
    let small = room.width <= 490.;
    let around = sides(room);
    let pad = match (room.short(), small) {
        (false, false) => (around, around, 16., around),
        (false, true) => (12., around, 12., around),
        (true, false) => (13., around, 8., around),
        (true, true) => (8., around, 8., around),
    };
    let turns = chat
        .turns
        .iter()
        .map(|turn| self::turn(p, chat, turn, room));
    block()
        .grow()
        .id(("team-chat", &chat.key))
        .scrolls(Scroll {
            stick: !chat.turns.is_empty(),
            ..Default::default()
        })
        .kid(
            block()
                .max_w(WIDEST)
                .centered()
                .pad(pad)
                .kids([intro(p, chat, room), answer(p, chat, room)])
                .kid_if(chat.earlier, || {
                    view::earlier(p, "messages", false, room.narrow, TeamAction::Earlier).mb(16.)
                })
                .kids(turns),
        )
}

fn intro<'a>(p: &'static Palette, chat: &Chat, room: Room) -> Part<'a> {
    let small_page = room.width <= 490.;
    let ink = if chat.standing.works() { p.ok } else { p.warn };
    let pill = row().gap(7.).font(12.5, 565).ink(ink).nowrap().kids([
        block().square(7.).fixed().radius(3.5).fill(ink),
        text(chat.standing.name()),
    ]);
    let count = match chat.computers {
        1 => "1 computer".to_owned(),
        count => format!("{count} computers"),
    };
    let paused = chat.standing == Standing::Paused;
    let (words, action) = if paused {
        ("Resume", TeamAction::Resume)
    } else {
        ("Pause", TeamAction::Pause)
    };
    let size = match (room.short(), small_page) {
        (true, _) => clamp(18., room.part(2.), 23.),
        (_, true) => 20.,
        _ => clamp(21., room.part(2.6), 30.),
    };
    let title = h1(p, &chat.purpose)
        .font(size, 610)
        .line(1.25)
        .spacing(-0.5)
        .mt(if room.short() { 5. } else { 8. })
        .words(Wrap::Pretty)
        .selectable()
        .when(!room.short(), |el| el.max_w(31. * size));
    block()
        .mb(match (room.short(), small_page) {
            (true, true) => 11.,
            (true, false) => 14.,
            (false, true) => 17.,
            (false, false) => 26.,
        })
        .kid(
            row()
                .wrap()
                .kids([pill, small(p, count).nowrap(), space()])
                .kid(btn(p, Look::Quiet, words).disabled(!chat.pauses).on(action)),
        )
        .kid(title)
        .maybe(origin(p, chat))
}

/// What the agent did before it became a Geni session.
fn origin<'a>(p: &'static Palette, chat: &Chat) -> Option<Part<'a>> {
    let origin = chat.origin.as_ref()?;
    let arrow = if origin.open {
        Symbol::Up
    } else {
        Symbol::Chevron
    };
    let title = press(p)
        .gap(7.)
        .px(12.5)
        .ink(p.accent)
        .weight(440)
        .line(1.6)
        .max_w_part(1.)
        .kids([
            icon(Symbol::Terminal, 15.),
            text(format!("Original session · {}", origin.title)).ellipsis(),
            icon(arrow, 14.),
        ])
        .selected(origin.open)
        .on(TeamAction::Origin);
    let el = block().mt(12.).px(13.).line(1.6).kid(flex().kid(title));
    if !origin.open {
        return Some(el);
    }
    let lines = origin.lines.iter().enumerate().map(|(index, line)| {
        let ink = if index == 0 { p.muted } else { p.body };
        text(line).ink(ink).m((8., 0., 4.)).selectable()
    });
    let history = btn_with(p, Look::Text, Symbol::Terminal, "Terminal history");
    Some(
        el.kids(lines)
            .kid(flex().kid(history.on(TeamAction::History))),
    )
}

/// Whose words follow.
fn speaker<'a>(p: &'static Palette, chat: &Chat) -> Part<'a> {
    row().gap(8.).ink(p.ink).kids([
        orb(23.),
        text("Geni").font(12.5, 605),
        small(p, &chat.agent).weight(460).ellipsis(),
    ])
}

/// A sentence of Geni.
fn sentence<'a>(words: &str, room: Room) -> Part<'a> {
    let small = room.width <= 490.;
    let (size, margin) = match (room.short(), small) {
        (true, true) => (13., (5., 0., 8.)),
        (true, false) => (14., (7., 0., 10.)),
        (false, true) => (14., (10., 0., 14.)),
        (false, false) => (14.5, (10., 0., 14.)),
    };
    text(words).px(size).line(1.6).m(margin).selectable()
}

/// What the session shows without a question.
fn answer<'a>(p: &'static Palette, chat: &Chat, room: Room) -> Part<'a> {
    let press = |symbol, words: &str| {
        btn_with(p, Look::Text, symbol, words)
            .mt(if room.short() { 4. } else { 8. })
            .ml(-7.)
    };
    let choose = || press(Symbol::Plus, "Choose linked sessions").on(TeamAction::Manage);
    let plan = chat.plan.as_ref().map(|words| {
        press(Symbol::Branch, words)
            .kid(icon(Symbol::ArrowRight, 14.))
            .on(TeamAction::Plan)
    });
    block()
        .kid(speaker(p, chat))
        .kid(sentence(&chat.summary, room))
        .maybe(chat.reports.as_ref().map(|reports| {
            let rows = reports.iter().map(|one| report(p, one, room));
            boxed(p, rows, room)
        }))
        .kid(
            flex()
                .wrap()
                .kid_if(chat.members.is_empty() && chat.manages, choose)
                .maybe(plan),
        )
}

/// The box around what several agents did.
fn boxed<'a>(
    p: &'static Palette,
    rows: impl IntoIterator<Item = Part<'a>>,
    room: Room,
) -> Part<'a> {
    let pad = match (room.short(), room.width <= 490.) {
        (true, true) => (8., 11.),
        (true, false) => (10., 14.),
        (false, true) => (12., 12.),
        (false, false) => (14., 17.),
    };
    let rows = rows.into_iter().enumerate();
    col()
        .align(AlignItems::STRETCH)
        .fill(p.raised.gamma_multiply(0.52))
        .border(1., p.line)
        .radius(14.)
        .kids(rows.map(|(index, row)| row.pad(pad).when(index > 0, |el| el.border_t(1., p.line))))
}

/// The agent over what it did, and the way to its terminal.
fn heading<'a>(
    p: &'static Palette,
    (key, mark, title, computer): (&str, crate::ui::AgentMark, &str, &str),
    room: Room,
    passes: bool,
) -> Part<'a> {
    let narrow = room.width <= 490.;
    let gap = if narrow { 6. } else { 9. };
    let computer = small(p, computer).nowrap().to_end().when(passes, |el| {
        el.px(match room.width {
            ..=320. => 10.,
            ..=490. => 11.,
            _ => 12.,
        })
    });
    let open = press(p)
        .css(|css| css.justify_self = None)
        .grow()
        .gap(gap)
        .justify(JustifyContent::FLEX_START)
        .ink(p.ink)
        .px(13.5)
        .hover(|skin| skin.ink = Some(p.accent))
        .kids([
            tool_mark(p, mark, 16.),
            text(title).weight(610).ellipsis(),
            computer,
        ])
        .kid_if(!(narrow && passes), || {
            icon(Symbol::ArrowNe, 14.).ink(p.muted)
        })
        .label(format!("Open {title} terminal"))
        .on(TeamAction::Terminal(key.to_owned()));
    let hand = || {
        let arrow = (room.width > 320.).then(|| icon(Symbol::ArrowRight, 13.));
        let el = btn_of(
            p,
            Look::Text,
            [Some(text("Hand off")), arrow].into_iter().flatten(),
        );
        let el = el.min_h(24.);
        let el = if narrow {
            el.pad(2.).px(11.5).gap(3.)
        } else {
            el.pad((3., 6.)).px(12.).gap(4.).ml(3.)
        };
        el.label(format!("Hand off {title} result"))
            .on(TeamAction::HandOff(key.to_owned()))
    };
    row().gap(gap).kid(open).kid_if(passes, hand)
}

fn words<'a>(line: &str, room: Room) -> Part<'a> {
    let el = text(line).selectable();
    if room.short() && room.width <= 490. {
        el.px(13.).line(1.45).mt(4.)
    } else {
        el.px(13.5).line(1.55).mt(6.)
    }
}

fn report<'a>(p: &'static Palette, one: &Report, room: Room) -> Part<'a> {
    let about = (
        one.key.as_str(),
        one.mark,
        one.title.as_str(),
        one.computer.as_str(),
    );
    block()
        .kid(heading(p, about, room, one.passes))
        .kid(words(&one.text, room))
}

fn turn<'a>(p: &'static Palette, chat: &Chat, turn: &Turn, room: Room) -> Part<'a> {
    let question = flex().m((24., 0., 18.)).justify(JustifyContent::END).kid(
        block()
            .pad((11., 16.))
            .radii([16., 16., 4., 16.])
            .max_w_part(0.88)
            .fill(p.tint)
            .kid(text(&turn.asked).selectable()),
    );
    let items = turn.items.iter().map(|one| item(p, &turn.key, one, room));
    block().id(("team-turn", &turn.key)).kid(question).kid(
        block()
            .kid(speaker(p, chat))
            .maybe(turn.summary.as_ref().map(|words| sentence(words, room)))
            .kid(boxed(p, items, room)),
    )
}

fn item<'a>(p: &'static Palette, turn: &str, one: &Item, room: Room) -> Part<'a> {
    let about = (
        one.key.as_str(),
        one.mark,
        one.title.as_str(),
        one.computer.as_str(),
    );
    let el = block().kid(heading(p, about, room, false));
    let (sent, receipt, why) = match &one.said {
        Said::Report(line) => return el.kid(words(line, room)),
        Said::Sent(sent, receipt) => (sent, *receipt, None),
        Said::Refused(sent, why) => (sent, None, Some(why)),
    };
    let quote = words(sent, room)
        .ink(p.muted)
        .m((11., 0.))
        .pad((0., 0., 0., 12.))
        .border_l(2., p.accent_line);
    el.kid(quote)
        .maybe(receipt.map(|receipt| self::receipt(p, turn, one, receipt)))
        .maybe(why.map(|why| {
            row()
                .wrap()
                .gaps(3., 8.)
                .font(12., 440)
                .line(1.5)
                .ink(p.muted)
                .kids([text("Not sent").weight(600).ink(p.warn), text(why)])
        }))
}

fn receipt<'a>(p: &'static Palette, turn: &str, one: &Item, receipt: Receipt) -> Part<'a> {
    let (title, words) = match receipt {
        Receipt::Sending => ("Sending", "On its way to the agent."),
        Receipt::Received => ("Received", "Confirmed in the agent’s history."),
        Receipt::Queued => ("Queued", "Waiting for the current turn to finish."),
        Receipt::Unconfirmed => (
            "Delivery unconfirmed",
            "Check this terminal before trying again. Togle won’t resend the message.",
        ),
    };
    let unsure = receipt == Receipt::Unconfirmed;
    row()
        .wrap()
        .gaps(3., 8.)
        .font(12., 440)
        .line(1.5)
        .ink(p.muted)
        .kids([
            text(title)
                .weight(600)
                .ink(if unsure { p.warn } else { p.ink }),
            text(words),
        ])
        .kid_if(unsure, || {
            btn(p, Look::Text, "Dismiss")
                .min_h(24.)
                .pad((1., 0.))
                .px(12.)
                .label(format!("Dismiss the note about {}", one.title))
                .on(TeamAction::Dismiss(turn.to_owned(), one.key.clone()))
        })
}

fn composer<'a>(p: &'static Palette, field: Composer<'a>, room: Room) -> Part<'a> {
    let small = room.width <= 490.;
    let around = sides(room);
    let pad = match (room.short(), small) {
        (true, _) => (8., around, 13., around),
        (false, true) => (12., around, 12., around),
        (false, false) => (12., around, clamp(18., room.part(2.4), 30.), around),
    };
    let quick = |symbol, words: &str| {
        let shown = (room.width > 320.).then(|| icon(symbol, 16.));
        let el = btn_of(p, Look::Outline, shown.into_iter().chain([text(words)]));
        let el = el.radius(18.).min_h(32.).weight(520);
        match room.width {
            ..=320. => el.pad((7., 7.)).px(11.5),
            ..=490. => el.pad((7., 9.)).px(12.).gap(5.),
            _ => el.px(12.5),
        }
    };
    let quick = row()
        .wrap()
        .gap(if small { 6. } else { 8. })
        .mb(match (room.short(), small) {
            (true, true) => 6.,
            (true, false) => 8.,
            _ => 11.,
        })
        .kids([
            quick(Symbol::Retry, "Check progress")
                .disabled(!field.asks)
                .on(TeamAction::Check),
            quick(Symbol::Branch, "Assign work")
                .disabled(!field.messages)
                .on(TeamAction::Assign),
        ]);
    block().fixed().kid(
        block()
            .max_w(WIDEST)
            .centered()
            .pad(pad)
            .kids([quick, input(p, field, room)]),
    )
}

fn input<'a>(p: &'static Palette, field: Composer<'a>, room: Room) -> Part<'a> {
    let small = room.width <= 490.;
    let written = !field.text.trim().is_empty();
    let hint = match () {
        () if field.alone => "No accessible children…",
        () if !field.messages => "Ask about progress…",
        () => "Ask Geni or assign work…",
    };
    // One line is enough for the hint in a low window.
    let tall = match (room.short() && field.text.is_empty(), small) {
        (true, true) => 22.,
        (true, false) => 27.,
        (false, true) => 43.,
        (false, false) => 52.,
    };
    let review = written && field.messages;
    let words = if field.one {
        "Review message"
    } else {
        "Review messages"
    };
    let foot = row()
        .gap(if small { 4. } else { 7. })
        .pad((0., 0., 0., 3.))
        .kid(to(p, &field, review && !field.work))
        .kid(space())
        .kid_if(review, || {
            let look = if field.work {
                Look::Primary
            } else {
                Look::Text
            };
            btn(p, look, words)
                .when(small && !field.work, |el| el.px(12.))
                .on(TeamAction::Review)
        })
        .kid_if(field.work && !field.messages, || {
            self::small(p, "Read only").ellipsis()
        })
        .kid_if(!(field.work && field.messages), || {
            let ready = written && field.asks && !field.work;
            btn_send(p, "Ask coordinator", ready).on(TeamAction::Ask)
        });
    let text = entry(
        p,
        Entry {
            id: field.id,
            name: "Ask this Geni session".to_owned(),
            hint: hint.to_owned(),
            text: field.text,
            size: if small { 13.5 } else { 14. },
            ink: p.body,
            lines: true,
            secret: false,
            limit: QUESTION,
        },
    );
    let edge = if field.focused { p.accent } else { p.border };
    let pad = match (room.short(), small) {
        (true, true) => (8., 10.),
        (true, false) => (10., 12.),
        (false, true) => (10., 10.),
        (false, false) => (12., 12.),
    };
    col()
        .align(AlignItems::STRETCH)
        .pad(pad)
        .radius(16.)
        .fill(p.field)
        .border(1., edge)
        .when(field.focused, |el| el.shadow(0., 0., 0., 3., p.glow))
        .kid(
            flex()
                .align(AlignItems::STRETCH)
                .h(tall)
                .fixed()
                .pad((1., 3., 0.))
                .mb(6.)
                .kid(text)
                .when(!field.asks, |el| el.disabled(true).opacity(1.)),
        )
        .kid(foot)
}

/// Who the question is for.
fn to<'a>(p: &'static Palette, field: &Composer, beside: bool) -> Part<'a> {
    inline()
        .font(12., 440)
        .line(1.48)
        .pad((7., 0.))
        .ink(p.muted)
        .max_w_part(if beside { 0.44 } else { 0.62 })
        .align_self(AlignSelf::CENTER)
        .radius(6.)
        .hover(|skin| skin.ink = Some(p.accent))
        .kids([
            icon(Symbol::Branch, 15.),
            text(&field.to).ellipsis(),
            icon(Symbol::Chevron, 13.),
        ])
        .role(WidgetType::ComboBox)
        .label(format!("Address agents: {}", field.to))
        .sense(Sense::click())
        .id(TO)
}
