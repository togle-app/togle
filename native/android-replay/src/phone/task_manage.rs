//! Manage Tasks on the phone. It answers from what the tabs hold and changes
//! nothing. Words that it has no answer for go to Geni. The tasks that stay on
//! the phone are not part of an answer.
use super::super::task_feeds::Feeds;
use super::{Navigation, PersonalTasks, Review, Tab, TaskList, board, rows, shared};
use eframe::egui::{self, Id, Key, Modifiers};
use togle_native_reach::DeviceTask;
use togle_native_terminal::{
    pages::tasks::{
        self as page, Answer, Asks, Found, Intent, ManagePanel, PanelPress, TasksAction, asks,
        counted, needing, rank,
    },
    ui::{Symbol, TaskStatus},
    view,
};

const TOOLS: &str = "Which tools are connected to Inbox and Calendar?";

/// The drafts and the questions of each tab.
#[derive(Clone, Default)]
pub(super) struct State {
    drafts: [String; 3],
    turns: [Vec<(String, Intent)>; 3],
}

impl State {
    /// Geni has these words now.
    pub(super) fn taken(&mut self, words: &str) {
        for draft in &mut self.drafts {
            if draft.trim() == words {
                draft.clear();
            }
        }
    }
}

/// An entry that an answer found, with how to open it.
enum Opens {
    Task(Review),
    Suggestion(String),
    /// The name of its row on Scheduled.
    Plan(String),
}

struct Said {
    title: String,
    words: String,
    answer: Option<Answer>,
    opens: Vec<Opens>,
}

fn at(tab: page::Tab) -> usize {
    match tab {
        page::Tab::All => 0,
        page::Tab::Suggested => 1,
        page::Tab::Scheduled => 2,
    }
}

/// Draws the panel over the Tasks screen and does what someone pressed.
pub(super) fn show<'b>(
    view: &mut TaskList,
    ui: &mut egui::Ui,
    feeds: &Feeds,
    personal: Option<&PersonalTasks>,
    agent: &impl Fn(&str, &str) -> Option<&'b DeviceTask>,
) -> Option<Navigation> {
    let tab = view.page_tab();
    let slot = at(tab);
    let mut draft = std::mem::take(&mut view.manage.drafts[slot]);
    let id = Id::new(("phone-manage-tasks", slot));
    let focused = ui.memory(|memory| memory.has_focus(id));
    let entered = focused
        && !draft.trim().is_empty()
        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
    let intent = view.manage.turns[slot].last().map(|turn| turn.1);
    let said = answer(view, tab, intent, feeds, personal, agent);
    let chips = chips(view, tab, feeds);
    let about = match tab {
        page::Tab::All => (Symbol::Tasks, "All tasks"),
        page::Tab::Suggested => (Symbol::GeniSpark, "Suggested"),
        page::Tab::Scheduled => (Symbol::Clock, "Scheduled"),
    };
    let mut covers = vec![about.1.to_owned()];
    if tab == page::Tab::All {
        if view.filter.active() {
            covers.push(view.limits(feeds));
        }
        let words = view.query.trim();
        if !words.is_empty() {
            covers.push(format!("“{words}”"));
        }
    }
    let data = ManagePanel {
        about: (about.0, covers.join(" · ")),
        title: said.title,
        words: said.words,
        chips: chips
            .iter()
            .map(|(symbol, words, _)| (*symbol, *words))
            .collect(),
        asked: view.manage.turns[slot]
            .iter()
            .map(|turn| turn.0.clone())
            .collect(),
        answer: said.answer,
        id,
        draft: &mut draft,
        hint: match tab {
            page::Tab::All => "Ask about your tasks…",
            page::Tab::Suggested => "Ask about suggestions…",
            page::Tab::Scheduled => "What should I do and when?",
        },
        focused,
    };
    let room = ui.available_rect_before_wrap();
    let palette = view::colors(ui);
    let mut actions = view::show(ui, room, page::manage(palette, data)).actions;
    if entered {
        actions.push(TasksAction::Panel(PanelPress::Send));
    }
    view.manage.drafts[slot] = draft;

    let mut leads = None;
    let mut opens: Vec<Option<Opens>> = said.opens.into_iter().map(Some).collect();
    for action in actions {
        let TasksAction::Panel(press) = action else {
            continue;
        };
        match press {
            PanelPress::Close => view.managing = false,
            PanelPress::Back => {
                view.managing = false;
                leads = Some(Navigation::Geni);
            }
            PanelPress::ShowAll => {
                view.apply_tab(Tab::All);
            }
            PanelPress::Tools => {
                view.managing = false;
                leads = Some(Navigation::Ask(TOOLS.into()));
            }
            PanelPress::Chip(index) => {
                if let Some((_, words, asks)) = chips.get(index) {
                    leads = ask(view, tab, (*words).to_owned(), *asks).or(leads);
                }
            }
            PanelPress::Send => {
                let words = view.manage.drafts[slot].trim().to_owned();
                if !words.is_empty() {
                    let chosen = view.opened();
                    let read = asks(tab, &words, chosen);
                    leads = match ask(view, tab, words, read) {
                        Some(Navigation::Ask(words)) => Some(Navigation::Question(words)),
                        other => {
                            view.manage.drafts[slot].clear();
                            other.or(leads)
                        }
                    };
                }
            }
            PanelPress::Again(index) => {
                if let Some(again) = view.manage.turns[slot].get(index).cloned() {
                    view.manage.turns[slot].push(again);
                }
            }
            PanelPress::Found(index) => {
                if let Some(found) = opens.get_mut(index).and_then(Option::take) {
                    open(view, found);
                }
            }
        }
        ui.ctx().request_repaint();
    }
    leads
}

