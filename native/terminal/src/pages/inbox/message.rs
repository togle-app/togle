//! One message: what someone can do with it, its text, what Geni says about
//! it and the box to answer in.
use super::{super::route::note, cards, *};
use crate::view::Message as Lines;

pub struct Message {
    /// Its place in the list, from 0, and how many there are.
    pub place: usize,
    pub count: usize,
    pub subject: String,
    pub account: Account,
    /// Geni has a conversation about the message, or can start one. None when
    /// it can't.
    pub thread: Option<bool>,
    pub face: Face,
    pub name: String,
    pub time: String,
    pub line: Line,
    /// One entry for each paragraph.
    pub text: Vec<String>,
    /// The last paragraph is the name of who wrote it.
    pub signed: bool,
    /// What is wrong with it or its reply now.
    pub notices: Vec<Notice>,
    pub card: Option<Card>,
    /// A quiet line below the card.
    pub note: Option<(Symbol, String)>,
    pub reply: Option<Reply>,
    /// Whether it waits for later. None when it can't.
    pub snoozed: Option<bool>,
    pub handled: Option<bool>,
    pub task: Option<TaskLink>,
}

/// What stands below the name of who wrote it.
pub enum Line {
    To {
        address: String,
        details: Vec<(String, String)>,
        open: bool,
    },
    Channel(Source),
}

pub struct Notice {
    pub words: String,
    /// The words of each button and what it does.
    pub actions: Vec<(String, InboxAction)>,
}

pub enum Card {
    Said(Said),
    Release(Release),
    Times(Times),
    /// Why Geni says nothing about the message.
    Unavailable(String),
}

#[derive(Clone, PartialEq)]
pub enum TaskLink {
    Make,
    /// It is being made.
    Making,
    Open(String),
}

/// The box to answer in.
pub struct Reply {
    /// What someone does there, such as "Reply in #launch".
    pub target: String,
    /// The line above an open box, such as "To Maya Chen".
    pub to: String,
    pub hint: String,
    /// The words of its button, such as "Review reply".
    pub review: String,
    pub open: bool,
    pub drafting: Drafting,
}

/// What the agent can do for the text of a reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drafting {
    Ready,
    Busy,
    Off,
}

/// `<SharedSummary>`: all that a computer shares of a message.
pub struct Summary {
    pub account: Account,
    pub subject: String,
    /// Who wrote it, where, and when.
    pub meta: String,
    pub words: String,
    /// How to get the rest.
    pub note: String,
}

pub(super) fn message<'a>(
    p: &'static Palette,
    message: &'a Message,
    reply: &'a mut String,
    cursor: Cursor,
    room: Room,
) -> Vec<Part<'a>> {
    let scroller = block()
        .flexes(1., 1., 0.)
        .min_h(0.)
        .scroll()
        .id(("letter", &message.subject, &message.name))
        .kid(letter(p, message, room));
    let mut parts = vec![top(p, message, room), scroller];
    if let Some(answer) = &message.reply {
        parts.push(foot(p, message, answer, reply, cursor, room));
    }
    parts
}

/// A message of which only the summary is shared.
pub(super) fn summary<'a>(p: &'static Palette, one: &'a Summary, room: Room) -> Vec<Part<'a>> {
    let top = bar(p, room)
        .kid(account(p, &one.account, room.detail))
        .kid(space())
        .kid(
            row()
                .gap(5.)
                .px(12.5)
                .ink(p.muted)
                .kids([icon(Symbol::Lock, 14.), text("Summary only")]),
        )
        .kid_if(room.phone, || mobile_geni(p).on(InboxAction::Geni));
    let header = block().kids([
        title(p, &one.subject, room).mb(8.),
        small(p, &one.meta).px(12.5),
    ]);
    let page = sheet(room)
        .kid(header)
        .kid(paragraphs(std::slice::from_ref(&one.words), false, room))
        .kid(note(p, Symbol::Lock, &one.note));
    let scroller = block()
        .flexes(1., 1., 0.)
        .min_h(0.)
        .scroll()
        .id(("summary", &one.subject))
        .kid(middle(page, room));
    vec![top, scroller]
}

