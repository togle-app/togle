//! Geni sessions: agents that have a name and a goal and lead other agents,
//! also on other computers. The window and the phone fill in what they know.
use crate::{
    pages::{
        computers::Place,
        session::{Waits, waiting},
    },
    theme::Palette,
    ui::AgentMark,
    view::*,
};
use egui::{Ui, Vec2};

mod bar;
pub mod command;
pub mod editor;
mod linked;
pub mod reading;
pub mod review;
mod talk;

/// A Geni session, the way lists show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Lead {
    /// Its own agent session.
    pub place: Place,
    pub name: String,
    /// What it coordinates.
    pub purpose: String,
    /// The agents that it leads, on every computer.
    pub members: Vec<Place>,
    /// Its agents keep working, and Geni neither reads nor messages them.
    pub paused: bool,
    pub state: State,
    pub account: Option<String>,
    /// The maker of its own agent, such as Codex.
    pub maker: String,
    pub computer: String,
}

/// What someone did in a Geni session. Texts are the keys that the caller
/// gave.
#[derive(Clone, Debug, PartialEq)]
pub enum TeamAction {
    /// Leaves the session.
    Back,
    /// Closes the Geni session from the terminal of a linked one.
    Close,
    /// Opens Ask Geni.
    Geni,
    /// Shows or hides the list of sessions beside it.
    Sidebar,
    /// Gives it all the room of the window, or takes that back.
    Focus,
    View(View),
    /// Opens or closes the linked sessions in a narrow window.
    Linked,
    LinkTask,
    OpenTask,
    /// Offers to take the task away from it.
    TaskLink,
    /// Opens its name, its goal and its linked sessions.
    Manage,
    Pause,
    Resume,
    /// Opens or closes what the agent did before it became a Geni session.
    Origin,
    /// Reads the turns before the ones that show.
    Earlier,
    /// Opens the terminal with everything that its agent did.
    History,
    Plan,
    /// Reads what the linked agents did.
    Check,
    /// Reviews a message to them.
    Assign,
    /// Opens or closes the details of a linked session.
    Inspect(String),
    /// Opens the task of a linked session.
    MemberTask(String),
    /// Reads what one linked agent did.
    Read(String),
    Message(String),
    /// Opens the terminal of a linked session.
    Terminal(String),
    /// Passes the result of an agent on to another one.
    HandOff(String),
    /// Takes away the note about a message, by its turn and its agent.
    Dismiss(String, String),
    /// Reviews the messages that the words in the field ask for.
    Review,
    /// Asks the question in the field.
    Ask,
    /// Opens the review of a command that its agent waits with.
    ReviewCommand,
}

/// How much room the page has, and what is around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub window: Vec2,
    /// The width of the page.
    pub width: f32,
    /// A phone or a window as narrow as one.
    pub narrow: bool,
}

impl Room {
    pub fn new(ctx: &egui::Context, width: f32) -> Self {
        Self {
            window: ctx.content_rect().size(),
            width,
            narrow: narrow(ctx),
        }
    }

    /// The column of linked sessions has its place beside the chat.
    pub fn wide(self) -> bool {
        self.width > 770.
    }

    /// Everything stands closer together in a low window.
    fn short(self) -> bool {
        self.window.y <= 820.
    }

    /// A part of the width in percent.
    fn part(self, percent: f32) -> f32 {
        self.width / 100. * percent
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Chat,
    Terminal,
}

pub struct Session<'a> {
    pub bar: Bar,
    /// What its agent waits for.
    pub waits: Option<Waits>,
    pub body: Body<'a>,
}

pub enum Body<'a> {
    Chat(Box<Chat>, Composer<'a>),
    /// The terminal of its agent.
    Terminal(Slot<'a>),
}

/// Something that draws itself in the room that it gets.
pub type Slot<'a> = Box<dyn FnOnce(&mut Ui) + 'a>;

pub struct Bar {
    pub way: Option<Way>,
    pub name: String,
    pub view: View,
    /// How many sessions it leads, and whether their list is open.
    pub linked: usize,
    pub open: bool,
    pub task: Task,
    /// Whether it has all the room of the window. `None` where it can't.
    pub focus: Option<bool>,
    /// It lies over another page and a cross closes it.
    pub closes: bool,
    /// It has the page for itself, with the header of every session.
    pub home: Option<Home>,
}

/// Where a Geni session runs and what its own agent does.
#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    pub server: bool,
    pub computer: String,
    /// "Codex · Work".
    pub account: String,
    pub state: State,
    /// It is on a phone, which has the button of Ask Geni on every page.
    pub phone: bool,
}