/// Answers a question, turns to a tab, or passes the words to Geni.
fn ask(view: &mut TaskList, tab: page::Tab, words: String, asks: Asks) -> Option<Navigation> {
    match asks {
        Asks::Answer(intent) => {
            view.manage.turns[at(tab)].push((words, intent));
            None
        }
        Asks::Tab(tab) => {
            view.apply_tab(match tab {
                page::Tab::All => Tab::All,
                page::Tab::Suggested => Tab::Suggested,
                page::Tab::Scheduled => Tab::Scheduled,
            });
            None
        }
        Asks::Geni => {
            view.managing = false;
            Some(Navigation::Ask(words))
        }
    }
}

fn open(view: &mut TaskList, found: Opens) {
    view.managing = false;
    match found {
        Opens::Task(review) => {
            view.apply_tab(Tab::All);
            match review {
                Review::Personal(id) => view.selected = Some(id),
                Review::Shared(host, id) => view.shared.selected = Some((host, id)),
            }
        }
        Opens::Suggestion(key) => {
            view.apply_tab(Tab::Suggested);
            view.suggestion = Some(key);
        }
        Opens::Plan(key) => {
            view.apply_tab(Tab::Scheduled);
            view.choose(&key);
        }
    }
}

/// The questions that one press asks, by the tab.
fn chips(view: &TaskList, tab: page::Tab, feeds: &Feeds) -> Vec<(Symbol, &'static str, Asks)> {
    let review = Asks::Answer(Intent::Review);
    let explain = Asks::Answer(Intent::Explain);
    match tab {
        page::Tab::All => {
            let mut chips = vec![(Symbol::GeniSpark, "What needs me?", review)];
            if !view.filter.active() {
                chips.push((Symbol::Tasks, "Work through my to-dos", Asks::Geni));
            }
            chips.push((
                Symbol::Mail,
                "Show suggested tasks",
                Asks::Tab(page::Tab::Suggested),
            ));
            chips.push((
                Symbol::Clock,
                "Show scheduled tasks",
                Asks::Tab(page::Tab::Scheduled),
            ));
            chips
        }
        page::Tab::Suggested => {
            let mut chips = Vec::new();
            if view.suggestion.is_some() {
                chips.push((Symbol::GeniSpark, "Why this suggestion?", explain));
            }
            chips.push((Symbol::Mail, "Review my suggestions", review));
            chips.push((Symbol::Tasks, "Show all tasks", Asks::Tab(page::Tab::All)));
            chips
        }
        page::Tab::Scheduled => {
            let upcoming = Asks::Answer(Intent::Upcoming);
            let mut chips = vec![(Symbol::Clock, "What runs next?", upcoming)];
            if feeds
                .reports()
                .iter()
                .any(|report| !report.tasks.scheduled.is_empty())
            {
                chips.push((Symbol::GeniSpark, "Explain this schedule", explain));
            }
            chips.push((Symbol::History, "Review my schedules", review));
            chips
        }
    }
}