/// `.top` with its room but nothing to do.
fn bar<'a>(p: &'static Palette, room: Room) -> Part<'a> {
    let d = room.detail;
    let (gap, sides) = match d {
        _ if d <= 395. => (3., 8.),
        _ if d <= 660. => (3., 14.),
        _ => (4., 22.),
    };
    row()
        .gap(gap)
        .fixed()
        .min_h(if d <= 545. { 55. } else { 61. })
        .pad((10., sides))
        .border_b(1., p.line)
        .kid_if(room.narrow, || {
            tool(p, room, Symbol::Back, "Back to list", None).on(InboxAction::Back)
        })
}

pub(super) fn plain_top<'a>(p: &'static Palette, room: Room) -> Part<'a> {
    bar(p, room)
        .kid(small(p, "Inbox").grow())
        .kid_if(room.phone, || mobile_geni(p).on(InboxAction::Geni))
}

/// A button of `.top`. A narrow one shows only its icon.
fn tool<'a>(
    p: &'static Palette,
    room: Room,
    symbol: Symbol,
    label: &str,
    words: Option<&str>,
) -> Part<'a> {
    let d = room.detail;
    let slim = d <= 545.;
    let size = if slim { 18. } else { 16. };
    if let Some(words) = words.filter(|_| !slim && !room.narrow) {
        return btn_with(p, Look::Plain, symbol, words)
            .ink(p.muted)
            .weight(505)
            .when(d <= 660., |el| el.pad((7., 8.)))
            .label(label)
            .tip(label);
    }
    let (width, height) = match room {
        _ if room.narrow && words.is_none() && room.window.x <= 380. => (33., 40.),
        _ if room.narrow => (38., 40.),
        _ if slim => (34., 34.),
        _ if d <= 660. => (29., 32.),
        _ => (32., 32.),
    };
    btn_icon(p, Look::Plain, symbol, size, label)
        .w(width)
        .min_h(height)
}

fn top<'a>(p: &'static Palette, message: &'a Message, room: Room) -> Part<'a> {
    let d = room.detail;
    let tool = |symbol, label: &str, words| tool(p, room, symbol, label, words);
    let snooze = message.snoozed.map(|snoozed| {
        let label = if snoozed { "Unsnooze" } else { "Snooze" };
        tool(Symbol::Clock, label, None).on(InboxAction::Snooze)
    });
    let task = message.task.as_ref().map(|task| {
        let (symbol, words) = match task {
            TaskLink::Open(_) => (Symbol::Tasks, "Open task"),
            _ => (Symbol::AddTask, "Make task"),
        };
        tool(symbol, words, Some(words))
            .disabled(*task == TaskLink::Making)
            .on(InboxAction::Task)
    });
    let handle = message.handled.map(|handled| {
        let (symbol, label, words) = if handled {
            (Symbol::Retry, "Return to Priority", "Reopen")
        } else {
            (Symbol::CheckCircle, "Mark handled", "Mark handled")
        };
        tool(symbol, label, Some(words)).on(InboxAction::Handle)
    });
    let count = format!("{} of {}", message.place + 1, message.count);
    let (size, side) = if d <= 660. { (11.5, 3.) } else { (12., 6.) };
    bar(p, room)
        .maybe(snooze)
        .maybe(task)
        .maybe(handle)
        .kid(space())
        .kid_if(message.count > 0 && d > 545., || {
            time(p, count).px(size).m((0., side))
        })
        .kid_if(message.count > 0, || {
            tool(Symbol::Left, "Previous message", None)
                .disabled(message.place == 0)
                .on(InboxAction::Step(-1))
        })
        .kid_if(message.count > 0, || {
            tool(Symbol::Right, "Next message", None)
                .disabled(message.place + 1 >= message.count)
                .on(InboxAction::Step(1))
        })
        .kid_if(room.phone, || mobile_geni(p).on(InboxAction::Geni))
}

/// The widest that a message gets.
fn widest(room: Room) -> f32 {
    if room.window.x >= 1780. { 938. } else { 857. }
}

/// `margin: 0 auto` for a box that is as wide as it can be.
fn middle<'a>(el: Part<'a>, room: Room) -> Part<'a> {
    el.wide().max_w(widest(room)).css(|css| {
        css.margin.left = taffy::prelude::auto();
        css.margin.right = taffy::prelude::auto();
    })
}

