//! The list of the page: its title, search and tabs, and its rows.
use super::{Part, Room, TasksAction};
use crate::{theme::Palette, ui::Symbol, view::*};
use egui::{Align, Color32, Id};
use taffy::prelude::{AlignItems, JustifyContent};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    All,
    Suggested,
    Scheduled,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::All, Tab::Suggested, Tab::Scheduled];

    pub fn name(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Suggested => "Suggested",
            Self::Scheduled => "Scheduled",
        }
    }

    /// What a pointer over the tab says.
    pub fn hint(self) -> &'static str {
        match self {
            Self::All => "Your open and completed tasks.",
            Self::Suggested => "Geni’s ideas. You choose what to add.",
            Self::Scheduled => "What Geni runs and when.",
        }
    }

    /// What one entry of the list is called.
    pub fn item(self) -> &'static str {
        match self {
            Self::All => "task",
            Self::Suggested => "suggestion",
            Self::Scheduled => "schedule",
        }
    }

    /// What stands in the list when it has nothing.
    pub fn empty(self) -> &'static str {
        match self {
            Self::All => "No tasks yet",
            Self::Suggested => "No suggestions to review",
            Self::Scheduled => "Nothing scheduled yet",
        }
    }

    /// What the search field asks for.
    pub fn search(self) -> &'static str {
        match self {
            Self::All => "Search tasks",
            Self::Suggested => "Search suggestions",
            Self::Scheduled => "Search schedules",
        }
    }
}

pub struct List<'a> {
    pub tab: Tab,
    /// Manage Tasks is open beside the page.
    pub managing: bool,
    /// The choice of computers, while more than one has tasks, or what else
    /// the list is limited to.
    pub devices: Option<String>,
    /// The words of the search while it is open.
    pub search: Option<Search<'a>>,
    /// The search field opens what else the list can be limited to.
    pub limits: bool,
    /// Where someone says what to run and when.
    pub request: Option<Request<'a>>,
    /// Something that keeps the list from being complete.
    pub note: Option<Notice>,
    pub groups: Vec<Group>,
    /// The key of the row whose page is open.
    pub selected: Option<String>,
    /// That row moves into view in this frame.
    pub reveal: bool,
    /// What stands in the place of the rows when there are none.
    pub none: Option<Nothing>,
    /// Quiet ways on, under the rows.
    pub links: Vec<(&'static str, TasksAction)>,
}

pub struct Search<'a> {
    pub id: Id,
    pub words: &'a mut String,
    pub focused: bool,
}

pub struct Request<'a> {
    pub id: Id,
    pub words: &'a mut String,
    pub focused: bool,
    /// Why nothing was scheduled.
    pub problem: Option<String>,
    /// What happens to the words that went out. Until then nothing else does.
    pub waits: Option<&'static str>,
}

pub struct Notice {
    pub words: String,
    pub button: Option<String>,
}

pub struct Nothing {
    pub words: String,
    /// A search or a choice of computer hides the entries.
    pub clear: bool,
}

pub struct Group {
    pub key: String,
    pub name: String,
    /// How many it has. Of a long one only the first rows are here.
    pub count: usize,
    /// Whether its rows show. `None` for a group that is always open.
    pub open: Option<bool>,
    pub rows: Vec<Row>,
}

/// How many rows of a part stand in the list before someone asks for more.
const ROWS: usize = 100;

/// The parts of a list of which someone wanted to see more.
#[derive(Default)]
pub struct Further(Vec<(String, usize)>);

impl Further {
    /// How many rows of this part show. The chosen one is always among them.
    pub fn rows(&self, key: &str, chosen: Option<usize>) -> usize {
        let asked = self.0.iter().find(|(part, _)| part == key);
        let asked = asked.map_or(ROWS, |(_, rows)| *rows);
        chosen.map_or(asked, |place| asked.max(place + 1))
    }

    pub fn ask(&mut self, key: String) {
        match self.0.iter_mut().find(|(part, _)| *part == key) {
            Some((_, rows)) => *rows += ROWS,
            None => self.0.push((key, 2 * ROWS)),
        }
    }
}

pub struct Row {
    pub key: String,
    pub mark: Mark,
    pub title: String,
    /// What it does now, in the color of its state.
    pub state: Option<(State, String)>,
    /// Where it runs, or a line about it.
    pub detail: String,
    pub time: String,
    /// How far it still is from its place, while it moves there.
    pub away: f32,
}

