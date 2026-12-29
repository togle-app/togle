//! The header over the terminal of a session, with the way back to the Geni
//! session that leads it, and its conversation.
use super::{
    tasks::{self, Conversation, Jump, TasksAction},
    team::{Room, Slot, View},
};
use crate::{
    theme::{Palette, on_phone},
    ui::{SessionStatus, Symbol},
    view::*,
};
use egui::Ui;
use taffy::prelude::{Dimension, JustifyContent};

/// What someone pressed in the header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Messages,
    /// Opens its only task.
    Task,
    LinkTask,
    /// Offers to take the task away from it.
    TaskLink,
    /// Lets it lead other sessions.
    Make,
    /// Opens the name, the goal and the linked sessions of a Geni session.
    Manage,
    View(View),
    /// Opens or closes the linked sessions.
    Linked,
    /// Ends a command that goes on after its agent stopped.
    EndCommands,
    /// Leaves the session, or the terminal of a linked one.
    Back,
    /// Opens Ask Geni.
    Geni,
    /// Closes the Geni session too.
    Close,
    /// Shows or hides the list of all sessions beside this one.
    List,
    /// Gives the terminal the whole page, or the page back what stood
    /// around it.
    Focus,
}

/// The tasks of a session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tasks {
    /// It can't have one.
    #[default]
    Never,
    None,
    One,
    /// Its only task, which has to stay linked.
    Alone,
    /// The answer of [`TASKS`] opens the list of them.
    Some,
}

/// A session that leads others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leads {
    pub view: View,
    pub linked: usize,
    /// The linked sessions show.
    pub open: bool,
}

#[derive(Default)]
pub struct Header<'a> {
    /// Where an arrow leads back to: "list", where that has no place beside
    /// the session.
    pub back: Option<String>,
    /// The button for the list of all sessions, and whether that shows.
    pub list: Option<bool>,
    /// A phone has the button of Ask Geni on every page.
    pub geni: bool,
    pub title: String,
    pub server: bool,
    pub computer: String,
    /// Its account or its agent: "Codex · Work".
    pub account: String,
    /// More about the agent, where there is room for it.
    pub detail: Option<String>,
    /// Shows beside the pointer.
    pub about: String,
    pub state: Option<(State, f32)>,
    /// The words of a state that has a name of its own here.
    pub state_name: Option<String>,
    pub unread: usize,
    pub leads: Option<Leads>,
    /// It can lead other sessions.
    pub makes: bool,
    pub tasks: Tasks,
    /// The answer of [`MORE`] opens a menu.
    pub more: bool,
    pub commands: bool,
    /// A control that the window draws itself, and its width.
    pub control: Option<(f32, Slot<'a>)>,
    /// The button of the focus mode, and whether that is on. Then the header
    /// is one low line with only the name of the session.
    pub focus: Option<bool>,
}

pub const TASKS: &str = "session-tasks";
pub const MORE: &str = "session-more";

type Part<'a, A> = El<'a, A>;

/// The page while no session is open.
pub fn nothing<'a, A: 'a>(
    p: &'static Palette,
    room: Room,
    act: impl Fn(Press) -> A,
) -> Part<'a, A> {
    let width = room.width;
    let low = room.window.y <= 500.;
    let (side, gap) = match () {
        () if width <= 395. => (8., 3.),
        () if width <= 660. => (14., 3.),
        () => (22., 4.),
    };
    let least = match () {
        () if low => 40.,
        () if width <= 545. => 55.,
        () => 61.,
    };
    let back = room
        .narrow
        .then(|| tool(p, Look::Plain, Symbol::Back, "Back to list", room).on(act(Press::Back)));
    let top = row()
        .fixed()
        .wide()
        .gap(gap)
        .min_h(least)
        .pad((if low { 3. } else { 10. }, side))
        .border_b(1., p.line)
        .maybe(back)
        .kid(text("Sessions").grow());
    let mark = icon(Symbol::Terminal, 29.);
    let words = "Choose an agent or start with a plain shell.";
    col()
        .fill(p.paper)
        .ink(p.body)
        .kids([top, empty(p, mark, "Open a terminal", words)])
}

