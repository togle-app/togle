//! The next steps in letters and the follow-ups from meetings. Each one can
//! become a task.
use super::{
    Around, Asked, Canvas, Front, Leads, Message, TaskDevice, TaskPanel, Undo, feed::Folds,
    list::Devices,
};
use crate::{
    launcher::refresh::{Errand, Pending},
    services::LetterKey,
};
use eframe::egui::{Context, Id, Ui};
use std::{
    collections::BTreeMap,
    io,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::{
    lend,
    pages::tasks::{
        Detail, Group, List, Mark, Nothing, Notice, Origin, Row, Suggestion, Tab, TasksAction,
    },
    ui::{MenuItem, Symbol, menu_divider, menu_heading},
};
use togle_session::{Action, LetterSuggestion, Reply, Task, TaskSuggestion};

/// The name of a suggestion on the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum IdeaKey {
    Letter(String),
    Meeting(u64),
}

impl IdeaKey {
    fn name(&self) -> String {
        match self {
            Self::Letter(id) => format!("letter {id}"),
            Self::Meeting(id) => format!("meeting {id}"),
        }
    }

    /// What tells the host about a decision.
    fn resolve(&self, add: bool) -> Action {
        match self.clone() {
            Self::Letter(id) => Action::ResolveLetterSuggestion { id, add },
            Self::Meeting(id) => Action::ResolveTaskSuggestion { id, add },
        }
    }
}

/// Where a suggestion comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Letter(LetterKey),
    Meeting(u64),
}

impl Source {
    pub(super) fn symbol(&self) -> Symbol {
        match self {
            Self::Letter(_) => Symbol::Mail,
            Self::Meeting(_) => Symbol::Calendar2,
        }
    }

    /// The part of the list that has it.
    fn part(&self) -> &'static str {
        match self {
            Self::Letter(_) => INBOX,
            Self::Meeting(_) => "Meeting recap",
        }
    }
}

const INBOX: &str = "Inbox";

/// Something that someone may want to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Idea {
    pub key: IdeaKey,
    pub text: String,
    /// The title of the letter or of the meeting.
    pub origin: String,
    pub source: Source,
    /// Work or Personal, when the host says so.
    account: String,
    /// Why it is here.
    reason: String,
}

impl From<TaskSuggestion> for Idea {
    fn from(row: TaskSuggestion) -> Self {
        let account = row.account.map(|account| account.label().to_owned());
        Self {
            key: IdeaKey::Meeting(row.id),
            text: row.text,
            reason: format!(
                "This is a follow-up in the recap of “{}”.",
                row.meeting_title
            ),
            origin: row.meeting_title,
            source: Source::Meeting(row.meeting),
            account: account.unwrap_or_default(),
        }
    }
}

impl From<LetterSuggestion> for Idea {
    fn from(row: LetterSuggestion) -> Self {
        let from = row.sender.map(|sender| format!(" from {sender}"));
        let due = row.due.map(|due| format!(" Due {due}."));
        let reason = format!(
            "This is the next step for “{}”{} in {}.{}",
            row.letter,
            from.unwrap_or_default(),
            row.service.label(),
            due.unwrap_or_default(),
        );
        Self {
            key: IdeaKey::Letter(row.id),
            text: row.text,
            reason,
            origin: row.letter,
            source: Source::Letter(LetterKey::here(row.thread.as_deref(), &row.update)),
            account: row.account.label().to_owned(),
        }
    }
}

/// What the list is limited to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Only {
    Letters,
    /// The follow-ups of this meeting.
    Meeting(u64),
}

impl Only {
    fn has(self, idea: &Idea) -> bool {
        match (self, &idea.source) {
            (Self::Letters, Source::Letter(_)) => true,
            (Self::Meeting(meeting), Source::Meeting(of)) => meeting == *of,
            _ => false,
        }
    }
}

/// A decision that the host has not answered yet.
struct Sent {
    key: IdeaKey,
    adds: bool,
    errand: Errand,
    /// What took its place on the page.
    next: Option<IdeaKey>,
}

