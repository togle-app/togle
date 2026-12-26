//! A suggestion or a schedule, and what the page says when nothing is open.
use super::{Part, Room, Slot, Tab, TasksAction, task};
use crate::{theme::Palette, ui::Symbol, view::*};
use egui::Color32;

pub struct Entry<'a> {
    /// Each one keeps the place where someone left it.
    pub key: String,
    /// The account it belongs to, with its color.
    pub account: Option<(Color32, String)>,
    pub title: String,
    /// What it does now.
    pub standing: Option<Standing>,
    /// When it runs or where it comes from.
    pub line: String,
    pub text: String,
    pub buttons: Vec<Press>,
    /// Why something is not as someone expects it.
    pub warning: Option<String>,
    /// What belongs to it, such as the runs of a schedule.
    pub parts: Vec<Section<'a>>,
}

pub struct Standing {
    pub state: State,
    pub words: String,
    /// The icon and the name of its computer.
    pub device: Option<(Symbol, String)>,
}

pub struct Press {
    pub look: Look,
    pub symbol: Option<Symbol>,
    pub words: String,
    /// It leads to another page.
    pub leads: bool,
    pub enabled: bool,
}

/// A titled list below the buttons.
pub struct Section<'a> {
    pub title: String,
    pub rows: Vec<Line<'a>>,
    /// What it says without rows.
    pub none: String,
}

pub struct Line<'a> {
    pub key: String,
    pub state: State,
    pub phase: f32,
    pub title: String,
    pub detail: String,
    pub time: String,
    /// A press on it opens something.
    pub opens: bool,
    /// What it opened, below it.
    pub below: Option<Slot<'a>>,
}

pub(super) fn entry<'a>(p: &'static Palette, entry: Entry<'a>, room: Room) -> Part<'a> {
    let account = entry
        .account
        .map(|(color, name)| badge(p, color, name).px(13.).gap(6.).ellipsis());
    let bar = task::top(p, room)
        .kid_if(room.narrow, || {
            task::bar_icon(p, Symbol::Back, "Back to list", room).on(TasksAction::Back)
        })
        .maybe(account)
        .kid(space())
        .kid_if(room.phone, || mobile_geni(p).ml(0.).on(TasksAction::Geni));
    let buttons = entry.buttons.into_iter().enumerate();
    let buttons: Vec<_> = buttons
        .map(|(index, press)| button(p, press).on(TasksAction::Press(index)))
        .collect();
    let body = task::content(room)
        .id(("entry", entry.key))
        .gap(17.)
        .kid(task::heading(p, entry.title, room))
        .maybe(entry.standing.map(|data| standing(p, data)))
        .kid_if(!entry.line.is_empty(), || para(entry.line).selectable())
        .kid_if(!entry.text.is_empty(), || task::words(entry.text))
        .maybe(entry.warning.map(|words| task::warning(p, words).m(0.)))
        .kid_if(!buttons.is_empty(), || row().wrap().kids(buttons))
        .kids(entry.parts.into_iter().map(|part| section(p, part)));
    col().kids([bar, body])
}

fn button<'a>(p: &'static Palette, press: Press) -> Part<'a> {
    let leads = press.leads.then(|| icon(Symbol::ArrowNe, 14.));
    let symbol = press.symbol.map(|symbol| icon(symbol, 16.));
    let words = Some(text(press.words));
    btn_of(p, press.look, [symbol, words, leads].into_iter().flatten()).disabled(!press.enabled)
}

fn standing<'a>(p: &'static Palette, data: Standing) -> Part<'a> {
    row()
        .kid(state_mark(p, data.state, 17., 0.))
        .kid(strong(p, data.words))
        .maybe(data.device.map(|(symbol, name)| {
            inline()
                .nowrap()
                .min_w(0.)
                .kids([icon(symbol, 15.), text(name).ellipsis().min_w(0.)])
        }))
}

fn section<'a>(p: &'static Palette, part: Section<'a>) -> Part<'a> {
    let empty = part.rows.is_empty();
    block()
        .mt(8.)
        .kid(cap(p, part.title).pad((0., 0., 8.)))
        .kid_if(empty, || text(part.none).px(13.).ink(p.muted))
        .kids(part.rows.into_iter().flat_map(|line| {
            let below = line.below.map(|slot| {
                let slot = flow(("below", &line.key), slot);
                block().pad((12., 4., 16., 32.)).kid(slot)
            });
            let open = below.is_some();
            let row = press(p)
                .wide()
                .justify(taffy::prelude::JustifyContent::FLEX_START)
                .gap(11.)
                .pad((9., 4.))
                .radius(0.)
                .border_b(1., p.line)
                .kids([
                    state_mark(p, line.state, 17., line.phase),
                    block().grow().kids([
                        text(line.title).font(13.5, 560).line(1.4).ink(p.ink),
                        small(p, line.detail).mt(2.),
                    ]),
                    time(p, line.time).ink(p.faint).no_shrink(),
                ]);
            let row = if line.opens {
                row.selected(open).on(TasksAction::Run(line.key))
            } else {
                row.hover(|_| {}).role(egui::WidgetType::Other)
            };
            [Some(row), below].into_iter().flatten()
        }))
}

/// The page while the list has nothing. `filtered` says whether something
/// hides its rows, and nothing while the list is still being read.
pub(super) fn vacant<'a>(
    p: &'static Palette,
    tab: Tab,
    filtered: Option<bool>,
    room: Room,
) -> Part<'a> {
    let name = match tab {
        Tab::All => "Tasks",
        Tab::Suggested => "Suggested",
        Tab::Scheduled => "Scheduled",
    };
    let page = col().kid(task::top(p, room).kid(text(name).grow()));
    let Some(filtered) = filtered else {
        return page;
    };
    let (symbol, words) = match tab {
        Tab::All => (Symbol::Tasks, "Add a task or accept one from Suggested."),
        Tab::Suggested => (
            Symbol::GeniSpark,
            "Follow-ups from Inbox and Calendar will appear here.",
        ),
        Tab::Scheduled => (Symbol::Clock, "Tell Geni what to do and when to run it."),
    };
    let (title, words) = if filtered {
        let title = format!("No matching {}s", tab.item());
        (title, "Try a different search or device.")
    } else {
        (tab.empty().to_owned(), words)
    };
    let button = match (filtered, tab) {
        (true, _) => Some(("Clear filters", TasksAction::Clear)),
        (false, Tab::All) => Some(("Add task", TasksAction::New)),
        (false, _) => None,
    };
    let button = button.map(|(words, action)| btn(p, Look::Soft, words).on(action));
    page.kid(empty(p, icon(symbol, 29.), &title, words).maybe(button))
}
