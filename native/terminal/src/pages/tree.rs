//! The sessions of every computer: a tree in the sidebar, and a wide list of
//! them with a search and filters.
use crate::{
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::*,
};
use egui::{Color32, Id};
use taffy::prelude::{AlignItems, JustifyContent};

pub mod ask;
pub mod browse;
pub mod folders;
pub mod foot;
pub mod form;
mod kept;
mod keys;
pub mod link;
pub mod profiles;
pub mod start;
pub mod task;
pub use kept::Kept;
pub use keys::keys;

/// What someone did in the tree or in the list. Texts are the keys of rows.
#[derive(Clone, Debug, PartialEq)]
pub enum TreeAction {
    /// Opens the wide list.
    Browse,
    Usage,
    NewSession,
    /// Opens or closes a computer, a folder or a part of one.
    Fold(String),
    Session(String),
    Continue(String),
    /// The settings of a computer.
    Device(String),
    /// A folder that has no session.
    Folder(String),
    Terminal(String),
    Agent(String),
    /// A quiet line below the sessions of a computer.
    Line(String),
    Profiles,
    Devices,
    Geni,
    Show(Filter),
    ClearSearch,
    /// Shows the sessions of every computer and state again.
    ShowAll,
    /// Someone read what went wrong.
    Dismiss,
    /// Reviews the update that waits.
    Update,
}

/// The computers with everything in them, in their order.
#[derive(Default, PartialEq)]
pub struct Tree {
    pub computers: Vec<Computer>,
}

#[derive(PartialEq)]
pub struct Computer {
    pub key: String,
    pub symbol: Symbol,
    pub name: String,
    pub live: bool,
    pub tip: String,
    pub open: bool,
    pub branches: Vec<Branch>,
}

#[derive(PartialEq)]
pub enum Branch {
    Folder(Folder),
    Session(Session),
    Line(Line),
}

/// A folder of a computer, a group that someone made or a part of one.
#[derive(PartialEq)]
pub struct Folder {
    pub key: String,
    pub name: String,
    /// Its name for a screen reader, also with the computer.
    pub label: String,
    pub tip: String,
    pub symbol: Symbol,
    pub pinned: bool,
    pub open: bool,
    /// There is nothing in it. A closed folder can leave its branches out.
    pub bare: bool,
    /// Something is held over it that it can take.
    pub aimed: bool,
    pub starters: Option<Starters>,
    pub branches: Vec<Branch>,
}

/// The buttons for a new terminal and a new agent in a folder.
#[derive(Clone, PartialEq)]
pub struct Starters {
    pub folder: String,
    pub computer: String,
    /// Why there can be no new terminal, or no new agent.
    pub terminal: Result<(), String>,
    pub agent: Result<(), String>,
}

#[derive(PartialEq)]
pub struct Session {
    pub key: String,
    /// The agent in it. A terminal has none, and neither has an agent that
    /// nobody can name.
    pub mark: Option<AgentMark>,
    /// Stands in the place of a missing mark. The one of a linked task stays
    /// beside a mark.
    pub symbol: Symbol,
    pub title: String,
    /// Only the wide list has room for it.
    pub account: String,
    /// It coordinates linked sessions, so it has a tag in place of the
    /// account.
    pub geni: bool,
    /// `None` rests.
    pub state: Option<State>,
    /// It said something that nobody has seen, and rests now.
    pub fresh: bool,
    pub queued_start: bool,
    pub phase: f32,
    pub tip: String,
    pub chosen: bool,
    /// It was chosen a moment ago and has to be in sight.
    pub seek: bool,
    pub held: bool,
}

/// What a computer says about its sessions, or a press that changes which
/// ones it shows.
#[derive(PartialEq)]
pub struct Line {
    pub key: String,
    pub symbol: Option<Symbol>,
    pub words: String,
    pub press: bool,
}

/// Which sessions the list shows.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Filter {
    #[default]
    #[serde(alias = "Recent")]
    All,
    Working,
    Waiting,
    /// An agent has an answer that nobody has seen.
    Review,
}

impl Filter {
    pub const ALL: [Self; 4] = [Self::All, Self::Working, Self::Waiting, Self::Review];

    pub fn name(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Working => "Working",
            Self::Waiting => "Waiting",
            Self::Review => "Review",
        }
    }
}

