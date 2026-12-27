//! Manage Tasks. It answers from what the tabs hold and changes nothing. Words
//! that it has no answer for go to Geni.
use super::{Leads, TaskPanel, TaskStatus, TaskTarget, feed, suggested::IdeaKey};
use crate::geni::Destination;
use eframe::egui::{Id, Key, Modifiers, Ui};
use togle_native_terminal::{
    pages::{
        geni::{
            self as panel, Above, Body, Button, Compose, End, Geni, GeniAction, Head, Lead,
            Notices, Part, Room, Row, Send, Suggestion, Talk, Welcome, plain,
        },
        jobs::{PlanKey, PlanState},
        tasks::{Answer, Asks, Found, Intent, Mark, Tab, asks, counted, needing, rank},
    },
    ui::{GeniMark, Symbol},
    view::{self, Look},
};
use togle_session::Session;

/// A question that someone asked on a tab.
struct Turn {
    words: String,
    intent: Intent,
}

/// The drafts and the questions of each tab.
#[derive(Default)]
pub(super) struct ManageState {
    drafts: [String; 3],
    turns: [Vec<Turn>; 3],
    /// The panel just opened, so its box takes the keys.
    focus: bool,
    /// The newest answer comes into view.
    reveal: bool,
}

/// What the panel shows as Ask Geni does.
pub(crate) struct PanelHead {
    pub name: String,
    pub mark: GeniMark,
    pub notices: Notices,
}

/// A press in an answer.
#[derive(Clone, PartialEq)]
enum Press {
    /// One of the found entries.
    Found(usize),
    /// The tasks that someone can start.
    All,
}

/// An answer as the panel of Geni draws it.
fn parts<'a>(answer: Answer) -> Vec<Part<'a, Press>> {
    match answer {
        Answer::Guard(words) => {
            let all = Button::new(Look::Soft, "Show all tasks", Press::All);
            vec![plain(words), Part::Button(all)]
        }
        Answer::Nothing(words) => vec![plain(words)],
        Answer::Found {
            summary,
            rows,
            more,
        } => {
            let rows = rows.into_iter().enumerate().map(|(index, found)| {
                Part::Row(Row {
                    mark: match found.mark {
                        Mark::State(state, phase) => panel::Mark::State(state, phase),
                        Mark::Icon(symbol) => panel::Mark::Icon(symbol),
                    },
                    title: found.title,
                    strong: true,
                    detail: found.detail,
                    end: End::Arrow(14.),
                    press: Press::Found(index),
                })
            });
            let summary = summary.map(plain).into_iter();
            summary.chain(rows).chain(more.map(Part::Small)).collect()
        }
    }
}

fn at(tab: Tab) -> usize {
    match tab {
        Tab::All => 0,
        Tab::Suggested => 1,
        Tab::Scheduled => 2,
    }
}

/// An entry that an answer found, with how to open it.
enum Opens {
    Task(TaskTarget),
    Suggestion(IdeaKey),
    Plan(PlanKey),
}

/// An open task, as the panel counts and names it.
struct Open {
    key: TaskTarget,
    title: String,
    detail: String,
    status: TaskStatus,
}

impl TaskPanel {
    /// The open tasks of all computers, those that need someone first.
    fn open_tasks(&self, sessions: &[Session]) -> Vec<Open> {
        let mut open: Vec<_> = self
            .order(sessions)
            .into_iter()
            .filter_map(|key| {
                let status = self.status(&key, sessions)?;
                if status == TaskStatus::Resolved {
                    return None;
                }
                let (title, computer) = match &key {
                    TaskTarget::Local(id) => {
                        let task = self.tasks.iter().find(|task| task.id == *id)?;
                        (task.title.clone(), self.here.clone())
                    }
                    TaskTarget::Shared(..) => {
                        let row = self.shared.iter().find(|row| row.key() == key)?;
                        (row.title.clone(), row.name.clone())
                    }
                };
                // The mark already says how it stands.
                let account = self.account_of(&key).map(|account| account.label());
                let first = account.unwrap_or(feed::stands(status).1);
                let detail = format!("{first} · {computer}");
                Some(Open {
                    key,
                    title,
                    detail,
                    status,
                })
            })
            .collect();
        open.sort_by_key(|row| rank(row.status));
        open
    }