/// The page of a `.letter` with its room.
fn sheet<'a>(room: Room) -> Part<'a> {
    let d = room.detail;
    let cq = d / 100.;
    let (mut top, sides, mut bottom) = match d {
        _ if d <= 395. => (18., 16., 18.),
        _ if d <= 545. => (22., 20., 19.),
        _ if d <= 660. => (27., 28., 24.),
        _ => (clamp(26., 4.7 * cq, 56.), clamp(26., 7. * cq, 77.), 28.),
    };
    if room.window.x >= 1780. {
        top = 50.;
    }
    if room.low && !room.narrow {
        (top, bottom) = (22., 15.);
    }
    block().pad((top, sides, bottom)).px(15.)
}

/// `.letter`.
fn letter<'a>(p: &'static Palette, message: &'a Message, room: Room) -> Part<'a> {
    let details = match &message.line {
        Line::To { details, open, .. } if *open => Some(details),
        _ => None,
    };
    let header = block()
        .kids([subject(p, message, room), from(p, message, room)])
        .maybe(details.map(|details| sender(p, details)));
    let mut page = sheet(room).kid(header);
    if message.text.is_empty() {
        page = page.kid(block().h(if room.low || room.narrow { 18. } else { 27. }));
    } else {
        page = page.kid(paragraphs(&message.text, message.signed, room));
    }
    page = page.kids(message.notices.iter().map(|notice| warned(p, notice, room)));
    page = match &message.card {
        Some(Card::Said(said)) => page.kid(cards::said(p, said, room)),
        Some(Card::Release(release)) => page.kid(cards::release(p, release, room)),
        Some(Card::Times(one)) => page.kid(cards::times_in(p, one, room)),
        Some(Card::Unavailable(words)) => page.kid(para(words).px(12.5).line(1.5).ink(p.muted)),
        None => page,
    };
    page = page.maybe(
        message
            .note
            .as_ref()
            .map(|(symbol, words)| note(p, *symbol, words).mt(16.)),
    );
    middle(page, room)
}

/// The size of the words of a subject.
fn title<'a>(p: &'static Palette, words: &str, room: Room) -> Part<'a> {
    let d = room.detail;
    let size = match d {
        _ if d <= 350. => 22.,
        _ if d <= 395. => 23.,
        _ if d <= 545. => 25.,
        _ if d <= 660. => 26.,
        _ => clamp(24., 0.0385 * d, 32.),
    };
    h1(p, words)
        .font(size, 640)
        .spacing(-0.82)
        .line(1.2)
        .words(Wrap::Pretty)
        .min_w(0.)
}

/// The account beside a subject or at the top.
fn account<'a>(p: &'static Palette, account: &Account, d: f32) -> Part<'a> {
    let badge = badge(p, account.color, &account.name)
        .border(1., p.line)
        .radius(7.)
        .fill(p.raised)
        .weight(520);
    if d <= 395. {
        badge.px(10.5).pad((2., 6.))
    } else {
        badge.px(11.5).pad((3., 9.))
    }
}

fn subject<'a>(p: &'static Palette, message: &'a Message, room: Room) -> Part<'a> {
    let d = room.detail;
    let (row_gap, below) = match d {
        _ if room.narrow => (3., 13.),
        _ if d <= 545. => (9., 21.),
        _ if room.low => (5., 16.),
        _ => (5., 27.),
    };
    row()
        .wrap()
        .gaps(row_gap, 9.)
        .mb(below)
        .kids([
            title(p, &message.subject, room),
            account(p, &message.account, d),
        ])
        .maybe(message.thread.map(|linked| thread(p, linked)))
}

/// `.thread-link`: Geni's conversation about the message.
fn thread<'a>(p: &'static Palette, linked: bool) -> Part<'a> {
    let (words, label) = if linked {
        ("Geni conversation", "Open Geni conversation")
    } else {
        ("Ask about thread", "Ask Geni here")
    };
    press(p)
        .gap(5.)
        .pad((4., 7.))
        .radius(8.)
        .px(12.)
        .ink(p.accent)
        .nowrap()
        .hover(|skin| skin.fill = p.tint)
        .kids([orb(20.), text(words), icon(Symbol::ArrowNe, 13.)])
        .label(label)
        .on(InboxAction::Thread)
}