/// The wide list.
pub struct List<'a> {
    pub tree: &'a Tree,
    /// The computers whose sessions it shows. Empty while there is only one,
    /// so there is nothing to choose.
    pub devices: String,
    pub search: &'a mut String,
    pub show: Filter,
    /// Nothing fits the search and the filter.
    pub empty: bool,
    /// Agent profiles can be managed here.
    pub profiles: bool,
}

/// The room around the list, which decides how close its parts stand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// The width of the whole window.
    pub window: f32,
    /// The width beside the sidebar and the panel of Geni.
    pub page: f32,
    pub narrow: bool,
    /// The search has the cursor.
    pub typing: bool,
}

type Part<'a> = El<'a, TreeAction>;

/// The sizes of the tree in one of its places.
#[derive(Clone, Copy)]
struct Look {
    roomy: bool,
    phone: bool,
    indent: f32,
    /// The least height of a row.
    hit: f32,
    text: f32,
}

const SIDEBAR: Look = Look {
    roomy: false,
    phone: false,
    indent: 13.,
    hit: 29.,
    text: 12.,
};
const LIST: Look = Look {
    roomy: true,
    phone: false,
    indent: 15.,
    hit: 36.,
    text: 13.,
};
const PHONE: Look = Look {
    roomy: true,
    phone: true,
    indent: 16.,
    hit: 41.,
    text: 14.,
};

/// The title over a part of the sidebar or of the list. A press opens more.
fn caption<'a>(p: &'static Palette, words: &str, look: Look) -> Part<'a> {
    let (size, line, pad) = match look.roomy {
        true => (11., 15.390_625, (10., 8., 10.)),
        false => (10.5, 14.6875, (9., 8., 7.)),
    };
    press(p)
        .grow()
        .justify(JustifyContent::FLEX_START)
        .gap(8.)
        .pad(pad)
        .font(size, 635)
        .line_px(line)
        .spacing(0.65)
        .upper()
        .ink(p.muted)
        .kids([text(words), icon(Symbol::Right, 13.)])
}

/// A button beside a caption.
fn beside<'a>(
    p: &'static Palette,
    symbol: Symbol,
    label: &str,
    look: Look,
    action: TreeAction,
) -> Part<'a> {
    btn_icon(p, crate::view::Look::Plain, symbol, 16., label)
        .when(!look.roomy, |el| el.w(28.).min_h(27.))
        .on(action)
}

/// The part of the sidebar below the pages.
pub fn sidebar<'a>(p: &'static Palette, tree: &Tree) -> Part<'a> {
    let caption = caption(p, "Sessions", SIDEBAR)
        .label("Browse sessions")
        .tip("Browse sessions · Alt+3")
        .on(TreeAction::Browse);
    let tool = |symbol, label, action| beside(p, symbol, label, SIDEBAR, action);
    let head = row()
        .gap(3.)
        .pad((0., 0., 2., 0.))
        .fill(p.rail)
        .sticky(-4.)
        .z(1)
        .kids([
            caption,
            tool(Symbol::Usage, "Agent usage", TreeAction::Usage),
            tool(Symbol::Plus, "New session", TreeAction::NewSession),
        ]);
    block()
        .id("tree")
        .border_t(1., p.line)
        .pad((4., 0.))
        .scroll()
        .kids([head, explorer(p, tree, SIDEBAR)])
}

/// What the page beside a sidebar of icons has of the sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beside {
    /// It is another page.
    Nothing,
    Terminal,
    /// The terminal and the wide list.
    List,
}

/// The same place in a sidebar that shows only icons. `low` is a window
/// without much height.
pub fn slim<'a>(p: &'static Palette, beside: Beside, low: bool) -> Part<'a> {
    let item = |symbol, label: &str, tip: &str, action| {
        press(p)
            .css(|css| css.justify_self = None)
            .h(if low { 30. } else { 34. })
            .no_shrink()
            .hover(|skin| {
                skin.fill(p.raised).ink(p.ink);
            })
            .kid(icon(symbol, 17.))
            .label(label)
            .tip(tip)
            .on(action)
    };
    let browse = item(
        Symbol::Terminal,
        "Browse sessions",
        "Browse sessions · Alt+3",
        TreeAction::Browse,
    )
    .when(beside != Beside::Nothing, |el| {
        el.fill(p.picked).ink(p.accent).selected(true).hover(|_| {})
    });
    col()
        .align(AlignItems::STRETCH)
        .id("tree")
        .kid(
            col()
                .align(AlignItems::STRETCH)
                .grow()
                .pad((4., 0.))
                .kid(browse),
        )
        .kid_if(beside != Beside::List, || {
            item(
                Symbol::Plus,
                "New session",
                "New session",
                TreeAction::NewSession,
            )
            .mt(6.)
        })
}

