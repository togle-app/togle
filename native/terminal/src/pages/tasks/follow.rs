//! The page of a suggestion and the page of a schedule: what Geni proposes or
//! runs, what someone can do with it, and what came of it.
use super::{Part, Request, Room, TasksAction, task};
use crate::{
    pages::{
        jobs::{PlanState, RunState},
        tree::task::summary,
    },
    theme::Palette,
    ui::Symbol,
    view::{self, *},
};
use egui::Id;
use taffy::prelude::AlignItems;

/// The letter or the meeting that something comes from.
pub struct Origin {
    pub symbol: Symbol,
    pub title: String,
    /// Work or Personal. Empty when nobody says which.
    pub account: String,
}

/// One idea of Geni, with why it has it.
pub struct Suggestion {
    pub key: String,
    /// The icon and the name of its computer.
    pub device: (Symbol, String),
    /// Its place in the list, and how many there are.
    pub place: Option<(usize, usize)>,
    pub title: String,
    pub reason: String,
    /// The meeting or the letter that it comes from. A press opens it.
    pub meeting: Option<Origin>,
    /// Someone can add it or dismiss it here.
    pub allowed: bool,
    /// What it says under the buttons.
    pub note: String,
}

/// The review before something that can't be taken back.
pub struct Review {
    pub question: String,
    pub words: String,
    /// Why it no longer applies.
    pub stale: Option<String>,
    pub confirm: &'static str,
}

/// One run of a schedule.
pub struct PlanRun {
    pub key: String,
    pub state: RunState,
    /// What it did and how it started, as "Ready · Scheduled".
    pub title: String,
    pub when: String,
    pub summary: String,
    /// The task that someone made of its report.
    pub task: Option<u64>,
    /// Someone can make one. The value says whether it works now.
    pub follow_up: Option<bool>,
    /// Its session can be opened.
    pub session: bool,
}

/// One schedule.
pub struct PlanPage<'a> {
    pub key: String,
    pub device: (Symbol, String),
    pub place: Option<(usize, usize)>,
    pub title: String,
    pub state: PlanState,
    /// When it runs next. Empty for one that is completed.
    pub timing: String,
    pub warning: Option<String>,
    /// Pause or Resume: whether it runs now, and whether the press works.
    pub turn: Option<(bool, bool)>,
    /// Someone here may edit and remove it.
    pub editable: bool,
    /// Its computer is out of reach, so the devices are worth a look.
    pub unreached: bool,
    /// The account whose agent works on it. Empty when nothing says which.
    pub account: String,
    /// The box with the new words for what and when.
    pub edit: Option<Request<'a>>,
    pub review: Option<Review>,
    /// Whether the details are open.
    pub open: bool,
    /// Its computer, account and tool.
    pub owner: String,
    pub folder: String,
    pub instructions: Option<String>,
    /// Run now. The value says whether it works now.
    pub run_now: Option<bool>,
    pub runs: Vec<PlanRun>,
    /// It has earlier runs than these.
    pub earlier: bool,
    /// The next part of them is on its way.
    pub reading: bool,
}

/// What someone did on the page of a schedule.
#[derive(Clone, Debug, PartialEq)]
pub enum PlanPress {
    /// Pauses it, or resumes it.
    Turn,
    Edit,
    Remove,
    RunNow,
    Confirm,
    /// Closes the review or the edit box.
    Cancel,
    /// Sends the new words.
    Save,
    Details,
    OpenTask(u64),
    /// Makes a task of the report of this run.
    FollowUp(String),
    /// Opens the session of this run.
    Session(String),
    /// Shows runs from before the ones on the page.
    Earlier,
    /// Opens Devices.
    Devices,
    /// Opens Check status on the source of a background agent.
    CheckStatus,
}

/// The bar over these pages.
pub(super) fn bar<'a>(
    p: &'static Palette,
    device: (Symbol, String),
    account: String,
    place: Option<(usize, usize)>,
    item: &str,
    room: Room,
) -> Part<'a> {
    let bar = task::Bar {
        device,
        agent: (None, account),
        dot: true,
        place,
        open: None,
        more: false,
    };
    task::bar_of(p, &bar, item, room)
}