/// The line between the header and the conversation of a session on a phone.
/// It looks like the line below a terminal, which leads back here.
pub struct Standing<'a> {
    pub state: SessionStatus,
    /// More exact words than the name of the state.
    pub says: Option<String>,
    /// YOLO, which the phone draws itself, and its width.
    pub control: Option<(f32, Slot<'a>)>,
    /// Its terminal can open.
    pub opens: bool,
}

/// `.termfoot` over a conversation. A press on its button does `open`.
pub fn standing<'a, A>(p: &'static Palette, line: Standing<'a>, open: A) -> Part<'a, A> {
    let color = match line.state {
        SessionStatus::Waiting => p.warn,
        SessionStatus::Failed => p.bad,
        SessionStatus::Working => p.accent,
        SessionStatus::Watching => p.muted,
        SessionStatus::Ready => p.ok,
        SessionStatus::Idle | SessionStatus::Stopped | SessionStatus::Offline => p.faint,
    };
    let words = line.says.unwrap_or_else(|| {
        let words = match line.state {
            SessionStatus::Failed => "Failed",
            state => state.heading(),
        };
        words.to_owned()
    });
    let open = line.opens.then(|| {
        press(p)
            .px(12.)
            .weight(580)
            .ink(p.accent)
            .no_shrink()
            .nowrap()
            .gap(5.)
            .min_h(36.)
            .pad((0., 8.))
            .kids([text("Open terminal"), icon(Symbol::ArrowNe, 14.)])
            .label("Open terminal")
            .on(open)
    });
    row()
        .id("session-standing")
        .h(42.)
        .fixed()
        .gap(6.)
        .pad((0., 6., 0., 14.))
        .px(11.5)
        .nowrap()
        .ink(p.muted)
        .fill(p.list)
        .border_t(1., p.line)
        .border_b(1., p.line)
        .kid(block().square(6.).fixed().radius(3.).fill(color))
        .kid(text(words).ellipsis().min_w(0.))
        .maybe(
            line.control
                .map(|(width, add)| widget(add).w(width).h(32.).fixed()),
        )
        .kid(space())
        .maybe(open)
}

/// Where someone reads in the conversation of a session, from one frame to the
/// next.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    /// The newest words are out of sight.
    away: bool,
    jump: Option<Jump>,
    /// The first message when someone asked for the ones before it.
    before: Option<String>,
}

impl Reading {
    /// Shows the newest words in the next frame.
    pub fn end(&mut self) {
        self.jump = Some(Jump::End);
    }

    /// Where it goes in this frame. A message keeps its place when older ones
    /// come in above it.
    fn next(&mut self, first: Option<&String>) -> Option<Jump> {
        if self.before.is_some() && first != self.before.as_ref() {
            return self.before.take().map(Jump::To);
        }
        self.jump.take()
    }

    /// Draws the conversation of a session with its reply box in all the room
    /// below its header. It has the parts of the conversation of a task, and
    /// keeps the place where someone left the one with this `key`.
    pub fn show(&mut self, ui: &mut Ui, key: &str, shown: Conversation<'_>) -> Vec<TasksAction> {
        let area = ui.available_rect_before_wrap();
        let first = tasks::first_said(&shown.turns);
        let place = (self.away, self.next(first.as_ref()));
        let Room {
            window,
            width,
            narrow,
        } = Room::new(ui.ctx(), area.width());
        let room = tasks::Room {
            window,
            width,
            narrow,
            phone: on_phone(ui.ctx()),
            geni: false,
            chosen: None,
        };
        let p = colors(ui);
        let page = tasks::conversation(p, key.to_owned(), shown, place, room);
        let seen = show(ui, area, page.fill(p.paper));
        self.away = tasks::away(&seen, key);
        if seen.actions.contains(&TasksAction::Earlier) {
            self.before = first;
        }
        if seen.actions.contains(&TasksAction::Latest) {
            self.end();
        }
        seen.actions
    }
}

/// `.terminal-alert`: words between the header and the terminals, and a button
/// that does something about them.
pub fn alert<'a, A>(
    p: &'static Palette,
    mark: impl Into<Option<Symbol>>,
    words: &str,
    button: Part<'a, A>,
) -> Part<'a, A> {
    row()
        .fixed()
        .gap(10.)
        .pad((11., 17.))
        .fill(p.warn_bg)
        .ink(p.warn)
        .px(13.)
        .line(1.4)
        .maybe(mark.into().map(|mark| icon(mark, 17.)))
        .kids([text(words.to_owned()).grow(), button])
}

