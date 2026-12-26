//! What Geni keeps apart from its ordinary chat: the Geni sessions and the
//! conversations about a message or an event. It takes the panel of Ask Geni.
use crate::{
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::*,
};
use egui::{Align, Id};
use taffy::prelude::{AlignItems, JustifyContent};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Section {
    #[default]
    Geni,
    Inbox,
    Calendar,
    /// Meetings that Geni followed. They stay on the computer that heard them.
    Live,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Self::Geni => "Geni",
            Self::Inbox => "Inbox",
            Self::Calendar => "Calendar",
            Self::Live => "Live",
        }
    }
}

pub struct Library<'a> {
    pub section: Section,
    /// The phone shows no meetings that a desktop heard.
    pub live: bool,
    pub query: &'a mut String,
    /// The agents that can become a Geni session show instead of the Geni
    /// sessions.
    pub convert: bool,
    /// An agent can be made a Geni session here.
    pub converts: bool,
    /// It picks one of the Geni sessions that lead the agent of a task.
    pub task: bool,
    /// Geni follows a meeting now.
    pub meeting: bool,
    pub rows: Vec<Row>,
    /// Pinned conversations, below the Geni sessions.
    pub pinned: Vec<Row>,
    /// How many more conversations match.
    pub rest: usize,
    /// The search has the cursor.
    pub typing: bool,
}

pub struct Row {
    pub key: String,
    pub mark: Mark,
    pub title: String,
    pub about: String,
    /// Why a press can't do anything now.
    pub can: Result<(), String>,
    /// Whether it is pinned. `None` can't be pinned.
    pub pinned: Option<bool>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mark {
    Geni,
    Agent(AgentMark),
    Symbol(Symbol),
}

#[derive(Clone, Debug, PartialEq)]
pub enum LibraryAction {
    /// To the conversation of Ask Geni.
    Back,
    Close,
    Section(Section),
    NewLead,
    /// Shows the agents that can become a Geni session, or goes back.
    Convert(bool),
    /// Asks about everything in the Inbox or in the Calendar.
    Ask(Section),
    /// The agents of the accounts behind the Inbox or the Calendar.
    Accounts(Section),
    /// The meeting that goes on, or the place where one starts.
    Live,
    Open(String),
    Pin(String, bool),
    /// To the Inbox or the Calendar.
    Page,
}

type Part<'a> = El<'a, LibraryAction>;

pub fn id() -> Id {
    Id::new("session-library")
}

/// Where the search is written.
pub fn search_id() -> Id {
    id().with("search")
}

/// `<SessionLibrary>`
pub fn panel<'a>(p: &'static Palette, narrow: bool, page: Library<'a>) -> Part<'a> {
    let title = match page.task {
        true => "Choose a Geni session",
        false => "Geni sessions",
    };
    let footer = footer(p, &page);
    let body = col()
        .align(AlignItems::STRETCH)
        .flexes(1., 1., 0.)
        .min_h(0.)
        .pad((14., 15.))
        .scrolls(Scroll::default())
        .id("library-body")
        .kid(body(p, page));
    col()
        .align(AlignItems::STRETCH)
        .fill(p.list)
        .ink(p.body)
        .label(title)
        .role(egui::WidgetType::Window)
        .kids([head(p, narrow, title), body])
        .maybe(footer)
}

fn head<'a>(p: &'static Palette, narrow: bool, title: &str) -> Part<'a> {
    let (pad, tall) = match narrow {
        true => ((9., 13.), 53.),
        false => ((13., 15.), 61.),
    };
    let button = |symbol, label: &str| btn_icon(p, Look::Plain, symbol, 16., label);
    row()
        .gap(4.)
        .pad(pad)
        .min_h(tall)
        .no_shrink()
        .border_b(1., p.line)
        .kids([
            button(Symbol::Back, "Back to Ask Geni").on(LibraryAction::Back),
            h2(p, title).px(19.).ellipsis().grow().ml(4.),
            button(Symbol::SmallX, "Close Ask Geni").on(LibraryAction::Close),
        ])
}