pub(super) fn suggestion<'a>(p: &'static Palette, data: Suggestion, room: Room) -> Part<'a> {
    let allowed = data.allowed;
    let why = row()
        .font(13.5, 610)
        .ink(p.ink)
        .gap(9.)
        .kids([orb(20.), text("Why Geni suggested this")]);
    let (account, source) = match data.meeting {
        Some(origin) => (origin.account, Some((origin.symbol, origin.title))),
        None => Default::default(),
    };
    let source = source.map(|(symbol, title)| {
        let kids = [icon(symbol, 16.), text(title), icon(Symbol::ArrowNe, 13.)];
        btn_of(p, Look::Quiet, kids)
            .ml(-7.)
            .on(TasksAction::Press(1))
    });
    let reason = col()
        .wide()
        .gap(10.)
        .pad((17., 18., 12.))
        .fill(p.raised)
        .radius(13.)
        .border(1., p.line)
        .kids([why, para(data.reason).m(0.).selectable()])
        .maybe(source.map(|source| {
            row()
                .wrap()
                .gap(12.)
                .pad((9., 0., 0.))
                .border_t(1., p.line)
                .kid(source)
        }));
    let buttons = row().wrap().kids([
        btn_with(p, Look::Primary, Symbol::Plus, "Add to Tasks")
            .disabled(!allowed)
            .on(TasksAction::Press(0)),
        btn(p, Look::Plain, "Dismiss")
            .disabled(!allowed)
            .on(TasksAction::Press(2)),
    ]);
    let body = task::content(room)
        .id(("suggestion", data.key))
        .gap(17.)
        .kid(task::heading(p, data.title, room))
        .kid(reason)
        .kid(buttons)
        .kid(small(p, data.note));
    let over = bar(p, data.device, account, data.place, "suggestion", room);
    col().kids([over, body])
}

pub(super) fn plan<'a>(p: &'static Palette, data: PlanPage<'a>, room: Room) -> Part<'a> {
    let press = |press: PlanPress| TasksAction::Plan(press);
    let PlanPage {
        key,
        device,
        place,
        title,
        state,
        timing,
        warning,
        turn,
        editable,
        unreached,
        account,
        edit,
        review,
        open,
        owner,
        folder,
        instructions,
        run_now,
        runs,
        earlier,
        reading,
    } = data;
    let (mark, word) = match state {
        PlanState::Active => (None, "Next run"),
        PlanState::NeedsAttention => (Some(State::Waiting), "Needs attention"),
        PlanState::Paused => (Some(State::Idle), "Paused"),
        PlanState::Completed => (Some(State::Done), "Completed"),
    };
    let time_row = row()
        .wrap()
        .gaps(7., 10.)
        .px(14.)
        .kid(match mark {
            Some(mark) => state_mark(p, mark, 17., 0.),
            None => icon(Symbol::Clock, 17.).ink(p.accent),
        })
        .kid(strong(p, word))
        .kid_if(!timing.is_empty(), || text(timing).tabular());
    let actions = match (edit, review) {
        (Some(request), _) => col().wide().pad((0., 0., 14.)).kids([
            super::list::asking(
                p,
                request,
                "Save changes",
                press(PlanPress::Save),
                "Change what or when",
                3,
            ),
            row()
                .pad((0., 14.))
                .kid(btn(p, Look::Text, "Cancel").on(press(PlanPress::Cancel))),
        ]),
        (None, Some(review)) => {
            let ready = review.stale.is_none();
            let note = match review.stale {
                Some(words) => task::warning(p, words).m(0.),
                None => small(p, review.words),
            };
            col()
                .wide()
                .gap(7.)
                .pad(16.)
                .radius(13.)
                .fill(p.tint)
                .border(1., p.accent_line)
                .kids([strong(p, review.question), note])
                .kid(
                    row().wrap().kids([
                        btn(p, Look::Plain, "Cancel").on(press(PlanPress::Cancel)),
                        btn(p, Look::Primary, review.confirm)
                            .disabled(!ready)
                            .on(press(PlanPress::Confirm)),
                    ]),
                )
        }
        (None, None) => row()
            .wrap()
            .maybe(turn.map(|(active, enabled)| {
                let words = if active { "Pause" } else { "Resume" };
                btn(p, Look::Outline, words)
                    .disabled(!enabled)
                    .on(press(PlanPress::Turn))
            }))
            .kid_if(editable, || {
                btn(p, Look::Soft, "Edit").on(press(PlanPress::Edit))
            })
            .kid_if(editable, || {
                btn(p, Look::Quiet, "Remove").on(press(PlanPress::Remove))
            })
            .kid_if(unreached, || {
                btn(p, Look::Soft, "Check devices").on(press(PlanPress::Devices))
            }),
    };
    let summary = summary(p, "Details".into(), open, press(PlanPress::Details))
        .px(14.)
        .gap(6.83)
        .line(1.48);
    // The name of the computer stands beside its icon.
    let (computer, whose) = match owner.strip_prefix(&device.1) {
        Some(rest) => (Some(&device), rest.to_owned()),
        None => (None, owner),
    };
    let host = computer.map(|(symbol, name)| {
        row()
            .gap(6.)
            .line(1.4)
            .kids([icon(*symbol, 15.), text(name)])
    });
    let owner = row()
        .wrap()
        .gap(0.)
        .align(AlignItems::FLEX_START)
        .maybe(host)
        .kid(text(whose).line(1.6).mt(1.3));
    let info = col()
        .wide()
        .gap(10.)
        .pad((5., 0.))
        .font(14., 440)
        .ink(p.muted)
        .kid(summary)
        .when(open, |el| {
            el.kid(owner)
                .kid_if(!folder.is_empty(), || small(p, folder).selectable())
                .maybe(instructions.map(|words| para(words).line(1.6).selectable()))
                .maybe(run_now.map(|enabled| {
                    row().pad((0., 0., 8.)).kid(
                        btn(p, Look::Outline, "Run now")
                            .disabled(!enabled)
                            .on(press(PlanPress::RunNow)),
                    )
                }))
        });
    let title_row = row()
        .pad((19., 0., 0.))
        .border_t(1., p.line)
        .kid(h3(p, "Run history").px(16.));
    let history = col()
        .wide()
        .gap(17.)
        .kid(title_row)
        .kid_if(runs.is_empty(), || small(p, "No runs yet."))
        .kids(runs.into_iter().map(|run| run_box(p, run)))
        .kid_if(earlier, || {
            view::earlier(p, "runs", reading, room.narrow, press(PlanPress::Earlier))
        });
    let body = task::content(room)
        .id(("plan", key))
        .gap(17.)
        .kid(task::heading(p, title, room))
        .kid(time_row)
        .maybe(warning.map(|words| task::warning(p, words)))
        .kid(actions)
        .kid(info)
        .kid(history);
    col().kids([bar(p, device, account, place, "schedule", room), body])
}