/// What an agent waits for a person to decide or to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waits {
    Command,
    /// It wants to change files.
    Edits,
    Question,
}

/// The line above the terminal of an agent that waits. `open` leads to the
/// review of the request, or to the question.
pub fn waiting<'a, A>(p: &'static Palette, waits: Waits, open: A) -> Part<'a, A> {
    let (words, button) = match waits {
        Waits::Command => (
            "The agent needs permission for one command.",
            btn(p, Look::Soft, "Review command"),
        ),
        Waits::Edits => (
            "The agent needs permission to change files.",
            btn(p, Look::Soft, "Review changes"),
        ),
        Waits::Question => (
            "The agent needs an answer before it can continue.",
            btn(p, Look::Text, "Open question").ink(p.warn),
        ),
    };
    let mark = (waits != Waits::Question).then_some(Symbol::Shield);
    alert(p, mark, words, button.on(open))
}

/// Why a session waits whose agent does nothing.
const LEFT: &str = "The agent’s turn is over. A command that it started is still running.";

/// `.sessiontop`
pub fn header<'a, A: 'a>(
    p: &'static Palette,
    header: Header<'a>,
    room: Room,
    act: impl Fn(Press) -> A,
) -> Part<'a, A> {
    let alone = header.focus == Some(true);
    let header = if alone {
        // `.focus-only .sessiontop`
        Header {
            back: header.back,
            title: header.title,
            server: header.server,
            computer: header.computer,
            account: header.account,
            detail: header.detail,
            about: header.about,
            leads: header.leads,
            focus: header.focus,
            unread: header.unread,
            ..Header::default()
        }
    } else {
        header
    };
    let width = room.width;
    let low = room.window.y <= 500.;
    // The controls of a Geni session have the second line for themselves.
    let folds = header.leads.is_some() && width <= 867.;
    let (side, gap) = match () {
        () if folds && width <= 510. => (9., 4.),
        () if folds => (14., 6.),
        () if alone => (13., if width <= 660. { 3. } else { 9. }),
        () if width <= 395. => (8., 3.),
        () if width <= 660. => (14., 3.),
        () => (22., 9.),
    };
    let above = match () {
        () if folds && !low => 9.,
        () if alone => 6.,
        () if low => 3.,
        () => 10.,
    };
    let leads = header.leads;
    let button = |symbol, words: &str, label: &str, press| {
        soft(p, symbol, words, label, leads.is_some(), room).on(act(press))
    };
    let state = header
        .state
        .filter(|_| !folds)
        .map(|state| shown(p, state, header.state_name.as_deref(), width));
    let mail = (header.unread > 0).then(|| {
        let count = header.unread;
        let label = match count {
            1 => "1 pending agent message".to_owned(),
            _ => format!("{count} pending agent messages"),
        };
        btn_of(
            p,
            Look::Soft,
            [icon(Symbol::Mail, 16.), text(count.to_string())],
        )
        .pad((6., 8.))
        .gap(5.)
        .label(label)
        .tip("Open agent messages. Idle agents need a turn to check mail. Pickup may still need confirmation.")
        .on(act(Press::Messages))
    });
    let end = header.commands.then(|| {
        let words = if width <= 790. {
            "End command"
        } else {
            "End the running command"
        };
        outline(p, words)
            .label("End the running command")
            .tip(LEFT)
            .on(act(Press::EndCommands))
    });
    let control = header
        .control
        .map(|(width, add)| widget(add).w(width).h(26.).fixed());
    let role = match leads {
        _ if alone => None,
        Some(_) => {
            let label = "Manage Geni session";
            Some(tool(p, Look::Plain, Symbol::Sliders, label, room).on(act(Press::Manage)))
        }
        None => header.makes.then(|| {
            let label = "Make Geni session";
            button(Symbol::GeniSpark, "Make Geni", label, Press::Make)
        }),
    };
    let task = match header.tasks {
        Tasks::Never => None,
        Tasks::None => {
            let words = width > if leads.is_some() { 510. } else { 520. };
            let short = if leads.is_some() { 32. } else { 34. };
            let el = btn_of(p, Look::Outline, [icon(Symbol::Link, 16.)])
                .px(12.)
                .kid_if(words, || text("Link task"))
                .when(!words, |el| el.w(short).pad(0.).gap(0.).ink(p.muted));
            Some(el.label("Link task").on(act(Press::LinkTask)))
        }
        Tasks::Some => {
            let open = soft(p, Symbol::Tasks, "Open task", "Open task", false, room);
            Some(open.id(TASKS).sense(egui::Sense::click()))
        }
        Tasks::Alone => Some(button(Symbol::Tasks, "Open task", "Open task", Press::Task)),
        Tasks::One => {
            let open = button(Symbol::Tasks, "Open task", "Open task", Press::Task)
                .radii([8., 0., 0., 8.])
                .when(room.narrow, |el| el.w(34.));
            let size = if width <= 545. { 18. } else { 14. };
            let link = btn_icon(p, Look::Soft, Symbol::Chevron, size, "Manage task link")
                .radii([0., 8., 8., 0.])
                .ink(p.accent)
                .w(if room.narrow { 29. } else { 27. })
                .when(width <= 545., |el| el.min_h(34.))
                .when(room.narrow, |el| el.min_h(40.))
                .on(act(Press::TaskLink));
            Some(row().fixed().gap(1.).kids([open, link]))
        }
    };
    let more = header.more.then(|| {
        tool(p, Look::Plain, Symbol::More, "Manage session", room)
            .id(MORE)
            .sense(egui::Sense::click())
    });
    let leave = header.back.map(|page| {
        let label = format!("Back to {page}");
        tool(p, Look::Plain, Symbol::Back, &label, room).on(act(Press::Back))
    });
    let list = header.list.map(|shown| {
        let label = match shown {
            true => "Hide session list",
            false => "Show session list",
        };
        tool(p, Look::Plain, Symbol::Sidebar, label, room).on(act(Press::List))
    });
    // Half of a small phone has no room for it beside the name. The way out
    // of the focus mode is always there.
    let focus = header.focus.filter(|on| *on || width >= 300.);
    let focus = focus.map(|on| {
        let (symbol, label) = match on {
            true => (Symbol::Shrink, "Leave focus mode"),
            false => (Symbol::Expand, "Focus terminal"),
        };
        tool(p, Look::Plain, symbol, label, room).on(act(Press::Focus))
    });
    let geni = header.geni.then(|| {
        mobile_geni(p)
            .w(32.)
            .h(34.)
            .radius(8.)
            .ml(0.)
            .on(act(Press::Geni))
    });
    let about = header.about;
    let place = Place {
        title: header.title,
        server: header.server,
        computer: header.computer,
        account: header.account,
        detail: header.detail,
        geni: leads.is_some(),
    };
    let el = row()
        .min_h(if alone { 44. } else { 61. })
        .pad((above, side))
        .gap(gap)
        .fill(p.paper)
        .ink(p.body)
        .maybe(leave)
        .maybe(list)
        .kid(name(p, place, width, alone).tip(about))
        .maybe(geni)
        .maybe(state)
        .maybe(mail)
        .maybe(end)
        .maybe(control);
    let controls = leads.filter(|_| !alone);
    let controls = controls.map(|leads| team(p, leads, width, &act));
    if folds {
        let controls = controls.map(|el| {
            el.css(|css| css.flex_basis = Dimension::percent(1.))
                .justify(JustifyContent::SPACE_BETWEEN)
                .gap(4.)
        });
        return el
            .wrap()
            .maybe(role)
            .maybe(task)
            .maybe(more)
            .maybe(focus)
            .maybe(controls);
    }
    el.maybe(controls)
        .maybe(role)
        .maybe(task)
        .maybe(more)
        .maybe(focus)
}

