//! Manage Tasks: the panel beside the page that answers about the tab that
//! someone looks at, without touching what is on it.
use super::{Mark, Part, Tab, TasksAction};
use crate::{
    theme::Palette,
    ui::{Symbol, TaskStatus},
    view::*,
};
use egui::Id;
use taffy::prelude::{AlignItems, JustifyContent};

/// One found entry. A press opens it in Tasks.
pub struct Found {
    pub mark: Mark,
    pub title: String,
    pub detail: String,
}

/// What the panel says to the newest question.
pub enum Answer {
    /// Why nothing was done, with the way to the tasks that someone can start.
    Guard(String),
    Nothing(String),
    Found {
        summary: Option<String>,
        rows: Vec<Found>,
        more: Option<String>,
    },
}

pub struct ManagePanel<'a> {
    /// The icon and the words that say what the answers cover.
    pub about: (Symbol, String),
    pub title: String,
    pub words: String,
    /// What someone can ask with one press.
    pub chips: Vec<(Symbol, &'static str)>,
    /// What someone asked, the oldest first.
    pub asked: Vec<String>,
    pub answer: Option<Answer>,
    pub id: Id,
    pub draft: &'a mut String,
    pub hint: &'static str,
    pub focused: bool,
}

/// What someone did in the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelPress {
    Chip(usize),
    Send,
    /// One of the found entries.
    Found(usize),
    ShowAll,
    /// Asks an older question again.
    Again(usize),
    /// Back to the conversation with Geni.
    Back,
    Close,
    /// Asks Geni which tools are connected.
    Tools,
}

pub fn manage<'a>(p: &'static Palette, data: ManagePanel<'a>) -> Part<'a> {
    let press = |press: PanelPress| TasksAction::Panel(press);
    let header = row()
        .fixed()
        .gap(9.)
        .min_h(61.)
        .pad((13., 15.))
        .border_b(1., p.line)
        .align(AlignItems::CENTER)
        .kids([
            orb(28.),
            h3(p, "Manage Tasks").px(17.).grow(),
            btn_icon(p, Look::Plain, Symbol::SmallX, 19., "Close panel")
                .on(press(PanelPress::Close)),
        ]);
    let (symbol, about) = data.about;
    let context = row()
        .fixed()
        .gap(7.)
        .pad((11., 18.))
        .px(12.)
        .ink(p.muted)
        .border_b(1., p.line)
        .align(AlignItems::CENTER)
        .kids([
            icon(symbol, 14.),
            text(about).ellipsis().grow().min_w(0.),
            btn(p, Look::Text, "Back to Ask Geni")
                .px(12.)
                .pad(4.)
                .on(press(PanelPress::Back)),
        ]);
    let welcomes = data.asked.is_empty();
    let chips = data.chips.into_iter().enumerate().map(|(index, chip)| {
        let (symbol, words) = chip;
        press_row(p)
            .gap(11.)
            .pad(13.)
            .radius(11.)
            .border(1., p.line)
            .px(13.)
            .kids([
                icon(symbol, 17.).ink(p.accent),
                text(words).grow(),
                icon(Symbol::ArrowNe, 14.).ink(p.muted),
            ])
            .label(words)
            .on(press(PanelPress::Chip(index)))
    });
    let welcome = welcomes.then(|| {
        col()
            .wide()
            .gap(9.)
            .kid(
                col()
                    .align(AlignItems::CENTER)
                    .text_align(egui::Align::Center)
                    .gap(8.)
                    .pad((12., 0., 9.))
                    .kids([
                        h3(p, data.title).px(21.),
                        text(data.words).px(13.).line(1.55).ink(p.muted),
                    ]),
            )
            .kids(chips)
    });
    let last = data.asked.len().saturating_sub(1);
    let mut answer = data.answer;
    let turns = data
        .asked
        .into_iter()
        .enumerate()
        .map(move |(index, words)| {
            let question = row().justify(JustifyContent::FLEX_END).kid(
                text(words)
                    .px(13.5)
                    .pad((8., 12.))
                    .radius(14.)
                    .fill(p.tint2)
                    .selectable(),
            );
            let answer = if index == last {
                answer.take().map(|answer| answered(p, answer))
            } else {
                let again = btn_with(p, Look::Quiet, Symbol::History, "Show current result")
                    .on(press(PanelPress::Again(index)));
                Some(again)
            };
            col().wide().gap(12.).kid(question).maybe(answer)
        });
    let body = col()
        .scroll()
        .grow()
        .wide()
        .gap(22.)
        .pad((5., 14.))
        .maybe(welcome)
        .kids(turns)
        .id("manage answers");
    let ready = !data.draft.trim().is_empty();
    let field = Message {
        id: data.id,
        name: "Message Geni",
        hint: data.hint,
        size: 14.,
        line: 1.48,
        pad: 5.,
        tallest: 112.,
    };
    let composer = col().fixed().pad((9., 14., 12.)).kid(
        col()
            .wide()
            .gap(4.)
            .pad((7., 9., 9.))
            .radius(15.)
            .border(1., if data.focused { p.accent } else { p.border })
            .fill(p.paper)
            .kids([
                message(p, field, data.draft),
                row().align(AlignItems::CENTER).kids([
                    btn_with(p, Look::Quiet, Symbol::Plug, "Tools")
                        .px(12.)
                        .label("Review connected tools")
                        .on(press(PanelPress::Tools)),
                    space(),
                    btn_send(p, "Send", ready).on(press(PanelPress::Send)),
                ]),
            ]),
    );
    col().fill(p.list).kids([header, context, body, composer])
}

/// A wide button with its parts at the start.
fn press_row<'a>(p: &'static Palette) -> Part<'a> {
    press(p)
        .wide()
        .justify(JustifyContent::FLEX_START)
        .hover(|skin| {
            skin.edge(p.accent_line).fill(p.tint);
        })
}