fn run_box<'a>(p: &'static Palette, run: PlanRun) -> Part<'a> {
    let mark = match run.state {
        RunState::Ready => State::Done,
        RunState::Starting | RunState::Working => State::Working,
        _ => State::Waiting,
    };
    let head = row()
        .wrap()
        .gap(7.)
        .px(13.5)
        .align(AlignItems::CENTER)
        .kids([
            state_mark(p, mark, 17., 0.),
            strong(p, run.title),
            space(),
            small(p, run.when),
        ]);
    let task = run.task.map(|task| {
        btn_with(p, Look::Text, Symbol::Tasks, "Open task")
            .on(TasksAction::Plan(PlanPress::OpenTask(task)))
    });
    let follow = run.follow_up.map(|enabled| {
        btn_with(p, Look::Text, Symbol::AddTask, "Add follow-up")
            .disabled(!enabled)
            .on(TasksAction::Plan(PlanPress::FollowUp(run.key.clone())))
    });
    let session = run.session.then(|| {
        btn_with(p, Look::Text, Symbol::Terminal, "Open session")
            .on(TasksAction::Plan(PlanPress::Session(run.key.clone())))
    });
    // The buttons under a report start at its words.
    let small = |el: Part<'a>| el.pad((4., 7.)).ml(-7.).min_h(28.);
    let buttons = [task.or(follow), session].into_iter().flatten().map(small);
    col()
        .wide()
        .gap(10.)
        .pad((15., 17.))
        .radius(12.)
        .fill(p.raised)
        .border(1., p.line)
        .id(("run", Id::new(&run.key)))
        .kid(head)
        .kid_if(!run.summary.is_empty(), || {
            para(run.summary).px(14.).m(0.).selectable()
        })
        .kid(row().wrap().kids(buttons))
}