/// `.return-lead`: back from the terminal of a linked session. With `closes`
/// it also closes the Geni session, which lies over another page.
pub fn way_back<'a, A: 'a>(
    p: &'static Palette,
    name: &str,
    closes: bool,
    act: impl Fn(Press) -> A,
) -> Part<'a, A> {
    let words = format!("Back to {name}");
    let back = press(p)
        .grow()
        .min_w(0.)
        .gap(5.)
        .pad((7., 4.))
        .justify(JustifyContent::FLEX_START)
        .font(12., 530)
        .line(1.3)
        .hover(move |skin| {
            skin.fill(p.tint2).ink(p.accent);
        })
        .kids([
            icon(Symbol::Left, 15.),
            text(words.clone()).ellipsis().min_w(0.),
        ])
        .label(words)
        .on(act(Press::Back));
    let cross = closes.then(|| {
        btn_icon(p, Look::Plain, Symbol::SmallX, 16., "Close Geni session").on(act(Press::Close))
    });
    row()
        .fixed()
        .gap(9.)
        .pad((3., 10.))
        .fill(p.tint)
        .ink(p.body)
        .kid(back)
        .maybe(cross)
}

/// A button with only an icon.
pub(super) fn tool<'a, A>(
    p: &'static Palette,
    look: Look,
    symbol: Symbol,
    label: &str,
    room: Room,
) -> Part<'a, A> {
    let width = room.width;
    let size = if width <= 545. { 18. } else { 16. };
    let el = btn_icon(p, look, symbol, size, label).weight(505);
    match () {
        () if room.narrow => {
            let width = if room.window.x <= 380. { 33. } else { 38. };
            el.w(width).min_h(40.).pad(0.)
        }
        () if width <= 350. => el.w(32.).min_h(34.).pad(0.),
        () if width <= 545. => el.w(34.).min_h(34.).pad(0.),
        () => el,
    }
}