fn explorer<'a>(p: &'static Palette, tree: &Tree, look: Look) -> Part<'a> {
    let computers = tree.computers.iter().enumerate();
    block()
        .when(look.roomy, |el| {
            el.pad(if look.phone { (7., 12.) } else { (7., 7.) })
        })
        .kids(computers.map(|(index, one)| {
            let gap = index > 0 && !look.roomy;
            block()
                .when(gap, |el| el.mt(5.))
                .kid(computer(p, one, look))
                .kid_if(one.open && !one.branches.is_empty(), || {
                    branches(p, &one.branches, look)
                })
        }))
}

fn caret<'a>(open: bool) -> Part<'a> {
    let symbol = if open { Symbol::Chevron } else { Symbol::Right };
    icon(symbol, 13.)
}

fn computer<'a>(p: &'static Palette, one: &Computer, look: Look) -> Part<'a> {
    let main = press(p)
        .grow()
        .h(30.)
        .min_h(look.hit)
        .justify(JustifyContent::FLEX_START)
        .gap(6.)
        .pad((0., 4., 0., 5.))
        .font(if look.roomy { 14. } else { 12.5 }, 610)
        .id(&one.key)
        .tip(&one.tip)
        .on(TreeAction::Fold(one.key.clone()))
        .kids([
            caret(one.open),
            icon(one.symbol, 15.),
            text(&one.name).ellipsis(),
            dot(if one.live { p.ok } else { p.faint })
                .square(6.)
                .radius(3.),
        ]);
    let tool = btn_icon(
        p,
        crate::view::Look::Plain,
        Symbol::Sliders,
        14.,
        format!("{} device settings", one.name),
    )
    .when(!look.roomy, |el| el.w(28.).min_h(27.))
    .opacity(0.76)
    .hover(|skin| {
        skin.fill(p.strong).ink(p.ink).opacity(1.);
    })
    .on(TreeAction::Device(one.key.clone()));
    row().gap(2.).kids([main, tool])
}

fn branches<'a>(p: &'static Palette, all: &[Branch], look: Look) -> Part<'a> {
    block()
        .ml(look.indent)
        .pad((0., 0., 0., 2.))
        .border_l(1., p.line)
        .kids(all.iter().map(|branch| {
            match branch {
                Branch::Folder(one) => block()
                    .kid(folder(p, one, look))
                    .kid_if(one.open && !one.branches.is_empty(), || {
                        branches(p, &one.branches, look)
                    }),
                Branch::Session(one) => session(p, one, look),
                Branch::Line(one) => line(p, one, look),
            }
        }))
}

fn folder<'a>(p: &'static Palette, one: &Folder, look: Look) -> Part<'a> {
    let bare = one.bare;
    let key = one.key.clone();
    let mark = match one.symbol {
        Symbol::Folder if one.pinned => drawn(15., 15., |painter, rect, ink| {
            Symbol::FolderFill.paint(painter, rect, p.tint);
            Symbol::Folder.paint(painter, rect, ink);
        })
        .ink(p.accent),
        symbol => icon(symbol, 15.).when(one.pinned, |el| el.ink(p.accent)),
    };
    let main = press(p)
        .grow()
        .min_h(look.hit)
        .justify(JustifyContent::FLEX_START)
        .gap(5.)
        .pad((0., 4.))
        .font(look.text, if one.pinned { 550 } else { 530 })
        .ink(if one.pinned { p.body } else { p.muted })
        .hover(|skin| {
            skin.fill(p.strong);
        })
        .when(one.aimed, |el| el.fill(p.tint).ink(p.ink))
        .id(&one.key)
        .label(&one.label)
        .tip(&one.tip)
        .on(if bare {
            TreeAction::Folder(key)
        } else {
            TreeAction::Fold(key)
        })
        .kid(if bare {
            block().w(13.).fixed()
        } else {
            caret(one.open)
        })
        .kids([mark, text(&one.name).ellipsis()]);
    row()
        .gap(2.)
        .kid(main)
        .maybe(one.starters.as_ref().map(|own| {
            let square = match (look.roomy, look.phone) {
                (false, _) => (28., 28.),
                (_, false) => (31., 31.),
                _ => (37., 38.),
            };
            let size = if look.phone { 18. } else { 16. };
            let terminal = TreeAction::Terminal(one.key.clone());
            starters(
                p,
                own,
                square,
                size,
                terminal,
                TreeAction::Agent(one.key.clone()),
            )
        }))
}