fn body<'a>(p: &'static Palette, page: Library<'a>) -> Part<'a> {
    let Library {
        section,
        live,
        query,
        convert,
        converts: _,
        task,
        meeting: _,
        rows,
        pinned,
        rest,
        typing,
    } = page;
    let searched = !query.trim().is_empty();
    let area = matches!(section, Section::Inbox | Section::Calendar) && !task;
    let sections = [Section::Geni, Section::Inbox, Section::Calendar]
        .into_iter()
        .chain(live.then_some(Section::Live));
    let options = sections.map(|one| (one, one.name(), None));
    let tabs = seg(p, &section, options, LibraryAction::Section)
        .each(|el| el.stretch().justify(JustifyContent::CENTER).pad((6., 4.)))
        .mb(12.);
    let says = match () {
        () if convert => Some(
            "Choose an agent to coordinate the work. Its terminal, history and task will stay together.",
        ),
        () if section == Section::Live => {
            Some("Private meeting questions and notes are only available on this desktop.")
        }
        () => None,
    };
    let bare = rows.is_empty() && pinned.is_empty();
    // The room below the search is the larger of the two margins that meet
    // there.
    let below = match () {
        () if says.is_some() || bare => 0.,
        () => 6.,
    };
    let find = row()
        .h(37.)
        .no_shrink()
        .gap(8.)
        .pad((2., 10.))
        .radius(8.)
        .fill(p.field)
        .border(1., if typing { p.accent } else { p.border })
        .ink(p.muted)
        .mb(below)
        .kids([
            icon(Symbol::Search, 16.),
            input_in(
                p,
                p.ink,
                search_id(),
                "Search Geni sessions",
                query,
                match convert {
                    true => "Find an agent…",
                    false => "Search sessions…",
                },
                13.,
            ),
        ]);
    let heading = || {
        row().gap(7.).m((20., 8., 4.)).ink(p.muted).kids([
            icon(Symbol::Pin, 14.),
            text("Pinned").font(12., 580).line_px(15.).spacing(-0.24),
        ])
    };
    let kept = !pinned.is_empty();
    col()
        .align(AlignItems::STRETCH)
        .kid_if(!task, || tabs)
        .kid_if(area, || shortcut(p, section))
        .kid_if(area, || account_link(p, section))
        .kid(find)
        .maybe(says.map(|words| para(words).px(13.).line(1.5).ink(p.muted).m((10., 3.))))
        .kids(rows.into_iter().map(|one| row_of(p, one)))
        .kid_if(kept, heading)
        .kids(pinned.into_iter().map(|one| row_of(p, one)))
        .kid_if(rest > 0, || {
            let words = format!("{rest} older conversations. Search to find them.");
            small(p, words).m((12., 8.))
        })
        .kid_if(bare, || {
            let above = if says.is_some() { 18. } else { 28. };
            nothing_here(p, section, searched, task, convert).m((above, 0., 14.))
        })
}

/// `.area-shortcut`: asks about everything in one place.
fn shortcut<'a>(p: &'static Palette, section: Section) -> Part<'a> {
    let title = match section {
        Section::Inbox => "Ask about Inbox",
        _ => "Ask about Calendar",
    };
    let words = block()
        .grow()
        .kid(text(title).font(14., 600).line(1.3).ink(p.ink))
        .kid(
            text("All accounts")
                .font(12., 440)
                .line(1.4)
                .ink(p.muted)
                .mt(3.),
        );
    press(p)
        .justify(JustifyContent::FLEX_START)
        .gap(11.)
        .pad(12.)
        .radius(11.)
        .fill(p.tint)
        .border(1., p.accent_line)
        .no_shrink()
        .hover(|skin| skin.fill = p.raised)
        .kids([orb(25.), words, icon(Symbol::Right, 15.).ink(p.muted)])
        .label(title)
        .on(LibraryAction::Ask(section))
}

/// `.account-link`
fn account_link<'a>(p: &'static Palette, section: Section) -> Part<'a> {
    press(p)
        .justify(JustifyContent::FLEX_START)
        .gap(9.)
        .pad(10.)
        .m((3., 0., 8.))
        .px(13.)
        .ink(p.muted)
        .no_shrink()
        .kids([
            icon(Symbol::Bot, 16.),
            text("Account agents").line(1.3).grow(),
            icon(Symbol::Right, 14.),
        ])
        .label("Account agents")
        .on(LibraryAction::Accounts(section))
}