pub enum Mark {
    /// The mark of a state, and where its spinner starts.
    State(State, f32),
    Icon(Symbol),
}

pub(super) fn list<'a>(p: &'static Palette, mut list: List<'a>, room: Room) -> Part<'a> {
    let width = room.list();
    let request = list.request.take();
    let search = list.search.take();
    let head = head(p, &list, search, width, room);
    let rows = scroller(p, &list, request, width, room);
    col()
        .id("list")
        .fill(p.list)
        .when(room.narrow, |el| el.grow())
        .when(!room.narrow, |el| el.w(width).fixed().border_r(1., p.line))
        .kids([head, rows])
}

/// The room on both sides of the head and of the titles of the groups.
fn sides(width: f32, room: Room) -> f32 {
    match () {
        () if room.narrow && room.window.x <= 380. => 13.,
        () if room.narrow => 17.,
        () if room.tight() => 14.,
        () if width >= 390. => 21.,
        () if width <= 289. => 13.,
        () => 17.,
    }
}

fn head<'a>(
    p: &'static Palette,
    list: &List<'a>,
    search: Option<Search<'a>>,
    width: f32,
    room: Room,
) -> Part<'a> {
    let narrow = room.narrow;
    let tab = list.tab;
    let open = search.is_some();
    col()
        .fixed()
        .fill(p.list)
        .border_b(1., p.line)
        .pad((if narrow { 14. } else { 16. }, sides(width, room), 0.))
        .gap(if narrow { 6. } else { 10. })
        .kid(title(p, open, width, room))
        .kid(manage(p, list.managing))
        .maybe(list.devices.as_ref().map(|words| devices(p, words, narrow)))
        .maybe(search.map(|search| field(p, tab, search, list)))
        .kid(tabs(p, tab, width, room))
}

fn title<'a>(p: &'static Palette, searching: bool, width: f32, room: Room) -> Part<'a> {
    let narrow = room.narrow;
    let tool = |symbol, size, label: &str| {
        btn_icon(p, Look::Plain, symbol, size, label).when(narrow, |el| el.w(37.).min_h(37.))
    };
    // A narrow list has no room for the words.
    let short = narrow && width <= 348.;
    let new = btn_of(
        p,
        Look::Outline,
        [icon(Symbol::Plus, 16.)]
            .into_iter()
            .chain((!short).then(|| text("New task"))),
    )
    .pad((7., 10.))
    .gap(5.)
    .weight(560)
    .when(short, |el| el.min_w(36.).min_h(36.).pad(0.))
    .label("New task")
    .on(TasksAction::New);
    row()
        .gap(4.)
        .min_h(34.)
        .kid(
            h1(p, "Tasks")
                .px(if narrow { 26. } else { 23. })
                .grow()
                .nowrap(),
        )
        .kid(
            tool(Symbol::Search, 16., "Search tasks")
                .selected(searching)
                .on(TasksAction::Search),
        )
        .kid(new)
        .kid_if(narrow, || {
            tool(Symbol::Terminal, 19., "Browse sessions").on(TasksAction::Browse)
        })
        .kid_if(room.phone, || mobile_geni(p).ml(0.).on(TasksAction::Geni))
}

/// The way to talk with Geni about the whole list.
fn manage<'a>(p: &'static Palette, managing: bool) -> Part<'a> {
    btn_of(
        p,
        Look::Soft,
        [
            orb(19.),
            text("Manage Tasks"),
            icon(Symbol::ArrowNe, 14.).to_end(),
        ],
    )
    .wide()
    .justify(JustifyContent::FLEX_START)
    .gap(8.)
    .pad((7., 11.))
    .min_h(35.)
    .when(managing, |el| el.inset(0., 0., 1., p.accent_line))
    .label("Manage Tasks")
    .selected(managing)
    .on(TasksAction::Manage)
}

fn devices<'a>(p: &'static Palette, words: &str, narrow: bool) -> Part<'a> {
    choice(p, "Filter by device", words, Some(Symbol::Monitor), false)
        .pad((2., 6.))
        .align_self(taffy::prelude::AlignSelf::START)
        .when(narrow, |el| el.min_h(35.).px(13.5))
        .id("filter")
        .on(TasksAction::Filter)
}

