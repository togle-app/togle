//! The computers and phones that belong together, and what runs on them.
use crate::{
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::*,
};
use egui::Color32;

mod cards;

/// Nothing reaches this device through Togle, because the account has no
/// remote access or is signed out.
const PAUSED: &str = "Access paused";
pub use cards::access;

/// What someone did on the page. Texts are the keys that the caller gave.
#[derive(Clone, Debug, PartialEq)]
pub enum DevicesAction {
    Usage,
    /// The settings of this device, or how to reach it again.
    Manage(String),
    /// One of the accounts that an agent on this device reaches.
    Account(String, usize),
    /// One of the scheduled tasks of this device.
    Routine(String, usize),
    Session(String),
    /// Goes through the agents of all accounts with Geni.
    Agents,
    /// Pairs a phone or another computer.
    Add,
    /// Pairs this phone with the computer that manages the group now.
    Pair,
    /// The buttons at the top of the phone.
    Sessions,
    Geni,
}

pub struct Devices {
    pub machines: Vec<Machine>,
    /// The window has no sidebar, because it is narrow or a phone.
    pub narrow: bool,
    /// It shows on a phone, where Geni has no button of its own.
    pub phone: bool,
}

pub struct Machine {
    pub key: String,
    pub symbol: Symbol,
    pub name: String,
    /// Its system, such as Windows 11.
    pub system: String,
    /// None when nobody knows, as for a phone that is only paired.
    pub online: Option<bool>,
    /// Why this phone has no part in the work yet, such as Pending.
    pub absent: Option<&'static str>,
    /// What stops when this device goes offline. A phone has none.
    pub impact: Option<String>,
    pub accounts: Vec<(Symbol, String)>,
    pub routines: Vec<String>,
    pub sessions: Vec<Row>,
    /// What a phone may do on each computer.
    pub access: Vec<String>,
}

pub struct Row {
    pub key: String,
    /// Without one it is a plain terminal.
    pub mark: Option<AgentMark>,
    pub title: String,
    /// The account it works for, with its color.
    pub account: Option<(Color32, String)>,
    pub state: State,
    pub phase: f32,
}

type Part<'a> = El<'a, DevicesAction>;

/// `width` is the one of the whole page, also when a scroll bar takes some.
pub fn devices<'a>(p: &'static Palette, page: &'a Devices, width: f32) -> Part<'a> {
    let small = width <= 545.;
    let cq = width / 100.;
    let sides = if small {
        (13., if width <= 355. { 11. } else { 16. }, 30.)
    } else {
        (clamp(23., 3.5 * cq, 44.), clamp(25., 4. * cq, 56.), 52.)
    };
    let (size, spacing) = if small {
        (28., -0.8)
    } else {
        (clamp(29., 3.5 * cq, 39.), -1.1)
    };
    let usage = btn_with(p, Look::Outline, Symbol::Usage, "Agent usage")
        .when(page.narrow, |el| el.pad((7., 8.)))
        .on(DevicesAction::Usage);
    let add = || btn_with(p, Look::Soft, Symbol::Plus, "Add device").on(DevicesAction::Add);
    let title = row()
        .wrap()
        .kid(h1(p, "Devices").px(size).spacing(spacing).grow())
        .kid_if(!page.phone, add)
        .kid(usage)
        .kid_if(page.phone, || geni(p, width));
    let words = if page.machines.len() == 1 {
        "Your sessions run on this computer. Add a phone or another computer for remote access."
    } else if page.machines.iter().any(|one| one.absent == Some(PAUSED)) {
        "Remote access is paused. Sessions keep running on their own computers."
    } else {
        "Open a session from any paired screen. It keeps running on its original computer."
    };
    let line = para(words)
        .px(if small { 13. } else { 14. })
        .line(if small { 1.5 } else { 1.6 })
        .ink(p.muted)
        .mt(if small { 6. } else { 8. })
        .mb(27.);
    let cards = page
        .machines
        .iter()
        .map(|one| card(p, one, page.narrow, width));
    let review =
        flex().kid(btn_with_mark(p, "Review my agents with Geni").on(DevicesAction::Agents));
    // On a phone a new pairing is rare, so it stands below everything else.
    let pairs = || {
        let button = |symbol, words, action| btn_with(p, Look::Text, symbol, words).on(action);
        row().wrap().gap(4.).mt(6.).kids([
            button(Symbol::Plus, "Add device", DevicesAction::Add),
            button(Symbol::Phone, "Pair this phone again", DevicesAction::Pair),
        ])
    };
    block().id("devices").scroll().fill(p.paper).kid(
        block()
            .max_w(890.)
            .centered()
            .pad(sides)
            .kids([title, line])
            .kids(cards)
            .kid(review)
            .kid_if(page.phone, pairs),
    )
}