/// What a press in the header of a session means for a Geni session. The
/// window follows the others.
pub fn pressed(press: super::session::Press) -> Option<TeamAction> {
    use super::session::Press;
    Some(match press {
        Press::Task => TeamAction::OpenTask,
        Press::LinkTask => TeamAction::LinkTask,
        Press::TaskLink => TeamAction::TaskLink,
        Press::Manage => TeamAction::Manage,
        Press::View(view) => TeamAction::View(view),
        Press::Linked => TeamAction::Linked,
        Press::Back => TeamAction::Back,
        Press::Close => TeamAction::Close,
        Press::Geni => TeamAction::Geni,
        Press::List => TeamAction::Sidebar,
        Press::Focus => TeamAction::Focus,
        Press::Make | Press::EndCommands | Press::Messages => return None,
    })
}

/// What the button at the start of the bar does.
#[derive(Clone, Debug, PartialEq)]
pub enum Way {
    /// Goes back to the page with this name.
    Back(String),
    /// Shows or hides the list of sessions, which shows now or not.
    Sidebar(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    /// It has none. False when nobody may link one from here.
    None(bool),
    /// It has one. True when the link can be taken away from here.
    Linked(bool),
}

/// What the agent of a session can do for it now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Coordinating,
    /// It leads nobody yet.
    Ready,
    Paused,
    Unavailable,
}

impl Standing {
    fn name(self) -> &'static str {
        match self {
            Self::Coordinating => "Coordinating",
            Self::Ready => "No visible children",
            Self::Paused => "Paused",
            Self::Unavailable => "Unavailable",
        }
    }

    fn works(self) -> bool {
        matches!(self, Self::Coordinating | Self::Ready)
    }
}

pub struct Chat {
    /// Each session keeps the place where someone left its chat.
    pub key: String,
    /// Its own agent and the computer: "Claude Code · Studio PC".
    pub agent: String,
    pub standing: Standing,
    pub computers: usize,
    /// It can be paused or go on from here.
    pub pauses: bool,
    pub purpose: String,
    pub origin: Option<Origin>,
    /// What Geni says about the agents now.
    pub summary: String,
    /// What each agent did last. `None` while Geni doesn't read them.
    pub reports: Option<Vec<Report>>,
    /// The names, the goal and the links can be changed from here.
    pub manages: bool,
    /// The button that opens the plan behind it.
    pub plan: Option<String>,
    pub turns: Vec<Turn>,
    /// There are turns before these ones.
    pub earlier: bool,
    pub members: Vec<Member>,
    /// The linked sessions show, beside the chat where there is room and in
    /// its place otherwise.
    pub list: bool,
    /// The column offers to read what one agent did. It doesn't beside a
    /// terminal.
    pub read_button: bool,
}

/// What an agent did before it became a Geni session.
pub struct Origin {
    pub title: String,
    /// Its request and what came out of it.
    pub lines: Vec<String>,
    pub open: bool,
}

/// What Geni knows about a linked agent.
pub struct Report {
    pub key: String,
    pub mark: AgentMark,
    pub title: String,
    pub computer: String,
    pub text: String,
    /// Its result can go to another agent.
    pub passes: bool,
}

pub struct Turn {
    pub key: String,
    /// What a person asked or sent.
    pub asked: String,
    /// What Geni says about it.
    pub summary: Option<String>,
    pub items: Vec<Item>,
}

/// An agent in a turn.
pub struct Item {
    pub key: String,
    pub mark: AgentMark,
    pub title: String,
    pub computer: String,
    pub said: Said,
}

pub enum Said {
    /// What the agent did.
    Report(String),
    /// What went to it, and how far that came.
    Sent(String, Option<Receipt>),
    /// What did not go to it, and why.
    Refused(String, String),
}