    /// The welcome and the answer of the tab, with what each found entry opens.
    fn answer(
        &self,
        tab: Tab,
        turn: Option<Intent>,
        sessions: &[Session],
    ) -> (String, String, Option<Answer>, Vec<Opens>) {
        let mut opens = Vec::new();
        let mut rows = Vec::new();
        match tab {
            Tab::All => {
                let open = self.open_tasks(sessions);
                let title = match open.len() {
                    0 => "No open computer tasks".to_owned(),
                    n => counted(n, "open task"),
                };
                let words = needing(open.iter().map(|row| row.status));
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
                        for row in open {
                            let state = feed::stands(row.status).0;
                            rows.push(Found {
                                mark: Mark::State(state, view::phase(row.key.name())),
                                title: row.title,
                                detail: row.detail,
                            });
                            opens.push(Opens::Task(row.key));
                        }
                        Answer::Found {
                            summary: Some("Tasks that need input or review come first.".into()),
                            rows: std::mem::take(&mut rows),
                            more: None,
                        }
                    }
                });
                (title, words, answer, opens)
            }
            Tab::Suggested => {
                let listed = self.suggestions.all_listed();
                let chosen = self.suggestions.chosen();
                let title = match listed.len() {
                    0 => "No suggestions to review".to_owned(),
                    n => counted(n, "suggestion"),
                };
                let words = if listed.is_empty() {
                    "Follow-ups from messages and meetings appear here."
                } else {
                    "I can explain each idea and show where it came from."
                };
                let answer = turn.map(|intent| {
                    if intent == Intent::Guard {
                        return Answer::Guard(
                            "Add a suggestion to All before asking me to work on it.".into(),
                        );
                    }
                    let one = intent == Intent::Explain;
                    let mut more = None;
                    for idea in &listed {
                        if one && Some(&idea.key) != chosen {
                            continue;
                        }
                        rows.push(Found {
                            mark: Mark::Icon(Symbol::GeniSpark),
                            title: idea.text.clone(),
                            detail: format!("Follow-up from {}", idea.origin),
                        });
                        opens.push(Opens::Suggestion(idea.key.clone()));
                        if one {
                            more = Some(format!("Source · {}", idea.origin));
                        }
                    }
                    if rows.is_empty() {
                        let gone = "That item is no longer in this view.";
                        let none = if one {
                            gone
                        } else {
                            "No suggestions to review."
                        };
                        return Answer::Nothing(none.into());
                    }
                    let summary = "Add the ones you want to do. I’ll wait for you to start them.";
                    Answer::Found {
                        summary: (!one).then(|| summary.to_owned()),
                        rows: std::mem::take(&mut rows),
                        more,
                    }
                });
                (title, words.into(), answer, opens)
            }
            Tab::Scheduled => {
                let mut plans = self.jobs.plans();
                plans.sort_by_key(|plan| (plan.state(), plan.next.clone(), plan.at.clone()));
                let active: Vec<_> = plans
                    .iter()
                    .filter(|plan| plan.state() == PlanState::Active)
                    .collect();
                let title = match active.len() {
                    0 => "No upcoming runs".to_owned(),
                    n => counted(n, "active schedule"),
                };
                let words = active.first().map_or_else(
                    || "Tell me what to do and when to run it.".to_owned(),
                    |plan| format!("Up next · {}", plan.title),
                );
                let chosen = self.plan_view.chosen(&plans);
                let answer = turn.map(|intent| {
                    if intent == Intent::Guard {
                        return Answer::Guard(
                            "Choose a task in All to start work. Your schedules are unchanged."
                                .into(),
                        );
                    }
                    let one = intent == Intent::Explain;
                    let mut more = None;
                    for plan in &plans {
                        let skips = match intent {
                            Intent::Explain => Some(&plan.key) != chosen.as_ref(),
                            Intent::Upcoming => plan.state() != PlanState::Active,
                            _ => false,
                        };
                        if skips {
                            continue;
                        }
                        let last = plan.runs.first();
                        let ran = last
                            .map(|run| format!(" · Last run · {}", run.state.name()))
                            .unwrap_or_default();
                        rows.push(Found {
                            mark: Mark::Icon(Symbol::Clock),
                            title: plan.title.clone(),
                            detail: format!("{} · {}{ran}", plan.state().name(), plan.timing(true)),
                        });
                        opens.push(Opens::Plan(plan.key.clone()));
                        if one {
                            let summary = last.map(|run| run.summary.clone());
                            more = Some(summary.filter(|words| !words.is_empty()).unwrap_or_else(
                                || "Open this schedule to review its settings.".to_owned(),
                            ));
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
                        rows: std::mem::take(&mut rows),
                        more,
                    }
                });
                (title, words, answer, opens)
            }
        }
    }

    /// The questions that one press asks, by the tab.
    fn chips(&self, tab: Tab) -> Vec<(Symbol, &'static str, Asks)> {
        let review = Asks::Answer(Intent::Review);
        let explain = Asks::Answer(Intent::Explain);
        match tab {
            Tab::All => {
                let mut chips = vec![(Symbol::GeniSpark, "What needs me?", review)];
                if !self.limited() {
                    chips.push((Symbol::Tasks, "Work through my to-dos", Asks::Geni));
                }
                chips.push((
                    Symbol::Inbox,
                    "Show suggested tasks",
                    Asks::Tab(Tab::Suggested),
                ));
                chips.push((
                    Symbol::Clock,
                    "Show scheduled tasks",
                    Asks::Tab(Tab::Scheduled),
                ));
                chips
            }
            Tab::Suggested => {
                let mut chips = Vec::new();
                if self.suggestions.chosen().is_some() {
                    chips.push((Symbol::GeniSpark, "Why this suggestion?", explain));
                }
                chips.push((Symbol::Inbox, "Review my suggestions", review));
                chips.push((Symbol::Tasks, "Show all tasks", Asks::Tab(Tab::All)));
                chips
            }
            Tab::Scheduled => {
                let upcoming = Asks::Answer(Intent::Upcoming);
                let mut chips = vec![(Symbol::Clock, "What runs next?", upcoming)];
                if !self.jobs.plans().is_empty() {
                    chips.push((Symbol::GeniSpark, "Explain this schedule", explain));
                }
                chips.push((Symbol::History, "Review my schedules", review));
                chips
            }
        }
    }

    /// Whether something keeps tasks off the list.
    fn limited(&self) -> bool {
        self.device.is_some() || self.filter.is_some() || self.project.is_some()
    }

    /// The words over the answers: what they cover.
    fn about(&self, tab: Tab, sessions: &[Session]) -> (Symbol, String) {
        let (symbol, place) = match tab {
            Tab::All => (Symbol::Tasks, "All tasks"),
            Tab::Suggested => (Symbol::GeniSpark, "Suggested"),
            Tab::Scheduled => (Symbol::Clock, "Scheduled"),
        };
        let mut parts = vec![place.to_owned(), self.limit(sessions)];
        if tab == Tab::All {
            let words = self.front.find.text().trim();
            if !words.is_empty() {
                parts.push(format!("“{words}”"));
            }
        }
        (symbol, parts.join(" · "))
    }

    /// Opens the panel with its box ready to write in, or closes it.
    pub(crate) fn turn_manage(&mut self) {
        self.managing = !self.managing;
        self.asked.focus = self.managing;
    }

    /// Fills the panel beside the page, in the room that Ask Geni has. Returns
    /// where someone goes from it.
    pub(crate) fn manage(
        &mut self,
        ui: &mut Ui,
        room: Room,
        head: PanelHead,
        sessions: &[Session],
    ) -> Option<Leads> {
        let tab = self.shown_tab();
        let slot = at(tab);
        // A frame that fails leaves the words as they were.
        let mut draft = self.asked.drafts[slot].clone();
        let id = Id::new(("manage tasks", slot));
        if std::mem::take(&mut self.asked.focus) && !room.narrow {
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        let focused = ui.memory(|memory| memory.has_focus(id));
        let entered = focused
            && !draft.trim().is_empty()
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let turns = &self.asked.turns[slot];
        let intent = turns.last().map(|turn| turn.intent);
        let (title, text, answer, opens) = self.answer(tab, intent, sessions);
        let chips = self.chips(tab);
        let suggestions = chips.iter().map(|(symbol, words, _)| Suggestion {
            symbol: *symbol,
            words: (*words).to_owned(),
        });
        let last = turns.len().saturating_sub(1);
        let mut answer = answer.map(parts);
        let asked = turns.iter().enumerate().map(|(index, turn)| panel::Turn {
            question: Some(turn.words.clone()),
            answer: match answer.take_if(|_| index == last) {
                Some(parts) => panel::Answer::Open(parts),
                None => panel::Answer::Folded("Show current result".to_owned()),
            },
            copy: false,
        });
        let (symbol, about) = self.about(tab, sessions);
        let hint = match tab {
            Tab::All => "Ask about your tasks…",
            Tab::Suggested => "Ask about suggestions…",
            Tab::Scheduled => "What should I do and when?",
        };
        let talk = Talk {
            above: vec![Above::Tasks {
                symbol,
                words: about,
                back: true,
            }],
            trail: Vec::new(),
            welcome: Welcome {
                tasks: true,
                title,
                text,
                suggestions: suggestions.collect(),
                extra: 0,
            },
            earlier: None,
            older: false,
            turns: asked.collect(),
            reveal: self.asked.reveal,
            notes: Vec::new(),
            notices: Some(head.notices),
            compose: Compose {
                id,
                rows: panel::rows(ui, &draft, room.width),
                send: match draft.trim().is_empty() {
                    true => Send::Empty,
                    false => Send::Ready,
                },
                draft: &mut draft,
                hint: hint.to_owned(),
                focused,
                lead: Lead::Tools,
                meeting: None,
                clears: !turns.is_empty(),
                talk: None,
                note: String::new(),
            },
        };
        let page = Geni {
            name: head.name,
            manage: true,
            mark: head.mark,
            head: Head::Plain,
            body: Body::Talk(talk),
        };
        let p = view::colors(ui);
        let area = ui.max_rect();
        let mut actions = view::show(ui, area, panel::geni(p, page, room)).actions;
        self.asked.reveal = false;
        if entered {
            actions.push(GeniAction::Send);
        }
        self.asked.drafts[slot] = draft;

        let mut leads = None;
        let mut opens: Vec<Option<Opens>> = opens.into_iter().map(Some).collect();
        for action in actions {
            match action {
                GeniAction::Close => self.managing = false,
                GeniAction::Main => {
                    self.managing = false;
                    leads = Some(Leads::Panel);
                }
                GeniAction::Sessions => leads = Some(Leads::Go(Destination::Sessions)),
                GeniAction::Settings => leads = Some(Leads::Go(Destination::Assistant)),
                GeniAction::Decisions | GeniAction::Activity => {
                    let activity = action == GeniAction::Activity;
                    leads = Some(Leads::Go(Destination::Overview { activity }));
                }
                GeniAction::Clear => self.asked.turns[slot].clear(),
                GeniAction::Tools => {
                    self.managing = false;
                    let words = "Which tools are connected to Inbox and Calendar?";
                    leads = Some(Leads::Ask(words.into()));
                }
                GeniAction::Suggest(index) => {
                    if let Some((_, words, asks)) = chips.get(index) {
                        leads = self.ask(tab, (*words).to_owned(), *asks).or(leads);
                    }
                }
                GeniAction::Send => {
                    let words = std::mem::take(&mut self.asked.drafts[slot]);
                    let words = words.trim().to_owned();
                    if !words.is_empty() {
                        let chosen = match tab {
                            Tab::Suggested => self.suggestions.chosen().is_some(),
                            _ => !self.jobs.plans().is_empty(),
                        };
                        let asks = asks(tab, &words, chosen);
                        leads = self.ask(tab, words, asks).or(leads);
                    }
                }
                GeniAction::Unfold(index) => {
                    let turns = &mut self.asked.turns[slot];
                    if let Some(Turn { words, intent }) = turns.get(index) {
                        let (words, intent) = (words.clone(), *intent);
                        turns.push(Turn { words, intent });
                        self.asked.reveal = true;
                    }
                }
                GeniAction::Do(Press::All) => self.show_tab(Tab::All),
                GeniAction::Do(Press::Found(index)) => {
                    if let Some(found) = opens.get_mut(index).and_then(Option::take) {
                        self.open_found(found);
                    }
                }
                // Nothing in this panel asks for the rest.
                _ => {}
            }
            ui.ctx().request_repaint();
        }
        leads
    }

    /// Answers a question, turns to a tab, or passes the words to Geni.
    fn ask(&mut self, tab: Tab, words: String, asks: Asks) -> Option<Leads> {
        match asks {
            Asks::Answer(intent) => {
                self.asked.turns[at(tab)].push(Turn { words, intent });
                self.asked.reveal = true;
                None
            }
            Asks::Tab(tab) => {
                self.show_tab(tab);
                None
            }
            Asks::Geni => {
                self.managing = false;
                Some(Leads::Ask(words))
            }
        }
    }

    fn open_found(&mut self, found: Opens) {
        match found {
            Opens::Task(task) => {
                self.show_tab(Tab::All);
                self.select(Some(task));
            }
            Opens::Suggestion(key) => {
                self.show_tab(Tab::Suggested);
                self.suggestions.choose(key);
            }
            Opens::Plan(key) => {
                self.show_tab(Tab::Scheduled);
                self.choose_plan(key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_reach_the_answer_of_their_tab_or_geni() {
        let answer = Asks::Answer;
        assert_eq!(
            asks(Tab::All, "What needs me?", false),
            answer(Intent::Review)
        );
        assert_eq!(
            asks(Tab::All, "Show suggested tasks", false),
            Asks::Tab(Tab::Suggested)
        );
        assert_eq!(
            asks(Tab::All, "show my scheduled tasks", false),
            Asks::Tab(Tab::Scheduled)
        );
        assert_eq!(
            asks(Tab::Suggested, "Open all tasks", true),
            Asks::Tab(Tab::All)
        );
        assert_eq!(
            asks(Tab::Suggested, "Why this suggestion?", true),
            answer(Intent::Explain)
        );
        assert_eq!(asks(Tab::Suggested, "Why?", false), answer(Intent::Review));
        // Work on an idea only lists the ideas. Nothing starts.
        assert_eq!(
            asks(Tab::Suggested, "Work on this task", true),
            answer(Intent::Review)
        );
        assert_eq!(
            asks(Tab::Scheduled, "What runs next?", true),
            answer(Intent::Upcoming)
        );
        assert_eq!(
            asks(Tab::Scheduled, "Did it run?", true),
            answer(Intent::Explain)
        );
        assert_eq!(asks(Tab::All, "Draft a reply to Sofia", false), Asks::Geni);
    }

    #[test]
    fn the_welcome_names_what_needs_someone() {
        use TaskStatus::{NeedsInput, Open, Ready, Working};
        assert_eq!(
            needing([NeedsInput, Ready].into_iter()),
            "1 needs input · 1 ready for review"
        );
        assert_eq!(
            needing([NeedsInput, NeedsInput].into_iter()),
            "2 need input"
        );
        assert_eq!(
            needing([Open, Working].into_iter()),
            "I can help you plan and delegate work."
        );
    }
}