fn answered<'a>(p: &'static Palette, answer: Answer) -> Part<'a> {
    let press = |press: PanelPress| TasksAction::Panel(press);
    let who = row()
        .gap(8.)
        .align(AlignItems::CENTER)
        .kids([orb(20.), strong(p, "Geni")]);
    let block = col().wide().gap(8.).kid(who);
    match answer {
        Answer::Guard(words) => block
            .kid(para(words).m(0.))
            .kid(row().kid(btn(p, Look::Soft, "Show all tasks").on(press(PanelPress::ShowAll)))),
        Answer::Nothing(words) => block.kid(para(words).m(0.)),
        Answer::Found {
            summary,
            rows,
            more,
        } => block
            .maybe(summary.map(|words| para(words).m(0.)))
            .kids(rows.into_iter().enumerate().map(|(index, found)| {
                let mark = match found.mark {
                    Mark::State(state, phase) => state_mark(p, state, 15., phase),
                    Mark::Icon(symbol) => icon(symbol, 15.).ink(p.muted),
                };
                press_row(p)
                    .gap(10.)
                    .pad((11., 12.))
                    .radius(10.)
                    .border(1., p.line)
                    .kids([
                        mark,
                        block_of(p, found.title.clone(), found.detail),
                        icon(Symbol::Right, 14.).ink(p.muted),
                    ])
                    .label(found.title)
                    .on(press(PanelPress::Found(index)))
            }))
            .maybe(more.map(|words| small(p, words).selectable())),
    }
}

fn block_of<'a>(p: &'static Palette, title: String, detail: String) -> Part<'a> {
    block().grow().min_w(0.).kids([
        text(title).font(13., 560).line(1.4).ink(p.ink),
        small(p, detail).mt(3.),
    ])
}

/// What an answer is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    Review,
    Explain,
    Upcoming,
    Guard,
}

/// What the words of someone ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asks {
    Answer(Intent),
    Tab(Tab),
    /// Geni answers it.
    Geni,
}

/// Whether the words hold one of these as a whole word.
fn has_word(words: &str, wanted: &[&str]) -> bool {
    let mut words = words.split(|c: char| !c.is_alphanumeric() && c != '-');
    words.any(|word| wanted.contains(&word))
}

/// How the panel reads what someone types on a tab.
pub fn asks(tab: Tab, words: &str, chosen: bool) -> Asks {
    let text = words.trim().to_lowercase();
    let text = text.trim_end_matches(['.', '!', '?']);
    let plain = text.replace("my ", "");
    match plain.as_str() {
        "show all tasks" | "open all tasks" => return Asks::Tab(Tab::All),
        "show suggested tasks" | "show suggestions" => return Asks::Tab(Tab::Suggested),
        "show scheduled tasks" | "show schedules" => return Asks::Tab(Tab::Scheduled),
        _ => {}
    }
    let explain = if chosen {
        Intent::Explain
    } else {
        Intent::Review
    };
    let answer = |intent| Asks::Answer(intent);
    let about = ["this suggestion", "this idea"];
    if tab == Tab::Suggested && (has_word(text, &["why"]) || about.iter().any(|a| text.contains(a)))
    {
        return answer(explain);
    }
    if tab == Tab::Scheduled {
        let one = ["this schedule", "this job", "last run", "did it run"];
        if one.iter().any(|a| text.contains(a)) {
            return answer(explain);
        }
        if has_word(text, &["next", "upcoming", "active"]) {
            return answer(Intent::Upcoming);
        }
    }
    let area = [
        "suggestion",
        "suggestions",
        "suggested",
        "task",
        "tasks",
        "schedule",
        "schedules",
        "scheduled",
        "job",
        "jobs",
        "routine",
        "routines",
        "review",
        "run",
        "runs",
        "paused",
    ];
    let review = match tab {
        Tab::All => {
            let needs = [
                "needs me",
                "need me",
                "needs my attention",
                "need my attention",
            ];
            let looks = [
                "review tasks",
                "review my tasks",
                "review to-dos",
                "review my to-dos",
            ];
            needs.iter().chain(&looks).any(|a| text.contains(a))
        }
        _ => has_word(text, &area),
    };
    if review {
        answer(Intent::Review)
    } else {
        Asks::Geni
    }
}

/// Those that need someone come first.
pub fn rank(status: TaskStatus) -> u8 {
    match status {
        TaskStatus::NeedsInput | TaskStatus::Failed => 0,
        TaskStatus::Ready => 1,
        TaskStatus::Stopped => 2,
        TaskStatus::Offline => 3,
        TaskStatus::Open => 4,
        TaskStatus::Working | TaskStatus::Watching => 5,
        TaskStatus::Resolved => 6,
    }
}

/// "1 task", "2 tasks".
pub fn counted(n: usize, one: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {one}{s}")
}

/// What the welcome says for the open tasks.
pub fn needing(statuses: impl Iterator<Item = TaskStatus>) -> String {
    let (mut waiting, mut ready) = (0, 0);
    for status in statuses {
        match status {
            TaskStatus::NeedsInput | TaskStatus::Failed => waiting += 1,
            TaskStatus::Ready => ready += 1,
            _ => {}
        }
    }
    let waits = match waiting {
        0 => None,
        1 => Some("1 needs input".to_owned()),
        n => Some(format!("{n} need input")),
    };
    let reviews = (ready > 0).then(|| format!("{ready} ready for review"));
    let parts: Vec<_> = [waits, reviews].into_iter().flatten().collect();
    if parts.is_empty() {
        "I can help you plan and delegate work.".into()
    } else {
        parts.join(" · ")
    }
}
