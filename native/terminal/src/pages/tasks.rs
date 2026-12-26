//! The tasks of all computers, one of them in detail, and new ones.
mod entry;
mod follow;
mod list;
mod manage;
mod source;
mod talk;
mod task;
mod width;

pub use entry::Entry;
pub use entry::*;
pub use follow::*;
pub use list::*;
pub use manage::*;
pub use source::*;
pub use talk::*;
pub use task::*;
pub use width::*;

use crate::{theme::Palette, view::*};
use egui::{Ui, Vec2};

/// What someone did on the page. Texts are the keys that the caller gave.
#[derive(Clone, Debug, PartialEq)]
pub enum TasksAction {
    Tab(Tab),
    /// Opens the search, or closes it and forgets its words.
    Search,
    /// Opens Manage Tasks beside the page, or closes it.
    Manage,
    /// Sends what someone wrote about a schedule.
    Request(String),
    /// Shows every entry again.
    Clear,
    /// Opens the menu with what the list can be limited to.
    Filter,
    /// Adds a task.
    New,
    /// What the computers check on their own.
    Checks,
    /// The first lines of the scheduled work: a task, or a brief from Geni.
    Schedule,
    Brief,
    /// The sessions, where no sidebar shows them.
    Browse,
    Geni,
    /// Opens or closes a part of the list.
    Fold(String),
    /// Shows the next rows of a part.
    Further(String),
    Row(String),
    /// Opens the menu of a row.
    RowMenu(String),
    /// The button of a note over the list.
    Note,
    Back,
    /// To the task after this one, or to the one before it.
    Step(bool),
    /// Opens the agent, or asks for one.
    Agent,
    /// One of the links beside the state.
    Link(usize),
    More,
    /// Opens or closes the steps of an answer.
    Steps(String),
    Earlier,
    /// To the newest message.
    Latest,
    /// Shows all of a long message, or its first lines again.
    Whole(String),
    Copy(String),
    Quote(String),
    /// Opens what else someone can do with a message.
    Options(String),
    /// Takes the quote out of the reply.
    Unquote,
    /// A button on the page of a schedule.
    Plan(PlanPress),
    /// A press in the panel of Manage Tasks.
    Panel(PanelPress),
    /// One of the buttons under a message that may not have arrived.
    Remark(String, usize),
    /// Answers with one of the choices.
    Choose(usize),
    /// Marks the task as done, or opens it again.
    Decide,
    Send,
    Stop,
    /// One of the tools in the reply box.
    Tool(usize),
    /// One of the buttons of a suggestion or a schedule.
    Press(usize),
    /// Opens one of the runs of a schedule.
    Run(String),
}

pub(crate) type Part<'a> = El<'a, TasksAction>;
/// Something that the caller draws with widgets of its own.
pub type Slot<'a> = Box<dyn FnOnce(&mut Ui) + 'a>;
/// The same in a bubble, which is only as wide as what it says: first how wide
/// it is where nothing limits it.
pub type Wide<'a> = (f32, Slot<'a>);

/// How much room the page has, and what is around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub window: Vec2,
    pub width: f32,
    /// There is room for the list or for one entry of it.
    pub narrow: bool,
    /// The page is on a phone, where Geni opens from the top of the page.
    pub phone: bool,
    /// Geni is open beside the page.
    pub geni: bool,
    /// The width of the list that someone chose with its divider.
    pub chosen: Option<f32>,
}

impl Room {
    fn tight(self) -> bool {
        !self.narrow && self.width < 863.
    }

    /// The width of the list, with the line beside it.
    pub fn list(self) -> f32 {
        if self.narrow {
            self.width
        } else {
            list_layout(self.width, self.chosen).width
        }
    }

    /// The width of what is open.
    pub fn detail(self) -> f32 {
        if self.narrow {
            self.width
        } else {
            self.width - self.list()
        }
    }
}

pub struct Page<'a> {
    pub list: List<'a>,
    pub detail: Detail<'a>,
    /// Where there is room for one of them, the detail takes it.
    pub open: bool,
}

/// What stands beside the list.
pub enum Detail<'a> {
    Task(Box<Task<'a>>),
    Entry(Box<Entry<'a>>),
    Suggestion(Box<Suggestion>),
    Plan(Box<PlanPage<'a>>),
    Source(Box<SourcePage>),
    /// The list has nothing to open, and says what the page tells about it.
    Empty,
}

pub fn tasks<'a>(p: &'static Palette, page: Page<'a>, room: Room) -> Part<'a> {
    let tab = page.list.tab;
    // The rows of a closed group are away, but they count.
    let bare = page.list.groups.iter().all(|group| group.count == 0);
    let none = page.list.none.as_ref().filter(|_| bare);
    let filtered = none.map(|none| none.clear);
    let list = (!room.narrow || !page.open).then_some(page.list);
    let detail = (!room.narrow || page.open).then_some(page.detail);
    flex()
        .fill(p.paper)
        .maybe(list.map(|data| list::list(p, data, room)))
        .maybe(detail.map(|data| {
            let el = match data {
                Detail::Task(task) => task::task(p, *task, room),
                Detail::Entry(new) => self::entry::entry(p, *new, room),
                Detail::Suggestion(data) => follow::suggestion(p, *data, room),
                Detail::Plan(data) => follow::plan(p, *data, room),
                Detail::Source(data) => self::source::source(p, *data, room),
                Detail::Empty => entry::vacant(p, tab, filtered, room),
            };
            el.grow().fill(p.paper)
        }))
}