/// The button that opens Geni at the top of a page on the phone.
fn geni<'a>(p: &'static Palette, width: f32) -> Part<'a> {
    mobile_geni(p)
        .when(width <= 380., |el| el.w(34.))
        .on(DevicesAction::Geni)
}

fn btn_with_mark<'a>(p: &'static Palette, words: &str) -> Part<'a> {
    btn_of(p, Look::Text, [orb(23.), text(words)])
}

fn card<'a>(p: &'static Palette, one: &'a Machine, narrow: bool, width: f32) -> Part<'a> {
    let (small_page, tiny) = (width <= 545., width <= 355.);
    let gap = if small_page { 6. } else { 9. };
    let logo = if small_page {
        flex().w(29.).h(32.).radius(8.).kid(icon(one.symbol, 17.))
    } else {
        flex().square(41.).radius(12.).kid(icon(one.symbol, 22.))
    };
    let logo = logo.center().fixed().fill(p.tint).ink(p.accent);
    let state = match (one.absent, one.online) {
        (Some(why), _) => why,
        (None, Some(true)) => "Online",
        (None, Some(false)) => "Offline",
        (None, None) => "Paired",
    };
    let known = match one.absent {
        Some(_) => Some(false),
        None => one.online,
    };
    let known = known.map(|on| dot(if on { p.ok } else { p.faint }));
    let state = inline()
        .ink(p.muted)
        .font(if small_page { 11. } else { 12. }, 450)
        .maybe(known)
        .kid(text(state));
    let manage = if one.absent.is_none() && one.online == Some(false) {
        "Reconnect"
    } else {
        "Manage"
    };
    let manage = btn(p, Look::Outline, manage)
        .when(narrow, |el| el.pad((7., 8.)))
        .when(small_page, |el| el.px(11.5))
        .label(format!("{manage} {}", one.name))
        .on(DevicesAction::Manage(one.key.clone()));
    let names = [h3(p, &one.name), small(p, &one.system)];
    let head =
        row()
            .gap(gap)
            .kid_if(!tiny, || logo)
            .kids([block().grow().kids(names), state, manage]);
    let chip = |el: Part<'a>| el.px(12.).pad((4., 8.)).min_h(30.).mb(10.);
    let accounts = one.accounts.iter().enumerate();
    let accounts = accounts.map(|(index, (symbol, words))| {
        chip(btn_with(p, Look::Soft, *symbol, words))
            .on(DevicesAction::Account(one.key.clone(), index))
    });
    let routines = one.routines.iter().enumerate().map(|(index, words)| {
        chip(btn_with(p, Look::Quiet, Symbol::Clock, words))
            .on(DevicesAction::Routine(one.key.clone(), index))
    });
    let sessions = one.sessions.iter().enumerate();
    let sessions = sessions
        .map(|(index, row)| session(p, row, narrow, small_page).when(index == 0, |el| el.mt(5.)));
    let access = one
        .access
        .iter()
        .enumerate()
        .map(|(index, words)| small(p, words).when(index > 0 && !small_page, |el| el.ml(10.)));
    let used = !one.accounts.is_empty() || !one.routines.is_empty();
    let impact = one.impact.as_ref();
    block()
        .pad((20., 0.))
        .border_t(1., p.line)
        .kid(head)
        .maybe(impact.map(|words| para(words).px(13.).ink(p.muted).m((15., 0.))))
        .kid_if(used, || row().wrap().gap(gap).kids(accounts).kids(routines))
        .kids(sessions)
        .kid_if(!one.access.is_empty(), || {
            row().wrap().gap(gap).m((15., 0.)).kids(access)
        })
}

fn session<'a>(p: &'static Palette, one: &'a Row, narrow: bool, small_page: bool) -> Part<'a> {
    let mark = match one.mark {
        Some(mark) => tool_mark(p, mark, 16.),
        None => icon(Symbol::Terminal, 16.),
    };
    let account = one.account.as_ref().filter(|_| !narrow);
    let state = if narrow {
        state_mark(p, one.state, 17., one.phase)
    } else {
        status(p, one.state, one.phase)
    };
    press(p)
        .wide()
        .pad(10.)
        .px(13.)
        .gap(if small_page { 6. } else { 13. })
        .kids([mark, text(&one.title).ellipsis().grow()])
        .maybe(account.map(|(color, words)| badge(p, *color, words)))
        .kid(
            flex()
                .fixed()
                .min_w(if small_page { 0. } else { 140. })
                .kid(state),
        )
        .kid(icon(Symbol::ArrowNe, 14.))
        .label(format!("{} {}", one.title, one.state.name()))
        .on(DevicesAction::Session(one.key.clone()))
}