#[derive(Default)]
pub(super) struct SuggestedPanel {
    rows: Vec<Idea>,
    /// This host is too old to send them.
    missing: bool,
    checked: Option<Instant>,
    pending: Pending,
    /// Why the last read failed.
    unread: Option<String>,
    front: Front,
    folds: Folds,
    from: Option<Only>,
    /// The list is limited to another computer. All suggestions come from the
    /// letters and the meetings of this one.
    elsewhere: bool,
    selected: Option<IdeaKey>,
    /// A narrow window shows the page of the selected one.
    open: bool,
    /// The one that someone adds to Tasks.
    add: Option<IdeaKey>,
    /// The dismissed one that Undo can still bring back, and until when. The
    /// host hears of it after that.
    held: Option<(IdeaKey, Instant)>,
    /// A dismissed one that the host has to hear of now.
    drop: Option<IdeaKey>,
    sent: Vec<Sent>,
}

/// How long Undo can bring a dismissed suggestion back.
pub(super) const UNDO: Duration = Duration::from_secs(5);

/// What someone did on the page of a suggestion.
pub(super) enum Followed {
    Source(Source),
    /// Dismissed, with the way back.
    Dismissed(IdeaKey),
}

impl SuggestedPanel {
    /// What the panel of Manage Tasks tells of them.
    pub(super) fn all_listed(&self) -> Vec<&Idea> {
        self.shown()
    }

    pub(super) fn chosen(&self) -> Option<&IdeaKey> {
        self.current().map(|row| &row.key)
    }

    pub(super) fn choose(&mut self, key: IdeaKey) {
        self.selected = Some(key);
        self.open = true;
    }

    /// The ones that wait: what to do, and where it came from.
    pub(super) fn waiting(&self) -> impl Iterator<Item = (&str, &str)> {
        let rows = self.rows.iter();
        rows.map(|row| (row.text.as_str(), row.origin.as_str()))
    }

    /// Whether a narrow window shows the page instead of the list.
    fn reads(&self) -> bool {
        self.open && self.selected.is_some()
    }

    pub(super) fn refresh(&mut self, ctx: &Context, client: &mut Client) {
        let letters = client.supports_letter_suggestions();
        self.missing = !client.supports_task_suggestions();
        if self.missing {
            return;
        }
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        let ask = || -> Vec<Action> {
            let letters = letters.then_some(Action::LetterSuggestions);
            letters
                .into_iter()
                .chain([Action::TaskSuggestions])
                .collect()
        };
        let last = &mut self.checked;
        let Some(replies) = self.pending.renew_all(ctx, client, last, interval, ask) else {
            return;
        };
        self.unread = match read(replies) {
            Ok(rows) => {
                self.take(rows);
                None
            }
            Err(error) => Some(error),
        };
    }

    fn take(&mut self, rows: Vec<Idea>) {
        self.rows = rows;
        let rows = &self.rows;
        self.from = self
            .from
            .filter(|only| rows.iter().any(|row| only.has(row)));
        let before = self.selected.take();
        self.selected = before.filter(|key| rows.iter().any(|row| row.key == *key));
    }

    fn holds(&self, key: &IdeaKey) -> bool {
        self.held.as_ref().is_some_and(|(held, _)| held == key)
    }

    /// The host still has to hear or to answer a decision.
    pub(super) fn waits(&self) -> bool {
        let decided = self.drop.is_some() || self.add.is_some();
        decided || self.held.is_some() || !self.sent.is_empty()
    }

    /// Someone decided on it, so the list goes on without it.
    fn decided(&self, key: &IdeaKey) -> bool {
        self.holds(key)
            || self.drop.as_ref() == Some(key)
            || self.sent.iter().any(|sent| sent.key == *key)
    }

    fn shown(&self) -> Vec<&Idea> {
        let query = self.front.find.text().trim().to_lowercase();
        let rows = self.rows.iter();
        rows.filter(|row| !self.elsewhere && !self.decided(&row.key))
            .filter(|row| self.from.is_none_or(|only| only.has(row)))
            .filter(|row| {
                let words = [&row.text, &row.origin, &row.account];
                let part = row.source.part().to_lowercase();
                part.contains(&query)
                    || words
                        .iter()
                        .any(|text| text.to_lowercase().contains(&query))
            })
            .collect()
    }

    /// What the list is limited to now, or nothing.
    fn filter(&self) -> Option<Id> {
        let words = self.front.find.text().trim();
        let limited = self.from.is_some() || self.elsewhere || !words.is_empty();
        limited.then(|| Id::new(("suggested", self.from, self.elsewhere, words)))
    }