/// The search field. It can also open what else the list can be limited to.
fn field<'a>(p: &'static Palette, tab: Tab, search: Search<'a>, list: &List<'_>) -> Part<'a> {
    // The menu hangs from the choice of computers when there is one.
    let anchor = list.devices.is_none();
    let tool = |symbol, label: &str, action| {
        press(p)
            .hover(|skin| {
                skin.ink(p.ink);
            })
            .kid(icon(symbol, 16.))
            .label(label)
            .tip(label)
            .on(action)
    };
    let limits = tool(Symbol::Filter, "Filter tasks", TasksAction::Filter).ink(p.muted);
    row()
        .gap(8.)
        .min_h(32.)
        .pad((2., 10.))
        .radius(8.)
        .border(1., if search.focused { p.accent } else { p.border })
        .fill(p.field)
        .ink(p.muted)
        .kids([
            icon(Symbol::Search, 15.),
            input(p, search.id, search.words, tab.search(), 13.),
        ])
        .maybe(
            list.limits
                .then(|| if anchor { limits.id("filter") } else { limits }),
        )
        .kid(tool(Symbol::SmallX, "Close search", TasksAction::Search))
}

fn tabs<'a>(p: &'static Palette, now: Tab, width: f32, room: Room) -> Part<'a> {
    let (size, gap) = match () {
        () if room.narrow => (13., 5.),
        () if room.tight() => (12., 7.),
        () if width <= 289. => (12.5, 3.),
        () => (13., 3.),
    };
    let tabs = Tab::ALL.into_iter().map(|tab| {
        let on = tab == now;
        let share = if tab == Tab::All { 1. } else { 1.5 };
        press(p)
            .h(38.)
            .px(size)
            .weight(if on { 640 } else { 550 })
            .ink(if on { p.accent } else { p.muted })
            .nowrap()
            .radius(0.)
            .pad(0.)
            .flexes(share, 1., 0.)
            .min_w(0.)
            .hover(move |skin| {
                if !on {
                    skin.ink(p.ink);
                }
            })
            .kid(text(tab.name()))
            .kid_if(on, || {
                block()
                    .at(None, Some(6.), Some(-1.), Some(6.))
                    .h(2.)
                    .radius(10.)
                    .fill(p.accent)
            })
            .role(egui::WidgetType::SelectableLabel)
            .label(tab.name())
            .tip(tab.hint())
            .selected(on)
            .on(TasksAction::Tab(tab))
    });
    row().gap(gap).m((0., -4.)).kids(tabs)
}

fn scroller<'a>(
    p: &'static Palette,
    list: &List<'a>,
    request: Option<Request<'a>>,
    width: f32,
    room: Room,
) -> Part<'a> {
    let tab = list.tab;
    let empty = list.groups.iter().all(|group| group.count == 0);
    // Each tab keeps the place where someone left it.
    block()
        .id(("rows", tab))
        .scroll()
        .grow()
        .pad((0., 0., 14.))
        // Where the rows are measured from.
        .kid(block().h(0.).id(("top", tab)))
        .maybe(request.map(|request| {
            let name = "What should Geni do and when?";
            let sends = TasksAction::Request(String::new());
            asking(p, request, "Schedule task", sends, name, 1)
        }))
        .maybe(list.note.as_ref().map(|note| warning(p, note)))
        .kids(list.groups.iter().map(|part| {
            let selected = list.selected.as_deref();
            group(p, part, selected.map(|key| (key, list.reveal)), width, room)
        }))
        .maybe(
            list.none
                .as_ref()
                .filter(|_| empty)
                .map(|none| nothing(p, none)),
        )
        .kids(list.links.iter().map(|(words, action)| {
            block()
                .pad((6., sides(width, room), 0.))
                .kid(btn(p, Look::Quiet, *words).on(action.clone()))
        }))
}

