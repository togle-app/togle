//! The list of messages with its filters.
use super::*;
use crate::pages::accounts::{Area, manage_button};

/// The views of the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mailbox {
    #[default]
    Priority,
    All,
    Later,
    Handled,
}

pub struct List {
    /// The search has the place of the filters.
    pub searching: bool,
    pub accounts: Filter,
    pub sources: Filter,
    /// Geni shows the conversation about everything in the Inbox.
    pub managing: bool,
    pub mailbox: Mailbox,
    /// Someone can write a new message.
    pub compose: bool,
    /// What keeps an agent from an account, one line for each.
    pub trouble: Vec<String>,
    /// The buttons of the line at the same place, for a failed check.
    pub recovery: Vec<Option<Recovery>>,
    pub groups: Vec<Group>,
    /// Shows when there are no groups.
    pub nothing: Option<Nothing>,
    /// No agent can read what the list is limited to.
    pub nobody: Option<Connect>,
    /// Geni can sum the messages up.
    pub summary: bool,
}

/// One of several choices. The first one stands for all of them.
pub struct Filter {
    pub options: Vec<String>,
    pub chosen: usize,
}

/// What it says instead of messages.
pub struct Nothing {
    pub title: String,
    pub words: String,
    /// The words of a button and what it does.
    pub offer: Option<(String, InboxAction)>,
}

pub struct Group {
    pub title: String,
    pub rows: Vec<Row>,
}

pub struct Row {
    pub key: String,
    pub face: Face,
    pub name: String,
    pub time: String,
    pub unread: bool,
    pub selected: bool,
    pub subject: String,
    /// A word before the text that says whose it is, such as "Draft".
    pub draft: bool,
    pub words: String,
    pub account: Account,
    pub source: Source,
    /// What happened with it, or when it is due.
    pub mark: Option<(Symbol, String)>,
}

/// Where a message comes from.
#[derive(Clone, PartialEq)]
pub struct Source {
    pub symbol: Symbol,
    pub words: String,
}

pub(super) fn list<'a>(
    p: &'static Palette,
    list: &'a List,
    search: &'a mut String,
    cursor: Cursor,
    room: Room,
) -> Part<'a> {
    let mut rows = block()
        .flexes(1., 1., 0.)
        .min_h(0.)
        .scroll()
        .id("inbox-list");
    for (index, words) in list.trouble.iter().enumerate() {
        rows = rows.kid(trouble(p, words).on(InboxAction::Trouble(index)));
        if let Some(Some(one)) = list.recovery.get(index) {
            let buttons = recover::buttons(p, one, InboxAction::Recover);
            rows = rows.kid(buttons.m((8., 12., 0.)));
        }
    }
    if let Some(page) = &list.nobody {
        rows = rows.kid(match room.narrow {
            true => start::connect(p, page, room),
            false => nobody(p, page),
        });
    } else if let Some(empty) = &list.nothing {
        rows = rows.kid(nothing(p, empty));
    }
    rows = rows.kids(list.groups.iter().map(|group| section(p, group, room)));
    let mut column = col()
        .align(AlignItems::STRETCH)
        .fill(p.list)
        .clip()
        .kids([head(p, list, search, cursor, room), rows])
        .kid_if(list.summary, || foot(p, room));
    if room.narrow {
        column = column.grow();
    } else {
        column = column.fixed().w(room.list).border_r(1., p.line);
    }
    column
}

fn head<'a>(
    p: &'static Palette,
    list: &'a List,
    search: &'a mut String,
    cursor: Cursor,
    room: Room,
) -> Part<'a> {
    let app = room.window.x;
    let sides = match room {
        _ if room.narrow && app <= 380. => 13.,
        _ if room.narrow => 17.,
        _ if room.tight => 14.,
        _ if app <= 980. => 15.,
        _ => 20.,
    };
    let tool = |symbol, label: &str| {
        btn_icon(p, Look::Plain, symbol, 16., label).when(room.narrow, |el| el.w(37.).min_h(37.))
    };
    let title = row()
        .gap(4.)
        .min_h(31.)
        .kid(
            h1(p, "Inbox")
                .px(if room.narrow { 26. } else { 23. })
                .grow(),
        )
        .kid(tool(Symbol::Clock, "Check status").on(InboxAction::CheckStatus))
        .kid(tool(Symbol::Search, "Search inbox").on(InboxAction::Search(!list.searching)))
        .kid_if(list.compose, || {
            tool(Symbol::Compose, "Compose email").on(InboxAction::Compose)
        })
        .kid_if(room.phone, || mobile_geni(p).on(InboxAction::Geni));
    let second = if list.searching {
        finder(p, search, cursor.search)
    } else {
        row().gap(1.).min_h(31.).kids([
            filter(p, "Inbox account", &list.accounts, room).id("inbox-account"),
            filter(p, "Inbox source", &list.sources, room).id("inbox-source"),
            space(),
            btn_icon(p, Look::Quiet, Symbol::Sliders, 16., "Inbox connections")
                .w(28.)
                .when(room.narrow, |el| el.w(37.).min_h(37.))
                .on(InboxAction::Connections),
        ])
    };
    col()
        .align(AlignItems::STRETCH)
        .fixed()
        .gap(if room.narrow { 6. } else { 9. })
        .pad((if room.narrow { 14. } else { 16. }, sides, 0.))
        .border_b(1., p.line)
        .fill(p.list)
        .kids([
            title,
            manage_area(p, list.managing, InboxAction::Manage),
            second,
            views(p, list.mailbox, room),
        ])
}