fn footer<'a>(p: &'static Palette, page: &Library<'_>) -> Option<Part<'a>> {
    if page.task {
        return None;
    }
    let wide = |el: Part<'a>| el.min_h(36.).px(13.).stretch();
    let buttons = match page.section {
        Section::Geni => {
            let new = btn_with(p, Look::Soft, Symbol::Plus, "New Geni session");
            let other = match page.convert {
                true => btn_with(p, Look::Text, Symbol::Left, "Back to Geni sessions"),
                false => btn_with(p, Look::Text, Symbol::Branch, "Convert an agent"),
            };
            let new = (!page.convert).then(|| wide(new).on(LibraryAction::NewLead));
            let other = (page.converts || page.convert)
                .then(|| wide(other).on(LibraryAction::Convert(!page.convert)));
            new.into_iter().chain(other).collect::<Vec<_>>()
        }
        Section::Live => {
            let words = match page.meeting {
                true => "Return to meeting",
                false => "Open live support",
            };
            let open = btn_with(p, Look::Soft, Symbol::Mic, words);
            vec![wide(open).on(LibraryAction::Live)]
        }
        Section::Inbox | Section::Calendar => return None,
    };
    let footer = col()
        .align(AlignItems::STRETCH)
        .no_shrink()
        .gap(5.)
        .pad((12., 15.))
        .border_t(1., p.line)
        .kids(buttons);
    Some(footer)
}

fn row_of<'a>(p: &'static Palette, one: Row) -> Part<'a> {
    let thread = one.pinned.is_some();
    let mark = match one.mark {
        Mark::Geni => orb(30.),
        Mark::Agent(mark) => tool_mark(p, mark, 16.),
        Mark::Symbol(symbol) => icon(symbol, 17.).ink(p.muted),
    };
    let about = text(&one.about)
        .font(12., 440)
        .line(1.4)
        .ink(p.muted)
        .mt(3.);
    let words = block()
        .grow()
        .min_w(0.)
        .kid(text(&one.title).font(14., 600).line(1.3).ink(p.ink))
        .kid(about.when(thread, El::ellipsis));
    let why = one.can.as_ref().err().cloned();
    let press = press(p)
        .justify(JustifyContent::FLEX_START)
        .gap(11.)
        .pad((13., 8.))
        .no_shrink()
        .hover(|skin| {
            skin.fill(p.raised);
        })
        .kids([mark, words])
        .kid_if(!thread, || icon(Symbol::Right, 15.).ink(p.muted))
        .id(&one.key)
        .label(format!("{}, {}", one.title, one.about))
        .when(why.is_some(), |el| {
            el.disabled(true).tip(why.clone().unwrap_or_default())
        })
        .on(LibraryAction::Open(one.key.clone()));
    let Some(pinned) = one.pinned else {
        return press.wide().radius(0.).border_b(1., p.line);
    };
    let (look, words) = match pinned {
        true => (Look::Soft, "Unpin conversation"),
        false => (Look::Quiet, "Pin conversation"),
    };
    row()
        .gap(9.)
        .no_shrink()
        .border_b(1., p.line)
        .kid(press.radius(7.).grow().min_w(0.))
        .kid(
            btn_icon(p, look, Symbol::Pin, 16., words)
                .selected(pinned)
                .on(LibraryAction::Pin(one.key, !pinned)),
        )
}

/// `.library-empty`
fn nothing_here<'a>(
    p: &'static Palette,
    section: Section,
    searched: bool,
    task: bool,
    convert: bool,
) -> Part<'a> {
    let symbol = match section {
        Section::Geni => Symbol::Branch,
        Section::Inbox => Symbol::Mail,
        Section::Calendar => Symbol::Calendar2,
        Section::Live => Symbol::Mic,
    };
    let title = match section {
        _ if searched => "No matching sessions",
        _ if task => "No available Geni session",
        _ if convert => "No available agents",
        Section::Geni => "No Geni sessions yet",
        Section::Live => "No live sessions yet",
        _ => "No conversations yet",
    };
    let line = |words: &str| para(words).px(13.).ink(p.muted);
    let more = match section {
        Section::Geni if !task && !convert => Some((
            "Create a session to coordinate your agents, or convert an existing agent.",
            None,
        )),
        Section::Inbox => Some((
            "Draft with Geni or ask about a message.",
            Some("Open Inbox"),
        )),
        Section::Calendar => Some((
            "Prepare a brief or ask Geni about an event.",
            Some("Open Calendar"),
        )),
        _ => None,
    };
    col()
        .align(AlignItems::CENTER)
        .gap(10.)
        .text_align(Align::Center)
        .kid(icon(symbol, 24.).ink(p.accent))
        .kid(strong(p, title))
        .kid_if(task && !searched, || {
            line("Close this panel and check the current task link.")
        })
        .when(!searched, |el| {
            let Some((words, open)) = more else {
                return el;
            };
            let el = el.kid(line(words));
            let Some(open) = open else {
                return el;
            };
            let open = [text(open), icon(Symbol::ArrowRight, 14.)];
            el.kid(btn_of(p, Look::Text, open).on(LibraryAction::Page))
        })
}