/// The box where someone says what to run and when. `rows` is the height that
/// it starts with.
pub(super) fn asking<'a>(
    p: &'static Palette,
    request: Request<'a>,
    send: &str,
    sends: TasksAction,
    name: &'static str,
    rows: u8,
) -> Part<'a> {
    let ready = !request.words.trim().is_empty() && request.waits.is_none();
    let field = Message {
        id: request.id,
        name,
        hint: "Review builds daily at 9 AM",
        size: 13.,
        line: 1.5,
        pad: 0.,
        tallest: 112.,
    };
    let field = message(p, field, request.words);
    let send = btn_send(p, send, ready).on(sends);
    let line = row().gap(9.).fill(p.field);
    // A box of several lines keeps its words at the top.
    let (line, field, send) = if rows > 1 {
        let edge = if request.focused { p.accent } else { p.line };
        (
            line.align(AlignItems::FLEX_START)
                .pad((11., 11., 9.))
                .radius(12.)
                .border(1., edge),
            block()
                .grow()
                .min_h(f32::from(rows) * 19.5)
                .kid(field.wide()),
            send.align_self(AlignItems::FLEX_END),
        )
    } else {
        let edge = if request.focused { p.accent } else { p.border };
        (
            line.align(AlignItems::CENTER)
                .pad((7., 8., 7., 11.))
                .radius(10.)
                .border(1., edge),
            field,
            send,
        )
    };
    let line = line.kids([orb(19.), field, send]);
    block()
        .pad((if rows > 1 { 8. } else { 14. }, 14., 0.))
        .kid(line)
        .maybe(
            request
                .waits
                .map(|words| small(p, words).mt(7.).role(egui::WidgetType::Label)),
        )
        .maybe(request.problem.map(|words| {
            small(p, words)
                .mt(7.)
                .ink(p.peach)
                .role(egui::WidgetType::Label)
        }))
}

fn nothing<'a>(p: &'static Palette, none: &Nothing) -> Part<'a> {
    col()
        .align(AlignItems::CENTER)
        .gap(10.)
        .pad((40., 17.))
        .px(13.)
        .line(1.6)
        .ink(p.muted)
        .text_align(Align::Center)
        .kid(text(&none.words))
        .kid_if(none.clear, || {
            btn(p, Look::Text, "Clear filters").on(TasksAction::Clear)
        })
}

fn warning<'a>(p: &'static Palette, note: &Notice) -> Part<'a> {
    row()
        .m((12., 17.))
        .pad(12.)
        .radius(9.)
        .fill(p.warn_bg)
        .ink(p.warn)
        .px(13.)
        .line(1.55)
        .kid(text(&note.words).grow())
        .maybe(
            note.button
                .as_ref()
                .map(|words| btn(p, Look::Text, words).ink(p.warn).on(TasksAction::Note)),
        )
}

/// `selected` is the row whose page is open, and whether it moves into view.
fn group<'a>(
    p: &'static Palette,
    group: &Group,
    selected: Option<(&str, bool)>,
    width: f32,
    room: Room,
) -> Part<'a> {
    let shown = group.open != Some(false);
    let left = group.count.saturating_sub(group.rows.len());
    let rows = group.rows.iter().filter(|_| shown);
    block()
        .kid(caption(p, group, width, room))
        .kids(rows.map(|row| match selected {
            Some((key, reveal)) if key == row.key => {
                entry(p, row, true, width, room).when(reveal, |el| el.reveal(None))
            }
            _ => entry(p, row, false, width, room),
        }))
        .kid_if(shown && left > 0, || {
            block().pad((6., sides(width, room))).kid(
                btn(p, Look::Quiet, format!("Show {} more", left.min(ROWS)))
                    .on(TasksAction::Further(group.key.clone())),
            )
        })
}

/// The title over a group. It opens and closes the group when it can.
fn caption<'a>(p: &'static Palette, group: &Group, width: f32, room: Room) -> Part<'a> {
    let top = if room.narrow { 15. } else { 16. };
    let sides = match () {
        () if width >= 390. => 21.,
        () => 19.,
    };
    let words = [
        text(group.name.to_uppercase()),
        text(group.count.to_string())
            .weight(550)
            .ink(p.faint)
            .tabular(),
    ];
    let line = |el: Part<'a>| {
        el.gap(7.)
            .pad((top, sides, 7.))
            .font(11., 635)
            .line(1.4)
            .spacing(0.6)
            .ink(p.muted)
            .kids(words)
    };
    let Some(open) = group.open else {
        return line(row());
    };
    let chevron = if open { Symbol::Chevron } else { Symbol::Right };
    line(press(p).justify(JustifyContent::FLEX_START))
        .hover(|skin| {
            skin.ink(p.ink);
        })
        .kid(icon(chevron, 13.))
        .label(format!("{} {}", group.name, group.count))
        .selected(open)
        .on(TasksAction::Fold(group.key.clone()))
}