/// `.manage-area`: opens Geni on everything in the Inbox.
pub(super) fn manage_area<'a, A>(p: &'static Palette, open: bool, on: A) -> El<'a, A> {
    manage_button(p, Area::Inbox, open, on)
        .px(13.)
        .pad((0., 11.))
        // The text keeps the place that the 1 px line of a button gives it.
        .border(1., Color32::TRANSPARENT)
}

/// `.inline-search`.
fn finder<'a>(p: &'static Palette, search: &'a mut String, focused: bool) -> Part<'a> {
    row()
        .gap(8.)
        .min_h(32.)
        .pad((2., 10.))
        .radius(8.)
        .border(1., if focused { p.accent } else { p.border })
        .fill(p.field)
        .ink(p.muted)
        .kids([
            icon(Symbol::Search, 15.),
            input_in(
                p,
                p.ink,
                search_id(),
                "Search messages",
                search,
                "Search messages",
                13.,
            ),
            press(p)
                .kid(icon(Symbol::SmallX, 14.))
                .label("Close search")
                .on(InboxAction::Search(false)),
        ])
}

fn filter<'a>(p: &'static Palette, label: &str, filter: &'a Filter, room: Room) -> Part<'a> {
    let value = filter.options.get(filter.chosen).map_or("", String::as_str);
    press(p)
        .line(1.4)
        .ink(p.muted)
        .font(if room.narrow { 13.5 } else { 12. }, 510)
        .pad((5., 4.))
        .gap(4.)
        .ml(-5.)
        .min_w(0.)
        .when(room.narrow, |el| el.min_h(35.))
        .kids([text(value).ellipsis(), icon(Symbol::Chevron, 14.)])
        .role(egui::WidgetType::ComboBox)
        .label(format!("{label}: {value}"))
        .sense(egui::Sense::click())
}

fn views<'a>(p: &'static Palette, mailbox: Mailbox, room: Room) -> Part<'a> {
    let app = room.window.x;
    let (gap, size, height) = match room {
        _ if room.narrow => (5., if app <= 380. { 12. } else { 13. }, 42.),
        _ if room.tight => (7., 12., 40.),
        _ if app <= 980. => (8., 12.5, 40.),
        _ => (clamp(11., 0.016 * app, 24.), 13., 40.),
    };
    let names = [
        (Mailbox::Priority, "Priority"),
        (Mailbox::All, "All"),
        (Mailbox::Later, "Later"),
        (Mailbox::Handled, "Handled"),
    ];
    let tabs = tabs(p, &mailbox, names, (height, size), InboxAction::Mailbox);
    let tabs = tabs.enumerate().map(|(index, tab)| {
        if !room.narrow {
            return tab;
        }
        let side = if app <= 380. { 3. } else { 6. };
        let first = if index == 0 { 0. } else { side };
        tab.pad((0., side, 0., first))
            .css(|css| css.min_size.width = taffy::prelude::percent(0.17))
    });
    row()
        .gap(gap)
        .mt(1.)
        .when(!room.narrow && (room.tight || app <= 980.), |el| {
            el.justify(JustifyContent::SPACE_BETWEEN)
        })
        .kids(tabs)
}

/// `.warning.box-link`: a problem that leads to its solution.
fn trouble<'a>(p: &'static Palette, words: &'a str) -> Part<'a> {
    press(p)
        .css(|css| css.justify_self = Some(AlignSelf::STRETCH))
        .px(12.)
        .line(1.55)
        .pad(12.)
        .m((15., 12., 0.))
        .radius(9.)
        .fill(p.warn_bg)
        .ink(p.warn)
        .kids([
            icon(Symbol::Alert, 16.),
            text(words),
            icon(Symbol::Right, 14.),
        ])
}

fn section<'a>(p: &'static Palette, group: &'a Group, room: Room) -> Part<'a> {
    let top = if room.narrow { 15. } else { 18. };
    let title = cap(p, &group.title)
        .pad((top, 11., 8.))
        .kid(text(group.rows.len().to_string()).weight(550).ink(p.faint));
    block()
        .pad((0., 9.))
        .kid(title)
        .kids(group.rows.iter().map(|row| message(p, row, room)))
}