/// A soft button that loses its words where there is no room for them.
fn soft<'a, A>(
    p: &'static Palette,
    symbol: Symbol,
    words: &str,
    label: &str,
    leads: bool,
    room: Room,
) -> Part<'a, A> {
    let width = room.width;
    let short = width <= if leads { 510. } else { 790. };
    let size = if width <= 545. { 18. } else { 16. };
    let el = btn_of(p, Look::Soft, [icon(symbol, size)]).px(12.);
    let el = if short {
        el.w(if leads { 32. } else { 31. }).pad(0.).gap(0.)
    } else {
        el.kid(text(words.to_owned()))
    };
    el.when(short && room.narrow, |el| el.w(38.).min_h(40.))
        .label(label)
        .tip(label)
}

fn outline<'a, A>(p: &'static Palette, words: &str) -> Part<'a, A> {
    btn(p, Look::Outline, words).px(12.).pad((7., 9.))
}

/// `.sessioninfo`: what the session does now.
fn shown<'a, A>(
    p: &'static Palette,
    (state, phase): (State, f32),
    name: Option<&str>,
    width: f32,
) -> Part<'a, A> {
    let words = name.unwrap_or(state.name()).to_owned();
    let el = row()
        .fixed()
        .label(words.clone())
        .when(state == State::Watching, |el| el.tip(LEFT));
    if width <= 600. {
        return el.kid(state_mark(p, state, 17., phase));
    }
    let words = text(words).font(12.5, 525).line(1.48).nowrap();
    el.gap(7.)
        .pad((0., 7.))
        .ink(state.color(p))
        .kids([state_mark(p, state, 17., phase), words])
}

/// Chat or terminal of a Geni session, and its linked sessions.
fn team<'a, A: 'a>(
    p: &'static Palette,
    leads: Leads,
    width: f32,
    act: &impl Fn(Press) -> A,
) -> Part<'a, A> {
    let words = match leads.linked {
        0 => "View children".to_owned(),
        1 => "1 linked session".to_owned(),
        count => format!("{count} linked sessions"),
    };
    let look = if leads.open { Look::Soft } else { Look::Quiet };
    let linked = btn_with(p, look, Symbol::Branch, words.clone())
        .px(12.)
        .min_h(if leads.open { 34. } else { 30. })
        .pad(if width <= 510. { (6., 6.) } else { (6., 9.) })
        .gap(6.)
        .label(words)
        .selected(leads.open)
        .id("session-linked")
        .on(act(Press::Linked));
    row()
        .fixed()
        .gap(9.)
        .kids([switch(p, leads.view, width > 510., act), linked])
}