fn from<'a>(p: &'static Palette, message: &'a Message, room: Room) -> Part<'a> {
    let d = room.detail;
    let size = if d <= 545. { 11.5 } else { 12.5 };
    let line = match &message.line {
        Line::To { address, .. } => press(p)
            .font(size, 450)
            .line(1.45)
            .ink(p.muted)
            .gap(5.)
            .mt(2.)
            .max_w_part(1.)
            .justify(JustifyContent::FLEX_START)
            .hover(|skin| {
                skin.ink(p.accent);
            })
            .kids([text(format!("to {address}")), icon(Symbol::Chevron, 13.)])
            .on(InboxAction::Details),
        Line::Channel(source) => inline()
            .font(12., 450)
            .ink(p.muted)
            .mt(4.)
            .kids([icon(source.symbol, 15.), text(&source.words)]),
    };
    row()
        .gap(if d <= 545. { 9. } else { 12. })
        .kid(face(p, &message.face, 42.))
        .kid(
            block()
                .grow()
                .when(d <= 395., |el| el.max_w_part(0.65))
                .kids([strong(p, &message.name).px(15.), line]),
        )
        .kid(time(p, &message.time).px(size))
        .kid_if(message.reply.is_some() && d > 395., || {
            btn_icon(p, Look::Plain, Symbol::Reply, 16., "Reply").on(InboxAction::Reply)
        })
}

/// `.sender-details`.
fn sender<'a>(p: &'static Palette, details: &'a [(String, String)]) -> Part<'a> {
    let lines = details.iter().map(|(name, value)| {
        // One space of the text follows the room after the name.
        flex().kids([strong(p, name).fixed().mr(5. + 3.66), text(value).min_w(0.)])
    });
    block()
        .mt(13.)
        .pad((12., 14.))
        .radius(10.)
        .fill(p.raised)
        .px(13.)
        .line(1.8)
        .ink(p.muted)
        .kids(lines)
}

/// `.lettertext`. The last paragraph is maybe the name of who wrote it.
fn paragraphs<'a>(all: &'a [String], signed: bool, room: Room) -> Part<'a> {
    let d = room.detail;
    let size = match d {
        _ if room.window.x >= 1780. => 16.,
        _ if d <= 395. => 14.,
        _ if d <= 660. => 14.5,
        _ => 15.,
    };
    let (top, bottom, between) = match d {
        _ if room.narrow => (15., 18., 10.),
        _ if d <= 545. => (20., 24., if room.low { 9. } else { 15. }),
        _ if room.low => (16., 19., 9.),
        _ => (27., 30., 15.),
    };
    let line = match d {
        _ if d <= 545. => 1.58,
        _ if room.low => 1.54,
        _ => 1.65,
    };
    let last = all.len().saturating_sub(1);
    block()
        .m((top, 0., bottom))
        .font(size, 425)
        .line(line)
        .spacing(-0.06)
        .kids(all.iter().enumerate().map(|(index, words)| {
            let name = signed && index == last;
            text(words)
                .mb(between)
                .when(name, |el| el.mt(-between))
                .selectable()
        }))
}

/// `.warning`: what is wrong, with the buttons that help.
fn warned<'a>(p: &'static Palette, notice: &'a Notice, room: Room) -> Part<'a> {
    // On a phone, two buttons beside the words leave no room for them. They go
    // below when the words need more than this.
    let least = match room.narrow && notice.actions.len() > 1 {
        true => 220.,
        false => 0.,
    };
    let actions = notice
        .actions
        .iter()
        .map(|(words, action)| btn(p, Look::Text, words).ink(p.warn).on(action.clone()));
    row()
        .wrap()
        .mb(16.)
        .pad(12.)
        .radius(9.)
        .fill(p.warn_bg)
        .ink(p.warn)
        .px(13.)
        .line(1.55)
        .kid(icon(Symbol::Alert, 16.))
        .kid(
            text(&notice.words)
                .grow()
                .when(least > 0., |el| el.flexes(1., 1., least)),
        )
        .kids(actions)
}