/// The welcome and the answer of the tab, with what each found entry opens.
fn answer<'b>(
    view: &TaskList,
    tab: page::Tab,
    turn: Option<Intent>,
    feeds: &Feeds,
    personal: Option<&PersonalTasks>,
    agent: &impl Fn(&str, &str) -> Option<&'b DeviceTask>,
) -> Said {
    let reports = feeds.reports();
    let visible = view.filter.visible(&reports);
    match tab {
        page::Tab::All => {
            // Only the tasks that a computer keeps.
            let words = view.query.trim().to_lowercase();
            let mut open =
                rows::groups(rows::collect(&reports, &[], agent), &view.filter, &words).0;
            open.sort_by_key(|row| rank(row.activity.status));
            let title = match open.len() {
                0 => "No open computer tasks".to_owned(),
                n => counted(n, "open task"),
            };
            let words = needing(open.iter().map(|row| row.activity.status));
            let mut opens = Vec::new();
            let answer = turn.map(|intent| match intent {
                Intent::Guard => Answer::Guard(
                    "Nothing started. Choose a computer task or clear the filters before \
                     delegating. Private phone tasks stay on your phone."
                        .into(),
                ),
                _ if open.is_empty() => {
                    Answer::Nothing("No open computer tasks in this view.".into())
                }
                _ => {
                    let found = open.iter().map(|row| {
                        let status: TaskStatus = row.activity.status;
                        let (state, said) = board::stands(status);
                        opens.push(Opens::Task(row.review()));
                        Found {
                            mark: page::Mark::State(state, view::phase(row.title())),
                            title: row.title().to_owned(),
                            detail: format!("{said} · {}", row.device()),
                        }
                    });
                    Answer::Found {
                        summary: Some("Tasks that need input or review come first.".into()),
                        rows: found.collect(),
                        more: None,
                    }
                }
            });
            Said {
                title,
                words,
                answer,
                opens,
            }
        }
        page::Tab::Suggested => {
            let listed = shared::ideas(&visible, "", personal);
            let title = match listed.len() {
                0 => "No suggestions to review".to_owned(),
                n => counted(n, "suggestion"),
            };
            let words = if listed.is_empty() {
                "Follow-ups from messages and meetings appear here."
            } else {
                "I can explain each idea and show where it came from."
            };
            let mut opens = Vec::new();
            let answer = turn.map(|intent| {
                if intent == Intent::Guard {
                    return Answer::Guard(
                        "Add a suggestion to All before asking me to work on it.".into(),
                    );
                }
                let one = intent == Intent::Explain;
                let mut rows = Vec::new();
                let mut more = None;
                for idea in &listed {
                    if one && Some(&idea.key) != view.suggestion.as_ref() {
                        continue;
                    }
                    rows.push(Found {
                        mark: page::Mark::Icon(Symbol::Mail),
                        title: idea.title.clone(),
                        detail: format!("Follow-up from {}", idea.source),
                    });
                    opens.push(Opens::Suggestion(idea.key.clone()));
                    if one {
                        more = Some(format!("Source · {}", idea.source));
                    }
                }
                if rows.is_empty() {
                    let none = if one {
                        "That item is no longer in this view."
                    } else {
                        "No suggestions to review."
                    };
                    return Answer::Nothing(none.into());
                }
                let summary = "Add the ones you want to do. I’ll wait for you to start them.";
                Answer::Found {
                    summary: (!one).then(|| summary.to_owned()),
                    rows,
                    more,
                }
            });
            Said {
                title,
                words: words.into(),
                answer,
                opens,
            }
        }
        page::Tab::Scheduled => scheduled(view, turn, view.schedules(feeds, &visible, "", None)),
    }
}

fn scheduled(view: &TaskList, turn: Option<Intent>, groups: Vec<page::Group>) -> Said {
    let active: Vec<_> = groups
        .iter()
        .filter(|group| group.name == "Active")
        .flat_map(|group| &group.rows)
        .collect();
    let title = match active.len() {
        0 => "No upcoming runs".to_owned(),
        n => counted(n, "active schedule"),
    };
    let words = active.first().map_or_else(
        || "Tell me what to do and when to run it.".to_owned(),
        |row| format!("Up next · {}", row.title),
    );
    let chosen = view.scheduled();
    let mut opens = Vec::new();
    let answer = turn.map(|intent| {
        if intent == Intent::Guard {
            return Answer::Guard(
                "Choose a task in All to start work. Your schedules are unchanged.".into(),
            );
        }
        let one = intent == Intent::Explain;
        let mut rows = Vec::new();
        for group in &groups {
            for row in &group.rows {
                let skips = match intent {
                    Intent::Explain => Some(&row.key) != chosen.as_ref(),
                    Intent::Upcoming => group.name != "Active",
                    _ => false,
                };
                if skips {
                    continue;
                }
                rows.push(Found {
                    mark: page::Mark::Icon(Symbol::Clock),
                    title: row.title.clone(),
                    detail: format!("{} · {}", group.name, row.detail),
                });
                opens.push(Opens::Plan(row.key.clone()));
            }
        }
        if rows.is_empty() {
            let none = match intent {
                Intent::Explain => "That item is no longer in this view.",
                Intent::Upcoming => "No active schedules in this view.",
                _ => "Nothing scheduled yet.",
            };
            return Answer::Nothing(none.into());
        }
        let summary = if intent == Intent::Upcoming {
            "Upcoming runs, earliest first."
        } else {
            "You can review timing and results in each schedule."
        };
        Answer::Found {
            summary: (!one).then(|| summary.to_owned()),
            rows,
            more: one.then(|| "Open this schedule to review its settings.".to_owned()),
        }
    });
    Said {
        title,
        words,
        answer,
        opens,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_leaves_the_box_only_once_geni_has_it() {
        let mut state = State::default();
        state.drafts[1] = " Which of these can wait? ".into();
        // Someone wrote more since the words went to Geni.
        state.taken("Which of these");
        assert_eq!(state.drafts[1], " Which of these can wait? ");
        state.taken("Which of these can wait?");
        assert!(state.drafts.iter().all(String::is_empty));
    }
}