    /// Opens the group of the one on the page.
    fn unfold(&mut self) {
        let Some(part) = self.current().map(|row| row.source.part()) else {
            return;
        };
        let filter = self.filter();
        if !self.folds.is_open(part, filter) {
            self.folds.turn(part, filter);
        }
    }

    /// The one on the page: what someone chose, or the first of the list.
    fn current(&self) -> Option<&Idea> {
        let shown = self.shown();
        let mut chosen = shown.iter();
        let chosen = chosen.find(|row| Some(&row.key) == self.selected.as_ref());
        chosen.or(shown.first()).copied()
    }

    fn list(&self, device: Option<String>) -> List<'static> {
        let from = self.from.and_then(|only| match only {
            Only::Letters => Some(INBOX.to_owned()),
            Only::Meeting(_) => {
                let row = self.rows.iter().find(|row| only.has(row))?;
                Some(row.origin.clone())
            }
        });
        let filter = self.filter();
        let mut groups: Vec<Group> = Vec::new();
        for row in self.shown() {
            let part = row.source.part();
            if groups.last().is_none_or(|group| group.name != part) {
                groups.push(Group {
                    key: part.into(),
                    name: part.into(),
                    count: 0,
                    open: Some(self.folds.is_open(part, filter)),
                    rows: Vec::new(),
                });
            }
            if let Some(group) = groups.last_mut() {
                group.count += 1;
                group.rows.push(Row {
                    key: row.key.name(),
                    mark: Mark::Icon(row.source.symbol()),
                    title: row.text.clone(),
                    state: None,
                    detail: row.origin.clone(),
                    time: String::new(),
                    away: 0.,
                });
            }
        }
        let filtered = filter.is_some();
        let note = if self.missing {
            let words = "Update Togle to see suggested tasks.";
            Some((words.to_owned(), None))
        } else {
            let retry = Some("Try again".to_owned());
            self.unread.clone().map(|words| (words, retry))
        };
        let none = if filtered {
            "No matching suggestions"
        } else {
            Tab::Suggested.empty()
        };
        List {
            tab: Tab::Suggested,
            managing: false,
            devices: from.map(|origin| format!("From {origin}")).or(device),
            search: None,
            limits: !self.rows.is_empty(),
            request: None,
            note: note.map(|(words, button)| Notice { words, button }),
            groups,
            selected: self.current().map(|row| row.key.name()),
            reveal: false,
            none: Some(Nothing {
                words: none.into(),
                clear: filtered,
            }),
            links: Vec::new(),
        }
    }

    /// What someone sees, by where it comes from.
    fn filters(&mut self, ui: &mut Ui, devices: &mut Devices<'_>) {
        if MenuItem::new("Search suggestions").show(ui, true) {
            self.front.find.toggle();
        }
        menu_divider(ui);
        if devices.label().is_some() {
            devices.menu(ui);
            menu_divider(ui);
        }
        menu_heading(ui, "Source");
        let letters = self.rows.iter().any(|row| Only::Letters.has(row));
        let letters = letters.then_some((Only::Letters, INBOX.to_owned()));
        let meetings: BTreeMap<_, _> = self
            .rows
            .iter()
            .filter_map(|row| match row.source {
                Source::Meeting(meeting) => Some((meeting, row.origin.clone())),
                Source::Letter(_) => None,
            })
            .collect();
        let meetings = meetings.into_iter();
        let meetings = meetings.map(|(meeting, name)| (Only::Meeting(meeting), name));
        let every = MenuItem::new("All sources").checked(self.from.is_none());
        if every.show(ui, true) {
            self.from = None;
        }
        for (only, name) in letters.into_iter().chain(meetings) {
            let chosen = self.from == Some(only);
            if MenuItem::new(&name).checked(chosen).show(ui, true) {
                self.from = Some(only);
            }
        }
    }

    /// Draws the list with the page of one suggestion. Returns what the tabs
    /// have in common, and what someone did that reaches past them.
    fn show(
        &mut self,
        ui: &mut Ui,
        geni: bool,
        mut devices: Devices<'_>,
    ) -> (Vec<TasksAction>, Option<Followed>) {
        self.elsewhere = matches!(devices.chosen, Some(TaskDevice::Shared(_)));
        let list = self.list(devices.label());
        let sorted = Id::new((self.filter(), self.folds.state(self.filter())));
        let current = self.current().cloned();
        let open = self.reads();
        let (actions, order, at) = lend::part(
            self,
            |tab| &mut tab.front,
            |tab, front| {
                let canvas = Canvas::new(ui, front, list, sorted, open, geni);
                let order: Vec<_> = tab.shown().iter().map(|row| row.key.clone()).collect();
                let at = current
                    .as_ref()
                    .and_then(|row| order.iter().position(|key| *key == row.key));
                let here = devices.here.to_owned();
                let allowed = !tab.missing;
                let detail = current.as_ref().map_or(Detail::Empty, |row| {
                    let place = at.map(|at| (at + 1, order.len()));
                    Detail::Suggestion(Box::new(page(row, here, place, allowed)))
                });
                (canvas.draw(ui, detail), order, at)
            },
        );

        let mut rest = Vec::new();
        let mut followed = None;
        for action in actions {
            match (action, &current) {
                (TasksAction::Search, _) => self.front.find.toggle(),
                (TasksAction::Note, _) => self.checked = None,
                (TasksAction::Clear, _) => {
                    self.from = None;
                    *devices.chosen = None;
                    self.front.find.close();
                }
                (TasksAction::Back, _) => self.open = false,
                (TasksAction::Row(key), _) => {
                    let mut keys = order.iter();
                    self.selected = keys.find(|one| one.name() == key).cloned();
                    self.open = true;
                }
                (TasksAction::Step(on), Some(_)) => {
                    let next =
                        at.and_then(|at| order.get(if on { at + 1 } else { at.checked_sub(1)? }));
                    self.selected = next.cloned().or(self.selected.take());
                    self.unfold();
                }
                (TasksAction::Fold(key), _) => {
                    let filter = self.filter();
                    self.folds.turn(&key, filter);
                }
                (TasksAction::Press(index), Some(row)) => match index {
                    0 => self.add = Some(row.key.clone()),
                    1 => followed = Some(Followed::Source(row.source.clone())),
                    _ => {
                        self.dismiss(row.key.clone());
                        followed = Some(Followed::Dismissed(row.key.clone()));
                    }
                },
                (TasksAction::Filter | TasksAction::RowMenu(_), _) => {}
                (other, _) => rest.push(other),
            }
        }
        lend::part(
            self,
            |tab| &mut tab.front.shown,
            |tab, shown| shown.filter(|ui| tab.filters(ui, &mut devices)),
        );
        (rest, followed)
    }

    /// Takes it off the list. The host hears of it when Undo can't any more.
    fn dismiss(&mut self, key: IdeaKey) {
        self.leave(&key);
        if let Some((before, _)) = self.held.replace((key, Instant::now() + UNDO)) {
            self.drop = Some(before);
        }
    }

    /// Brings a dismissed one back.
    pub(super) fn undo(&mut self, key: IdeaKey) {
        if self.holds(&key) {
            self.held = None;
            self.selected = Some(key);
        }
    }

    /// Tells the host of what someone accepted, and of dismissals that nobody
    /// took back. Each one goes out once.
    pub(super) fn send(&mut self, ctx: &Context, client: &mut Client) {
        if let Some((key, until)) = self.held.take() {
            match until.checked_duration_since(Instant::now()) {
                Some(left) => {
                    ctx.request_repaint_after(left);
                    self.held = Some((key, until));
                }
                None => self.drop = Some(key),
            }
        }
        let drop = self.drop.take().map(|key| (key, false));
        let add = self.add.take().map(|key| (key, true));
        for (key, adds) in drop.into_iter().chain(add) {
            if self.decided(&key) {
                continue;
            }
            // The next one takes its place on the page.
            self.leave(&key);
            self.sent.push(Sent {
                errand: Errand::start(client, key.resolve(adds)),
                next: self.selected.clone(),
                key,
                adds,
            });
            ctx.request_repaint();
        }
    }

    /// What the host did with a decision: the new task of one that someone
    /// accepted, or why it did not count.
    pub(super) fn answered(&mut self, client: &Client) -> Option<Result<Option<Task>, String>> {
        let mut answers = self.sent.iter().enumerate();
        let (at, reply) = answers.find_map(|(at, sent)| Some((at, sent.errand.take(client)?)))?;
        let sent = self.sent.remove(at);
        self.checked = None;
        let problem = match reply {
            Ok(Reply::TaskSuggestionResolved { task }) if task.is_some() || !sent.adds => {
                self.rows.retain(|row| row.key != sent.key);
                return Some(Ok(task.filter(|_| sent.adds)));
            }
            Ok(Reply::Error(error)) => error,
            Ok(_) => "Suggestion changed. Check its source and try again.".into(),
            Err(_) if sent.adds => {
                "Togle did not confirm the new task. Check All before you add this again.".into()
            }
            Err(_) => "Togle did not confirm that this suggestion is dismissed.".into(),
        };
        // It is in the list again, and on the page if nobody went on.
        if sent.adds && self.selected == sent.next {
            self.selected = Some(sent.key);
        }
        Some(Err(problem))
    }

    fn leave(&mut self, key: &IdeaKey) {
        if self.selected.as_ref() == Some(key) || self.chosen() == Some(key) {
            let shown = self.shown();
            let place = shown.iter().position(|row| row.key == *key);
            self.selected = place.and_then(|place| {
                let after = shown.get(place + 1);
                let next = after.or_else(|| shown.get(place.checked_sub(1)?));
                next.map(|row| row.key.clone())
            });
            self.open = false;
        }
    }
}