/// The room in a row, the space between its parts and the size of its title
/// and of its second line.
fn measure(width: f32, room: Room) -> ((f32, f32), f32, f32, f32) {
    let wide = width >= 390.;
    let thin = width <= 289.;
    let pad = match () {
        () if room.narrow => (13., 13.),
        () if wide => (14., 12.),
        () if thin => (10., 8.),
        () => (11., 10.),
    };
    let gap = match () {
        () if wide => 12.,
        () if thin => 8.,
        () => 10.,
    };
    let title = match () {
        () if wide => 14.5,
        () if thin => 13.5,
        () => 14.,
    };
    let meta = if wide { 12.5 } else { 12. };
    (pad, gap, title, meta)
}

fn entry<'a>(p: &'static Palette, line: &Row, selected: bool, width: f32, room: Room) -> Part<'a> {
    let (pad, gap, title, meta) = measure(width, room);
    let shown = selected && !room.narrow;
    let mark = match line.mark {
        Mark::State(state, phase) => state_mark(p, state, 17., phase),
        Mark::Icon(symbol) => icon(symbol, 17.).ink(if shown { p.accent } else { p.muted }),
    };
    let detail = |words: &str| {
        text(words)
            .font(meta, 450)
            .line(1.45)
            .spacing(-0.1)
            .ink(p.muted)
    };
    let body = block()
        .grow()
        .kid(
            text(&line.title)
                .font(title, 570)
                .line(1.4)
                .spacing(-0.12)
                .ink(p.ink)
                .words(Wrap::Lines(2)),
        )
        .kid(match &line.state {
            Some((state, words)) => row().gap(if width <= 289. { 6. } else { 8. }).mt(5.).kids([
                text(words)
                    .font(12., 525)
                    .line(1.3)
                    .ink(state.color(p))
                    .nowrap()
                    .no_shrink(),
                row()
                    .gap(if width <= 289. { 5. } else { 7. })
                    .min_w(0.)
                    .kids([detail("·").no_shrink(), detail(&line.detail).ellipsis()]),
            ]),
            // `.meta`
            None => detail(&line.detail)
                .weight(440)
                .spacing(0.)
                .mt(5.)
                .words(Wrap::Lines(2)),
        });
    let when = time(p, &line.time)
        .px(11.5)
        .weight(440)
        .spacing(-0.18)
        .ink(p.faint)
        .tabular()
        .pad((2., 0., 0.))
        .no_shrink();
    press(p)
        .css(|css| css.justify_self = None)
        .justify(JustifyContent::FLEX_START)
        .align(AlignItems::FLEX_START)
        .m((2., 9.))
        .pad(pad)
        .min_h(62.)
        .gap(gap)
        .radius(10.)
        .border(1., Color32::TRANSPARENT)
        .hover(|skin| {
            skin.fill(p.raised);
        })
        .when(shown, |el| {
            el.fill(p.picked)
                .border(1., p.accent_line.gamma_multiply(0.65))
                .hover(|_| {})
        })
        .when(line.away != 0., |el| {
            el.css(|css| css.inset.top = taffy::prelude::length(line.away))
                .z(1)
        })
        .kid(mark.mt(2.))
        .kid(body)
        .kid_if(!line.time.is_empty(), || when)
        .label(line.title.clone())
        .id(("row", &line.key))
        .selected(selected)
        .on(TasksAction::Row(line.key.clone()))
        .on_context(TasksAction::RowMenu(line.key.clone()))
}

#[cfg(test)]
mod tests {
    use super::{Further, ROWS};

    #[test]
    fn a_long_part_grows_on_request_and_shows_the_chosen_task() {
        let mut further = Further::default();
        assert_eq!(further.rows("open", None), ROWS);
        assert_eq!(further.rows("open", Some(4_000)), 4_001);
        further.ask("open".into());
        further.ask("open".into());
        assert_eq!(further.rows("open", Some(3)), 3 * ROWS);
        assert_eq!(further.rows("done", None), ROWS);
    }
}