/// `.co-switch`: the chat of a Geni session or its terminal.
pub(super) fn switch<'a, A: 'a>(
    p: &'static Palette,
    view: View,
    icons: bool,
    act: &impl Fn(Press) -> A,
) -> Part<'a, A> {
    let views = [
        (View::Chat, "Chat", Symbol::GeniSpark),
        (View::Terminal, "Terminal", Symbol::Terminal),
    ];
    let views = views.into_iter().map(|(one, words, symbol)| {
        let on = one == view;
        press(p)
            .pad((5., 10.))
            .gap(6.)
            .min_h(27.)
            .px(12.5)
            .ink(p.muted)
            .nowrap()
            .kid_if(icons, || icon(symbol, 16.))
            .kid(text(words))
            .when(on, |el| {
                el.fill(p.tint)
                    .ink(p.accent)
                    .shadow(0., 1., 3., 0., veil(egui::Color32::BLACK, 0x11))
                    .inset(0., 0., 1., veil(egui::Color32::WHITE, 0x05))
            })
            .label(words)
            .selected(on)
            .on(act(Press::View(one)))
    });
    // It has no name of its own: a named box would hide the names of the two
    // buttons from a screen reader.
    flex()
        .fixed()
        .pad(3.)
        .gap(2.)
        .radius(10.)
        .fill(p.field)
        .border(1., p.line)
        .kids(views)
}

struct Place {
    title: String,
    server: bool,
    computer: String,
    account: String,
    detail: Option<String>,
    geni: bool,
}