/// The two buttons that start work in a folder.
fn starters<'a, A>(
    p: &'static Palette,
    own: &Starters,
    (width, height): (f32, f32),
    size: f32,
    terminal: A,
    agent: A,
) -> El<'a, A> {
    let one = |symbol, what: &str, can: &Result<(), String>, action| {
        let label = format!("New {what} in {} on {}", own.folder, own.computer);
        let tip = can.as_ref().err().cloned().unwrap_or_else(|| label.clone());
        press(p)
            .w(width)
            .h(height)
            .no_shrink()
            .radius(6.)
            .ink(p.muted)
            .focus(true, |skin| {
                skin.fill(p.strong).ink(p.ink);
            })
            .kid(icon(symbol, size))
            .label(label)
            .tip(tip)
            .disabled(can.is_err())
            .on(action)
    };
    flex().fixed().align(AlignItems::CENTER).kids([
        one(Symbol::Terminal, "terminal", &own.terminal, terminal),
        one(Symbol::Bot, "agent", &own.agent, agent),
    ])
}

fn session<'a>(p: &'static Palette, one: &Session, look: Look) -> Part<'a> {
    let chosen = one.chosen;
    let compact = one.queued_start && !look.roomy;
    let state = one
        .state
        .filter(|state| !one.queued_start || *state != State::Paused);
    let ink = if chosen { p.accent } else { p.muted };
    let main = press(p)
        .min_h(look.hit)
        .justify(JustifyContent::FLEX_START)
        .gap(8.)
        .pad((0., 8., 0., 10.))
        .when(compact, |el| el.gap(5.).pad((0., 2., 0., 5.)))
        .radius(6.)
        .font(look.text, 470)
        .line(1.45)
        .ink(p.muted)
        .hover(|skin| {
            skin.fill(p.raised).ink(p.ink);
        })
        .when(chosen, |el| {
            el.fill(p.picked)
                .ink(p.accent)
                .inset(2., 0., 0., p.accent)
                .hover(|_| {})
        })
        .when(one.held, |el| el.opacity(0.5))
        .when(one.seek, El::seek)
        .id(&one.key)
        .label(format!("{}, {}", one.title, one.tip.replace(" · ", ", ")))
        .tip(format!("{} · {}", one.title, one.tip))
        .selected(chosen)
        .sense(match look.phone {
            true => egui::Sense::click(),
            false => egui::Sense::click_and_drag(),
        })
        .on(TreeAction::Session(one.key.clone()))
        .kids([
            match one.mark {
                Some(mark) => drawn(15., 15., move |painter, place, ink| {
                    mark.draw(painter, place, mark.row_ink(ink));
                })
                .ink(ink),
                None => icon(one.symbol, 15.).ink(ink),
            },
            text(&one.title)
                .when(chosen, |el| el.weight(610))
                .ellipsis()
                .grow(),
        ])
        .kid_if(one.mark.is_some() && one.symbol == Symbol::Tasks, || {
            icon(Symbol::Tasks, 13.).ink(ink)
        })
        .kid_if(one.geni, || geni_tag(p, chosen))
        .kid_if(!one.geni && look.roomy && !one.account.is_empty(), || {
            small(p, &one.account).nowrap()
        })
        .maybe(state.map(|state| {
            flex()
                .w(17.)
                .fixed()
                .center()
                .kid(mark(p, state, one.phase))
        }))
        .kid_if(one.fresh && one.state.is_none(), || {
            flex().w(17.).fixed().center().kid(dot(p.accent))
        });
    if !one.queued_start {
        return main.wide();
    }
    let button = press(p)
        .fixed()
        .min_h(if compact { 24. } else { look.hit })
        .pad((0., 6.))
        .radius(6.)
        .font(12., 610)
        .ink(p.accent)
        .hover(|skin| {
            skin.fill(p.tint);
        })
        .id(format!("{}/continue", one.key))
        .label(format!("Continue {}", one.title))
        .kid(text("Continue").nowrap())
        .on(TreeAction::Continue(one.key.clone()));
    if compact {
        // Align the label with the title after the provider mark.
        block()
            .kid(main.wide())
            .kid(row().kid(button.ml(5. + 15. + 5. - 6.)))
    } else {
        row().gap(2.).kid(main.grow()).kid(button)
    }
}