/// The suggestions of the letters, then those of the meetings.
fn read(replies: Vec<io::Result<Reply>>) -> Result<Vec<Idea>, String> {
    let mut ideas = Vec::new();
    for reply in replies {
        match reply {
            Ok(Reply::LetterSuggestions(rows)) => ideas.extend(rows.into_iter().map(Idea::from)),
            Ok(Reply::TaskSuggestions(rows)) => ideas.extend(rows.into_iter().map(Idea::from)),
            Ok(Reply::Error(error)) => return Err(error),
            _ => return Err("Could not read suggested tasks.".into()),
        }
    }
    Ok(ideas)
}

/// The page of one suggestion.
fn page(row: &Idea, here: String, place: Option<(usize, usize)>, allowed: bool) -> Suggestion {
    let note = if allowed {
        "This adds a to-do to All. You decide when to start it."
    } else {
        "Update Togle to add or dismiss suggestions."
    };
    Suggestion {
        key: row.key.name(),
        device: (Symbol::Monitor, here),
        place,
        title: row.text.clone(),
        reason: row.reason.clone(),
        meeting: Some(Origin {
            symbol: row.source.symbol(),
            title: row.origin.clone(),
            account: row.account.clone(),
        }),
        allowed,
        note: note.into(),
    }
}

impl TaskPanel {
    /// The list of what letters and meetings left to do.
    pub(super) fn suggested(&mut self, ui: &mut Ui, around: Around<'_>) -> Asked {
        let mut asked = Asked::default();
        let devices = Devices {
            chosen: &mut self.device,
            here: &self.here,
            hosts: &self.hosts,
        };
        let (actions, followed) = self.suggestions.show(ui, around.geni, devices);
        match followed {
            Some(Followed::Source(Source::Letter(letter))) => {
                asked.leads = Some(Leads::Letter(letter));
            }
            Some(Followed::Source(Source::Meeting(meeting))) => {
                asked.leads = Some(Leads::Meeting(meeting));
            }
            Some(Followed::Dismissed(key)) => {
                let undo = Undo::Suggestion(key);
                self.message = Some(Message::new("Suggestion dismissed", Some(undo)));
            }
            None => {}
        }
        for action in actions {
            self.turn(action, &mut asked);
        }
        asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{made_up_host::Held, tasks::Find};
    use togle_session::{InboxUpdateRef, Service, TaskAccount};

    fn suggestion(id: u64, meeting: u64, text: &str) -> Idea {
        Idea::from(TaskSuggestion {
            id,
            meeting,
            meeting_title: format!("Meeting {meeting}"),
            text: text.into(),
            account: None,
        })
    }

    fn step(id: &str, text: &str) -> Idea {
        Idea::from(LetterSuggestion {
            id: id.into(),
            text: text.into(),
            letter: "Can we ship on Friday?".into(),
            sender: Some("Maya Chen".into()),
            due: Some("3 PM".into()),
            service: Service::Email,
            account: TaskAccount::Personal,
            thread: Some("t1".into()),
            update: InboxUpdateRef {
                job: 21,
                checked_at: 1,
                published_run: None,
                index: 0,
                version: 1,
            },
        })
    }

    fn panel() -> SuggestedPanel {
        let mut panel = SuggestedPanel::default();
        panel.take(vec![
            suggestion(1, 7, "Send the notes"),
            suggestion(2, 8, "Book the room"),
            suggestion(3, 7, "Check the notes"),
        ]);
        panel
    }

    fn id(key: &IdeaKey) -> u64 {
        match key {
            IdeaKey::Meeting(id) => *id,
            IdeaKey::Letter(_) => 0,
        }
    }

    fn ids(panel: &SuggestedPanel) -> Vec<u64> {
        panel.shown().iter().map(|row| id(&row.key)).collect()
    }

    fn chosen(panel: &SuggestedPanel) -> Option<u64> {
        panel.selected.as_ref().map(id)
    }

    /// A dismissed suggestion leaves the list at once, and Undo brings it
    /// back. The host hears of it only after that.
    #[test]
    fn a_dismissal_can_be_taken_back_until_the_next_one() {
        let (one, two) = (IdeaKey::Meeting(1), IdeaKey::Meeting(2));
        let mut panel = SuggestedPanel::default();
        panel.take(vec![suggestion(1, 7, "one"), suggestion(2, 7, "two")]);
        panel.dismiss(one.clone());
        assert_eq!(panel.chosen(), Some(&two));
        assert_eq!(panel.all_listed().len(), 1);
        panel.undo(one.clone());
        assert_eq!(panel.chosen(), Some(&one));
        assert_eq!(panel.all_listed().len(), 2);
        assert_eq!(panel.drop, None);
        // A second dismissal settles the first one, which Undo then leaves.
        panel.dismiss(one.clone());
        panel.dismiss(two.clone());
        assert_eq!(panel.drop, Some(one.clone()));
        panel.undo(one);
        assert!(panel.holds(&two));
    }

    /// Accepts it, as its button does.
    fn add(panel: &mut SuggestedPanel, client: &mut Client, id: u64) {
        panel.add = Some(IdeaKey::Meeting(id));
        panel.send(&Context::default(), client);
    }

    #[test]
    fn a_decided_suggestion_gives_its_place_to_the_next_one() {
        let host = Held::start(|_| None);
        let (mut client, _window) = host.client();
        let mut panel = panel();
        panel.selected = Some(IdeaKey::Meeting(2));
        panel.open = true;
        add(&mut panel, &mut client, 2);
        assert_eq!((chosen(&panel), ids(&panel)), (Some(3), vec![1, 3]));
        // A narrow window goes back to the list.
        assert!(!panel.reads());
        add(&mut panel, &mut client, 3);
        assert_eq!(chosen(&panel), Some(1));
        add(&mut panel, &mut client, 1);
        assert_eq!(panel.selected, None);
    }

    #[test]
    fn another_decision_keeps_the_open_suggestion() {
        let host = Held::start(|_| None);
        let (mut client, _window) = host.client();
        let mut panel = panel();
        panel.selected = Some(IdeaKey::Meeting(2));
        panel.open = true;
        add(&mut panel, &mut client, 1);
        assert_eq!(chosen(&panel), Some(2));
        assert!(panel.reads());
    }

    fn answers(panel: &mut SuggestedPanel, client: &Client, count: usize) -> Vec<String> {
        let mut answers = Vec::new();
        Held::until(|| {
            answers.extend(panel.answered(client));
            (answers.len() == count).then_some(())
        });
        let words = |answer: Result<Option<Task>, String>| match answer {
            Ok(Some(task)) => format!("new task {}", task.title),
            Ok(None) => "dismissed".to_owned(),
            Err(problem) => problem,
        };
        answers.into_iter().map(words).collect()
    }

    /// Each decision goes out once and hides its suggestion. A refused one is
    /// in the list again, also after a list from before the decision.
    #[test]
    fn a_decision_hides_its_suggestion_until_the_computer_refuses_it() {
        let host = Held::start(|action| match action {
            Action::ResolveTaskSuggestion { id: 2, .. } => {
                Some(Reply::Error("The meeting is gone".into()))
            }
            Action::ResolveTaskSuggestion { add, .. } => {
                let task = add.then(|| Task {
                    id: 9,
                    version: 1,
                    title: "Send the notes".into(),
                    notes: String::new(),
                    done: false,
                    updated_at: None,
                    sessions: Vec::new(),
                    links_version: None,
                    account: TaskAccount::default(),
                });
                Some(Reply::TaskSuggestionResolved { task })
            }
            _ => panic!("another request"),
        });
        let (mut client, _window) = host.client();
        let ctx = Context::default();
        let mut panel = panel();
        for id in [1, 2] {
            // Someone presses twice.
            add(&mut panel, &mut client, id);
            add(&mut panel, &mut client, id);
        }
        panel.drop = Some(IdeaKey::Meeting(3));
        panel.send(&ctx, &mut client);
        assert!(ids(&panel).is_empty());
        let rows = panel.rows.clone();
        panel.take(rows);
        assert!(ids(&panel).is_empty() && panel.waits());
        host.hold(false);
        let mut answers = answers(&mut panel, &client, 3);
        assert!(!panel.waits());
        answers.sort();
        assert_eq!(
            answers,
            [
                "The meeting is gone",
                "dismissed",
                "new task Send the notes"
            ]
        );
        assert_eq!(ids(&panel), [2]);
        assert_eq!(host.asked(), ["ResolveTaskSuggestion"; 3]);
    }

    #[test]
    fn a_decision_without_an_answer_is_unconfirmed_and_never_goes_out_again() {
        let host = Held::start(|_| None);
        let (mut client, _window) = host.client();
        let ctx = Context::default();
        let mut panel = panel();
        panel.selected = Some(IdeaKey::Meeting(1));
        add(&mut panel, &mut client, 1);
        assert_eq!(chosen(&panel), Some(2));
        host.hold(false);
        let answers = answers(&mut panel, &client, 1);
        assert_eq!(
            answers,
            ["Togle did not confirm the new task. Check All before you add this again."]
        );
        // It is on the page again.
        assert_eq!((chosen(&panel), ids(&panel)), (Some(1), vec![1, 2, 3]));
        panel.send(&ctx, &mut client);
        assert!(panel.sent.is_empty());
        assert_eq!(host.asked(), ["ResolveTaskSuggestion"]);
    }

    #[test]
    fn a_filter_ends_with_the_last_follow_up_of_its_meeting() {
        let mut panel = panel();
        panel.from = Some(Only::Meeting(7));
        assert_eq!(ids(&panel), [1, 3]);
        panel.front.find = Find::of(" CHECK ");
        assert_eq!(ids(&panel), [3]);
        panel.selected = Some(IdeaKey::Meeting(3));
        panel.take(vec![suggestion(2, 8, "Book the room")]);
        assert_eq!((panel.from, chosen(&panel)), (None, None));
    }

    #[test]
    fn the_first_one_shows_until_someone_chooses() {
        let mut panel = panel();
        let on_page = |panel: &SuggestedPanel| panel.chosen().map(id);
        assert_eq!(on_page(&panel), Some(1));
        // The list stays in a narrow window.
        assert!(!panel.reads());
        panel.selected = Some(IdeaKey::Meeting(3));
        assert_eq!(on_page(&panel), Some(3));
        panel.from = Some(Only::Meeting(8));
        assert_eq!(on_page(&panel), Some(2));
        panel.take(Vec::new());
        assert_eq!(on_page(&panel), None);
        let words = panel.list(None).none.map(|none| none.words);
        assert_eq!(words.as_deref(), Some("No suggestions to review"));
    }

    /// Letters and meetings have a part each, and a search finds either by
    /// what it is about, where it comes from and its account.
    #[test]
    fn letters_and_meetings_stand_in_their_own_parts() {
        let mut panel = panel();
        let mut rows = vec![step("a", "Decide on the date"), step("b", "Reply")];
        rows.extend(panel.rows.clone());
        panel.take(rows);
        let list = panel.list(None);
        let parts: Vec<_> = list.groups.iter().map(|g| (&*g.name, g.count)).collect();
        assert_eq!(parts, [("Inbox", 2), ("Meeting recap", 3)]);
        let page = page(&panel.rows[0], "Studio PC".into(), None, true);
        assert_eq!(
            page.reason,
            "This is the next step for “Can we ship on Friday?” from Maya Chen in Email. Due 3 PM."
        );
        let origin = page.meeting.unwrap();
        assert_eq!(
            (origin.title.as_str(), origin.account.as_str()),
            ("Can we ship on Friday?", "Personal")
        );
        for (words, found) in [("ship on", 2), ("personal", 2), ("recap", 3), ("reply", 1)] {
            panel.front.find = Find::of(words);
            assert_eq!(panel.shown().len(), found, "{words}");
        }
        panel.front.find = Find::of("");
        panel.from = Some(Only::Letters);
        assert_eq!(ids(&panel), [0, 0]);
    }
}