/// `.headtitle`. In one `line` its place stands beside the name.
fn name<'a, A>(p: &'static Palette, place: Place, width: f32, line: bool) -> Part<'a, A> {
    let small = width <= 545.;
    let mark = if place.server {
        Symbol::Server
    } else {
        Symbol::Monitor
    };
    let title = text(place.title)
        .font(15., 610)
        .line(1.48)
        .spacing(-0.35)
        .ink(p.ink)
        .ellipsis();
    let tag = place.geni.then(|| {
        text("Geni")
            .font(10., 640)
            .line(1.5)
            .spacing(0.1)
            .ink(p.accent)
            .fill(p.tint)
            .pad((1., 5.))
            .radius(5.)
            .fixed()
    });
    let computer = row()
        .fixed()
        .gap(6.)
        .line(1.4)
        .kid_if(width > 345., || icon(mark, 15.))
        .kid(text(place.computer));
    // A narrow header of a Geni session names only the account.
    let tight = place.geni && width <= 510. && !place.account.is_empty();
    let rest = !tight && !place.account.is_empty();
    let meta = row()
        .gap(if small { 4. } else { 6. })
        .mt(if line { 0. } else { 3. })
        .font(if small { 11. } else { 12. }, 450)
        .line(1.45)
        .ink(p.muted)
        .nowrap()
        .maybe(tag)
        .kid_if(!tight, || computer)
        .kid_if(rest, || text("·"))
        .kid_if(rest || tight, || text(place.account).ellipsis().min_w(0.))
        .maybe(
            place
                .detail
                .filter(|_| width > 940.)
                .map(|detail| text(format!("· {detail}")).max_w(165.).ellipsis().min_w(0.)),
        );
    let el = if line { row().gap(14.) } else { block() };
    el.grow().min_w(0.).kids([title.min_w(0.), meta.min_w(0.)])
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use egui::{CentralPanel, Context, Frame, Pos2, RawInput, Rect, accesskit::Node, vec2};

    const TITLE: &str = "Review the design of the account page before the release";

    /// Everything that a phone of this width has over a session. `focus` says
    /// whether the terminal has the page for itself.
    fn drawn(width: f32, leads: bool, focus: bool) -> Vec<Node> {
        with_mail(width, leads, focus, 0)
    }

    fn with_mail(width: f32, leads: bool, focus: bool, unread: usize) -> Vec<Node> {
        let ctx = Context::default();
        ctx.enable_accesskit();
        crate::theme::register_fonts(&ctx);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 800.))),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let header = Header {
                    back: Some("list".to_owned()),
                    unread,
                    geni: true,
                    title: TITLE.to_owned(),
                    server: true,
                    computer: "A computer with a long name".to_owned(),
                    account: "Design · Open source · accessibility review".to_owned(),
                    leads: leads.then_some(Leads {
                        view: View::Terminal,
                        linked: 12,
                        open: false,
                    }),
                    tasks: Tasks::Alone,
                    more: true,
                    focus: Some(focus),
                    ..Header::default()
                };
                let p = crate::theme::palette(ui.visuals());
                let room = Room::new(ctx, ui.available_width());
                show_flow(ui, super::header(p, header, room, |press| press));
            });
        });
        let update = output.platform_output.accesskit_update.expect("a tree");
        update.nodes.into_iter().map(|(_, node)| node).collect()
    }

    #[test]
    fn one_mail_button_per_session_even_in_focus_mode() {
        for focus in [false, true] {
            for count in [0, 1, 3] {
                let nodes = with_mail(900., false, focus, count);
                let badges = nodes
                    .iter()
                    .filter_map(Node::label)
                    .filter(|label| label.contains("pending agent message"));
                let expected = match count {
                    0 => vec![],
                    1 => vec!["1 pending agent message"],
                    _ => vec!["3 pending agent messages"],
                };
                assert_eq!(badges.collect::<Vec<_>>(), expected);
            }
        }
    }

    #[test]
    fn every_part_of_the_header_fits_on_a_phone() {
        for (width, leads) in [250., 312., 360., 400., 599., 600., 900.]
            .into_iter()
            .flat_map(|width| [(width, false), (width, true)])
        {
            let nodes = drawn(width, leads, false);
            let find = |label: &str| {
                let is = |name: Option<&str>| name.is_some_and(|name| name == label);
                let mut nodes = nodes.iter();
                let node = nodes.find(|node| is(node.label()) || is(node.value()));
                node.and_then(Node::bounds)
                    .unwrap_or_else(|| panic!("{label} at {width}"))
            };
            let row = [
                "Back to list",
                TITLE,
                "Ask Geni",
                "Open task",
                "Manage session",
                "Focus terminal",
            ];
            let shown = if width < 300. { 5 } else { 6 };
            let row: Vec<_> = row[..shown].iter().map(|label| find(label)).collect();
            for (before, after) in row.iter().zip(&row[1..]) {
                assert!(before.x1 <= after.x0 + 0.5, "{width}: {row:?}");
            }
            let last = row.last().unwrap();
            assert!(last.x1 <= f64::from(width), "{width}: {row:?}");
            assert!(row[1].width() >= 40., "{width}: {row:?}");
            // Both controls of a Geni session need the width of a phone.
            if leads && width >= 312. {
                let (view, linked) = (find("Terminal"), find("12 linked sessions"));
                assert!(view.x1 <= linked.x0 && linked.x1 <= f64::from(width));
            }
        }
    }

    /// The focus button takes the navigation, the list of sessions and all of
    /// this away. What stays is one line: the way back that a narrow window
    /// needs, the name, and the same button, which now ends the focus mode.
    #[test]
    fn the_focus_mode_leaves_the_way_back_the_name_and_the_way_out() {
        for (width, leads) in [250., 312., 400., 900.]
            .into_iter()
            .flat_map(|width| [(width, false), (width, true)])
        {
            let nodes = drawn(width, leads, true);
            let find = |label: &str| {
                let is = |name: Option<&str>| name.is_some_and(|name| name == label);
                let mut nodes = nodes.iter();
                let node = nodes.find(|node| is(node.label()) || is(node.value()));
                node.and_then(Node::bounds)
            };
            let row = ["Back to list", TITLE, "Leave focus mode"];
            let row = row.map(|label| find(label).unwrap_or_else(|| panic!("{label} at {width}")));
            for (before, after) in row.iter().zip(&row[1..]) {
                assert!(before.x1 <= after.x0 + 0.5, "{width}: {row:?}");
            }
            assert!(row[2].x1 <= f64::from(width), "{width}: {row:?}");
            for gone in [
                "Ask Geni",
                "Open task",
                "Manage session",
                "Focus terminal",
                "Terminal",
                "12 linked sessions",
            ] {
                assert!(find(gone).is_none(), "{gone} at {width}");
            }
        }
    }
}