/// The tag of a Geni session. `chosen` sets it in white on the accent.
pub fn geni_tag<'a, A>(p: &'static Palette, chosen: bool) -> El<'a, A> {
    let (fill, ink) = match chosen {
        true => (p.btn, Color32::WHITE),
        false => (p.tint, p.accent),
    };
    text("Geni")
        .font(10., 640)
        .line(1.5)
        .spacing(0.1)
        .pad((1., 5.))
        .radius(5.)
        .fill(fill)
        .ink(ink)
        .nowrap()
        .fixed()
}

/// The state of a session, a little smaller than on the pages.
pub fn mark<'a, A>(p: &'static Palette, state: State, phase: f32) -> El<'a, A> {
    match state {
        State::Waiting => icon(Symbol::Waiting, 16.).ink(p.warn),
        _ => state_mark(p, state, 15., phase),
    }
}

fn line<'a>(p: &'static Palette, one: &Line, look: Look) -> Part<'a> {
    let el = press(p)
        .wide()
        .min_h(look.hit)
        .justify(JustifyContent::FLEX_START)
        .gap(8.)
        .pad((0., 8., 0., 10.))
        .radius(6.)
        .font(look.text, 450)
        .line(1.45)
        .ink(p.muted)
        .maybe(one.symbol.map(|symbol| icon(symbol, 15.)))
        .kid(text(&one.words).ellipsis().grow())
        .id(&one.key);
    if one.press {
        return el
            .hover(|skin| {
                skin.fill(p.raised).ink(p.ink);
            })
            .on(TreeAction::Line(one.key.clone()));
    }
    el.hover(|_| {}).role(egui::WidgetType::Label)
}

/// Where the search of the list has its cursor.
pub fn search_id() -> Id {
    Id::new("session-search")
}

/// The wide list beside a terminal, and the page of sessions on the phone.
pub fn list<'a>(p: &'static Palette, page: List<'a>, room: Room) -> Part<'a> {
    let List {
        tree,
        devices,
        search,
        show,
        empty,
        profiles,
    } = page;
    let look = if room.narrow { PHONE } else { LIST };
    let body = block()
        .id("sessions")
        .grow()
        .scroll()
        .kid(explorer(p, tree, look))
        .kid_if(empty, || {
            crate::view::empty(
                p,
                icon(Symbol::Terminal, 29.),
                "No matching sessions",
                "Try a different filter or start a session.",
            )
            .kid(btn(p, crate::view::Look::Text, "Clear session filters").on(TreeAction::ShowAll))
        });
    let foot = press(p)
        .wide()
        .justify(JustifyContent::FLEX_START)
        .gap(9.)
        .pad(9.)
        .px(13.)
        .ink(p.muted)
        .hover(|skin| {
            skin.fill(p.raised).ink(p.ink);
        })
        .kids([
            icon(Symbol::Usage, 17.),
            text("Agent usage"),
            space(),
            icon(Symbol::Right, 14.),
        ])
        .on(TreeAction::Usage);
    let around = if room.narrow { (5., 8.) } else { (10., 12.) };
    col()
        .align(AlignItems::STRETCH)
        .fill(p.list)
        .kid(head(p, devices, search, show, profiles, room))
        .kid(body)
        .kid(block().fixed().pad(around).border_t(1., p.line).kid(foot))
}

impl Room {
    /// Little room beside the sidebar, but not a phone.
    fn tight(self) -> bool {
        !self.narrow && self.page < 863.
    }
}