/// `.thread-row`.
fn message<'a>(p: &'static Palette, one: &'a Row, room: Room) -> Part<'a> {
    let small_app = room.window.x <= 980. && !room.narrow;
    let (y, x, gap) = match room {
        _ if room.narrow => (13., 13., 11.),
        _ if room.tight => (11., 8., 8.),
        _ if small_app => (11., 9., 9.),
        _ => (11., 12., 11.),
    };
    let (name, subject, words) = if small_app {
        (13., 13., 12.)
    } else {
        (14., 13.5, 12.5)
    };
    let picture = face(p, &one.face, if room.tight { 30. } else { 35. });
    let picture = picture.when(room.tight, |el| el.px(11.)).mt(2.);
    let (ink, weights) = if one.unread {
        (p.ink, [630, 630])
    } else {
        (p.body, [560, 505])
    };
    let now = one.unread || one.selected;
    let first = row()
        .gap(6.)
        .kids([
            text(&one.name)
                .font(name, weights[0])
                .spacing(-0.18)
                .ink(ink)
                .ellipsis(),
            space(),
            time(p, &one.time)
                .font(11.5, 440)
                .spacing(-0.18)
                .ink(if now { p.accent } else { p.faint }),
        ])
        .kid_if(one.unread, || dot(p.violet).tip("Unread"));
    let snippet = [
        one.draft.then(|| span("Draft · ").ink(p.warn)),
        Some(span(&one.words)),
    ];
    let more = row()
        .gap(if room.tight { 8. } else { 7. })
        .wrap()
        .mt(3.)
        .font(11.25, 460)
        .ink(p.faint)
        .kids([
            inline().min_w(0.).line(1.45).weight(480).kids([
                dot(one.account.color).square(6.).radius(3.),
                text(&one.account.name),
            ]),
            inline()
                .gap(4.)
                .ink(p.muted)
                .kids([icon(one.source.symbol, 12.), text(&one.source.words)]),
        ])
        .maybe(one.mark.as_ref().map(|(symbol, words)| {
            let size = if *symbol == Symbol::Check { 13. } else { 12. };
            inline().kids([icon(*symbol, size), text(words)])
        }));
    let lines = col().align(AlignItems::STRETCH).gap(4.).grow().kids([
        first,
        text(&one.subject)
            .font(subject, weights[1])
            .line(1.35)
            .spacing(-0.15)
            .ink(ink)
            .ellipsis(),
        rich(snippet.into_iter().flatten())
            .font(words, 420)
            .line(1.45)
            .ink(p.muted)
            .ellipsis(),
        more,
    ]);
    let selected = one.selected;
    press(p)
        .wide()
        .align(AlignItems::START)
        .justify(JustifyContent::FLEX_START)
        .gap(gap)
        .pad((y, x))
        .radius(11.)
        .border(1., Color32::TRANSPARENT)
        .hover(move |skin| {
            if !selected {
                skin.fill(p.raised);
            }
        })
        .when(selected, |el| {
            el.fill(p.picked).border(1., veil(p.accent_line, 0xc2))
        })
        .kids([picture, lines])
        .selected(selected)
        .on(InboxAction::Open(one.key.clone()))
        .id(("message", &one.key))
}

/// `.empty-list`.
fn nobody<'a>(p: &'static Palette, page: &'a start::Connect) -> Part<'a> {
    col()
        .align(AlignItems::CENTER)
        .gap(10.)
        .pad((40., 17.))
        .px(13.)
        .line(1.6)
        .ink(p.muted)
        .text_align(Align::Center)
        .kids([
            icon(Symbol::Mail, 21.),
            strong(p, &page.list.0),
            text(&page.list.1),
        ])
        // An account whose check failed is connected already.
        .kid_if(page.recover.is_empty(), || {
            btn(p, Look::Soft, "Connect").on(InboxAction::Connect)
        })
}

pub(super) fn nothing<'a>(p: &'static Palette, nothing: &'a Nothing) -> Part<'a> {
    let mark = icon(Symbol::Inbox, 29.);
    let offer = nothing.offer.as_ref();
    let offer = offer.map(|(words, action)| btn(p, Look::Soft, words).on(action.clone()));
    empty(p, mark, &nothing.title, &nothing.words).maybe(offer)
}

/// `.listfoot`.
fn foot<'a>(p: &'static Palette, room: Room) -> Part<'a> {
    let pad = if room.narrow { (5., 8.) } else { (10., 12.) };
    let button = press(p)
        .css(|css| css.justify_self = Some(AlignSelf::STRETCH))
        .justify(JustifyContent::FLEX_START)
        .gap(9.)
        .pad(9.)
        .px(13.)
        .ink(p.muted)
        .hover(|skin| {
            skin.fill(p.raised).ink(p.ink);
        })
        .kids([
            orb(20.),
            text("Summarize inbox"),
            space(),
            icon(Symbol::ArrowNe, 14.),
        ])
        .on(InboxAction::Summarize);
    block().fixed().pad(pad).border_t(1., p.line).kid(button)
}