/// How far a message came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Receipt {
    /// It is on its way to the computer of the agent.
    Sending,
    Received,
    Queued,
    /// The computer went away before it said whether the agent got it.
    Unconfirmed,
}

/// A linked session in the column.
pub struct Member {
    pub key: String,
    pub mark: AgentMark,
    pub title: String,
    /// "Codex · Studio PC".
    pub detail: String,
    pub state: State,
    pub phase: f32,
    pub project: String,
    /// Its details show.
    pub open: bool,
    pub summary: String,
    /// It has a task that can be opened.
    pub task: bool,
    /// Geni can read it now.
    pub reads: bool,
    /// Why nobody can message it now.
    pub closed: Option<String>,
}

/// Where someone asks Geni or gives it work.
pub struct Composer<'a> {
    pub id: egui::Id,
    pub text: &'a mut String,
    pub focused: bool,
    /// It takes questions now.
    pub asks: bool,
    /// At least one of the chosen agents takes messages.
    pub messages: bool,
    /// The words ask for work and not for an answer.
    pub work: bool,
    /// Who it is for: "All linked agents".
    pub to: String,
    /// It is for one agent.
    pub one: bool,
    /// The session leads nobody.
    pub alone: bool,
}

/// The most that fits into a question.
pub const QUESTION: usize = 900;

type Part<'a> = El<'a, TeamAction>;

/// The name of the control that chooses who a question is for. Its answer
/// opens the list of agents.
pub const TO: &str = "team-to";

pub fn session<'a>(p: &'static Palette, session: Session<'a>, room: Room) -> Part<'a> {
    let bar = bar::bar(p, &session.bar, room);
    let page = col().grow().fill(p.paper).ink(p.body);
    match session.body {
        Body::Terminal(slot) => page.kids([bar.border_b(0., p.line), widget(slot).grow()]),
        Body::Chat(chat, composer) => page
            .kid(bar)
            .maybe(
                session
                    .waits
                    .map(|waits| waiting(p, waits, TeamAction::ReviewCommand)),
            )
            .kid(talk::layout(p, &chat, composer, room)),
    }
}

/// The bar alone, over a terminal that draws itself below.
pub fn top<'a>(p: &'static Palette, shown: &Bar, room: Room) -> Part<'a> {
    col()
        .fixed()
        .align(taffy::prelude::AlignItems::STRETCH)
        .fill(p.paper)
        .ink(p.body)
        .border_b(1., p.line)
        .kid(bar::bar(p, shown, room))
}

/// The linked sessions beside or above a terminal.
pub fn column<'a>(p: &'static Palette, chat: &Chat, room: Room) -> Part<'a> {
    block()
        .id("team-members")
        .scrolls(Scroll::default())
        .fill(p.list)
        .ink(p.body)
        .kid(linked::column(p, chat, room))
}

/// The mark of an agent, its title and where it is.
fn agent<'a, A>(p: &'static Palette, mark: AgentMark, title: &str, detail: &str) -> [El<'a, A>; 2] {
    [face(p, mark, p.raised, 32.), about(p, title, detail, 1.3)]
}

/// The same in a dialog, where the mark has a color behind it that differs
/// from the one around it.
fn agent_in<'a, A>(
    p: &'static Palette,
    agent: &editor::Agent,
    fill: egui::Color32,
    side: f32,
) -> [El<'a, A>; 2] {
    [
        face(p, agent.mark, fill, side),
        about(p, &agent.title, &agent.detail, 1.56),
    ]
}

/// `.co-avatar`
fn face<'a, A>(p: &'static Palette, mark: AgentMark, fill: egui::Color32, side: f32) -> El<'a, A> {
    flex()
        .center()
        .square(side)
        .fixed()
        .radius(10.)
        .fill(fill)
        .kid(tool_mark(p, mark, 19.))
}

/// `.co-label`, with the height of its first line.
fn about<'a, A>(p: &Palette, title: &str, detail: &str, line: f32) -> El<'a, A> {
    block().grow().kids([
        text(title).ink(p.ink).font(13.5, 600).line(line),
        text(detail).ink(p.muted).font(12., 440).line(1.4).mt(3.),
    ])
}