fn head<'a>(
    p: &'static Palette,
    devices: String,
    search: &'a mut String,
    show: Filter,
    profiles: bool,
    room: Room,
) -> Part<'a> {
    let Room { narrow, window, .. } = room;
    let tight = room.tight();
    let sides = match () {
        () if narrow && window <= 380. => 13.,
        () if narrow => 17.,
        () if tight => 14.,
        () if window <= 980. => 15.,
        () => 20.,
    };
    let tool = |symbol, label, action| {
        btn_icon(p, crate::view::Look::Plain, symbol, 16., label)
            .when(narrow, |el| el.w(37.).min_h(37.))
            .on(action)
    };
    let title = row()
        .gap(4.)
        .min_h(31.)
        .kid(h1(p, "Sessions").px(if narrow { 26. } else { 23. }).grow())
        .kid_if(profiles, || {
            tool(Symbol::Bot, "Agent profiles", TreeAction::Profiles)
        })
        .kid(tool(Symbol::Both, "Manage devices", TreeAction::Devices))
        .kid_if(narrow, || mobile_geni(p).on(TreeAction::Geni));
    let which = (!devices.is_empty()).then(|| {
        row().gap(4.).min_h(31.).kid(
            choice(p, "Device", devices, Some(Symbol::Monitor), false)
                .when(narrow, |el| el.px(13.5).min_h(35.))
                .sense(egui::Sense::click())
                .id("devices"),
        )
    });
    let new = press(p)
        .wide()
        .m((4., 0., 2.))
        .pad((10., 12.))
        .gap(10.)
        .radius(9.)
        .font(13.5, 560)
        .fill(p.btn)
        .ink(Color32::WHITE)
        .hover(|skin| {
            skin.fill(p.btn_hover);
        })
        .kids([icon(Symbol::Plus, 17.), text("New session")])
        .on(TreeAction::NewSession);
    let typed = !search.is_empty();
    let find = row()
        .h(35.)
        .mt(1.)
        .gap(8.)
        .pad((2., 10.))
        .radius(8.)
        .fill(p.field)
        .border(1., if room.typing { p.accent } else { p.border })
        .ink(p.muted)
        .kids([
            icon(Symbol::Search, 17.),
            input(p, search_id(), search, "Search projects or sessions", 13.),
        ])
        .kid_if(typed, || {
            press(p)
                .kid(icon(Symbol::SmallX, 17.))
                .label("Clear search")
                .on(TreeAction::ClearSearch)
        });
    let tiny = narrow && window <= 380.;
    let size = match () {
        () if tiny => 12.,
        () if narrow => 13.,
        () if tight => 12.,
        () if window <= 980. => 12.5,
        () => 13.,
    };
    let tabs = flex()
        .mt(1.)
        .align(AlignItems::CENTER)
        .justify(if narrow && !tiny {
            JustifyContent::FLEX_START
        } else {
            JustifyContent::SPACE_BETWEEN
        })
        .gap(match () {
            () if narrow => 5.,
            () if tight => 7.,
            () => 0.,
        })
        .kids(Filter::ALL.into_iter().enumerate().map(|(index, one)| {
            let on = one == show;
            press(p)
                .radius(0.)
                .h(if narrow { 42. } else { 40. })
                .font(size, 520)
                .nowrap()
                .ink(p.muted)
                .when(narrow, |el| {
                    let side = if tiny { 3. } else { 6. };
                    el.css(|css| {
                        css.min_size.width = taffy::prelude::LengthPercentageAuto::percent(0.17)
                    })
                    .pad((0., side, 0., if index == 0 { 0. } else { side }))
                })
                .hover(|skin| {
                    skin.fill(Color32::TRANSPARENT).ink(p.ink);
                })
                .kid(text(one.name()))
                .when(on, |el| {
                    el.ink(p.accent).weight(615).kid(
                        block()
                            .at(None, Some(0.), Some(-1.), Some(0.))
                            .h(2.)
                            .radius(2.)
                            .fill(p.accent),
                    )
                })
                .label(one.name())
                .selected(on)
                .on(TreeAction::Show(one))
        }));
    col()
        .align(AlignItems::STRETCH)
        .fixed()
        .gap(if narrow { 6. } else { 9. })
        .pad((if narrow { 14. } else { 16. }, sides, 0.))
        .border_b(1., p.line)
        .fill(p.list)
        .kid(title)
        .maybe(which)
        .kids([new, find, tabs])
}