/// `.draft-geni`: lets Geni write.
fn draft_with<'a>(
    p: &'static Palette,
    reply: &Reply,
    words: &'static str,
    room: Room,
) -> Option<Part<'a>> {
    let d = room.detail;
    let (size, sides) = match d {
        _ if d <= 395. => (12., 4.),
        _ if d <= 545. => (12.5, 4.),
        _ => (13., 8.),
    };
    let busy = reply.drafting == Drafting::Busy;
    let mark = if busy {
        state_mark(p, State::Working, 19., 0.)
    } else {
        orb(if d <= 350. { 15. } else { 19. })
    };
    let button = press(p)
        .font(size, 550)
        .pad((6., sides))
        .gap(6.)
        .ink(p.accent)
        .nowrap()
        .no_shrink()
        .hover(|skin| skin.fill = p.tint)
        .kids([mark, text(if busy { "Writing…" } else { words })])
        .on(InboxAction::Draft);
    (reply.drafting != Drafting::Off).then(|| {
        if busy {
            button.disabled(true).opacity(1.)
        } else {
            button
        }
    })
}

/// `.reply-foot` with the `.replybox`.
fn foot<'a>(
    p: &'static Palette,
    message: &'a Message,
    reply: &'a Reply,
    value: &'a mut String,
    cursor: Cursor,
    room: Room,
) -> Part<'a> {
    let d = room.detail;
    let (top, sides, bottom) = match d {
        _ if d <= 545. => (9., 16., 15.),
        _ if d <= 660. => (8., 28., 21.),
        _ => {
            let sides = clamp(25., 0.07 * d, 77.);
            if room.low {
                (9., sides, 14.)
            } else {
                (13., sides, 25.)
            }
        }
    };
    let gap = if d <= 395. { 5. } else { 9. };
    let blank = value.trim().is_empty();
    let open = reply.open || !value.is_empty();
    let lines = Lines {
        id: reply_id(),
        name: &reply.target,
        hint: &reply.hint,
        size: if d <= 395. { 13. } else { 14. },
        line: 1.55,
        pad: 5.,
        tallest: 0.23 * room.window.y,
    };
    let field = crate::view::message(p, lines, value);
    let inside = if open {
        let to = row()
            .gap(gap)
            .pad((0., 0., 7.))
            .border_b(1., p.line)
            .px(12.5)
            .kids([
                icon(Symbol::Reply, 15.),
                text(&reply.to).ellipsis(),
                space(),
                badge(p, message.account.color, &message.account.name).fixed(),
                btn_icon(p, Look::Plain, Symbol::Trash, 16., "Discard draft")
                    .on(InboxAction::Discard),
            ]);
        let words = if blank {
            "Draft with Geni"
        } else {
            "Improve draft"
        };
        let next = btn_of(
            p,
            Look::Primary,
            [text(&reply.review), icon(Symbol::ArrowRight, 14.)],
        )
        .when(d <= 395., |el| el.px(12.).pad((7., 8.)))
        .disabled(blank)
        .on(InboxAction::Review);
        let tools = row()
            .gap(gap)
            .pad((6., 0., 0.))
            .maybe(draft_with(p, reply, words, room))
            .kids([space(), next]);
        // A press below the last line goes on writing there.
        let room = row()
            .min_h(62.)
            .align(AlignItems::START)
            .sense(egui::Sense::click())
            .id("reply-room")
            .kid(field);
        block().pad((10., 14.)).kids([to, room, tools])
    } else {
        let pad = if d <= 545. { (8., 10.) } else { (9., 13.) };
        block().pad(pad).kid(
            row()
                .gap(gap)
                .kid_if(d > 350., || icon(Symbol::Reply, 17.))
                .kid(field)
                .maybe(draft_with(p, reply, "Draft with Geni", room)),
        )
    };
    let edge = if cursor.reply { p.accent } else { p.border };
    let framed = inside
        .min_h(52.)
        .fill(p.raised)
        .border(1., edge)
        .radius(15.)
        .shadow(0., 4., 12., 0., veil(Color32::BLACK, 0x09))
        .ink(p.muted);
    middle(block().fixed().pad((top, sides, bottom)).kid(framed), room)
}
