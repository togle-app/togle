//! What someone changes about the tasks of this computer. The list shows it at
//! once and goes back with a note after a refusal. A change waits for the ones
//! before it, so every press goes out once and in its order. Whoever quits
//! before all of them are saved is asked first, because the program then waits
//! only a moment.
use super::{Message, TaskPanel, TaskTab, TaskTarget, Undo, dialogs::Question, wall_millis};
use crate::launcher::refresh::{Chain, Course};
use eframe::egui::Context;
use std::collections::{HashMap, VecDeque};
use togle_native_host::Client;
use togle_session::{Action, Reply, Task};

/// Each change that waits has a connection of its own.
const MOST: usize = 8;
const BUSY: &str = "Togle still saves your last changes to the tasks. Try again in a moment.";
const BEHIND: &str =
    "Togle did not save your change before this one. Check the task and try again.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SaveKind {
    Add,
    Edit,
    Toggle,
    Undo,
}

#[derive(Clone)]
pub(super) enum Command {
    Save(Task, SaveKind),
    Link(Task, u64, bool),
    Remove(Task),
    Clear(Vec<Task>),
}

impl Command {
    /// The tasks that it is about. A new one has no number yet.
    fn tasks(&self) -> &[Task] {
        match self {
            Self::Save(task, _) | Self::Link(task, ..) | Self::Remove(task) => {
                std::slice::from_ref(task)
            }
            Self::Clear(tasks) => tasks,
        }
    }

    fn touches(&self, id: u64) -> bool {
        id != 0 && self.tasks().iter().any(|task| task.id == id)
    }

    /// Whether it is about the task as the list shows it.
    fn fits(&self, task: &Task, shown: &Task) -> bool {
        match self {
            // The links have a version of their own.
            Self::Save(..) => task.version == shown.version,
            _ => Versions::from(task) == Versions::from(shown),
        }
    }

    fn saves(&self, what: SaveKind) -> bool {
        matches!(self, Self::Save(_, kind) if *kind == what)
    }

    fn removes(&self) -> bool {
        matches!(self, Self::Remove(_) | Self::Clear(_))
    }

    /// Changes one of its tasks, which has these versions now.
    fn action(&self, task: &Task, at: Versions, accounts: bool) -> Action {
        let Versions(version, links_version) = at;
        match self {
            Self::Save(..) => Action::SaveTask {
                id: (task.id != 0).then_some(task.id),
                version: (task.id != 0).then_some(version),
                title: task.title.clone(),
                notes: task.notes.clone(),
                done: task.done,
                account: accounts.then_some(task.account),
            },
            Self::Link(_, session, linked) => Action::LinkTaskSession {
                task: task.id,
                version,
                links_version,
                session: *session,
                linked: *linked,
            },
            Self::Remove(_) | Self::Clear(_) => Action::RemoveTask {
                id: task.id,
                version,
                links_version,
            },
        }
    }

    /// What someone reads when no answer came.
    fn unconfirmed(&self) -> &'static str {
        match self {
            Self::Save(_, SaveKind::Add) => {
                "Togle did not confirm the new task. Check the list before you try again."
            }
            Self::Save(..) | Self::Link(..) => {
                "Togle did not confirm this change. Check the task before you try again."
            }
            Self::Remove(_) | Self::Clear(_) => {
                "Togle did not confirm the removal. Check the list before you try again."
            }
        }
    }
}

/// The version of a task and the one of its links.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Versions(u64, Option<u64>);

impl From<&Task> for Versions {
    fn from(task: &Task) -> Self {
        Self(task.version, task.links_version)
    }
}

/// The versions that the changes so far made, by the number of the task.
/// Nothing stands for a change that did not count.
type Made = HashMap<u64, Option<Versions>>;

enum Refused {
    /// The computer said no.
    No(String),
    /// Nobody knows whether it counts.
    Unclear,
    /// The change before it did not count, so this one never went out.
    Behind,
}

#[derive(Default)]
struct End {
    /// The tasks as the computer has them now. A removed one is gone.
    now: Vec<(u64, Option<Task>)>,
    refused: Option<Refused>,
}

struct Sent {
    command: Command,
    /// When someone pressed it, in seconds.
    at: i64,
    course: Course<End>,
}

#[derive(Default)]
pub(super) struct Changes {
    /// What the computer has, without the changes that are on their way.
    pub(super) kept: Vec<Task>,
    sent: VecDeque<Sent>,
    chain: Chain<Made>,
    /// The New task dialog made a task since the last look.
    added: bool,
}

impl Changes {
    pub(super) fn waits(&self) -> bool {
        !self.sent.is_empty()
    }

    /// The new task is on its way.
    pub(super) fn adds(&self) -> bool {
        let mut sent = self.sent.iter();
        sent.any(|sent| sent.command.saves(SaveKind::Add))
    }

    /// The new words of this task are on their way.
    pub(super) fn edits(&self, id: u64) -> bool {
        let mut sent = self.sent.iter();
        sent.any(|sent| sent.command.saves(SaveKind::Edit) && sent.command.touches(id))
    }
}

impl TaskPanel {
    /// Sends what someone decided. The answer of a quick computer is there at
    /// once, and any other one comes with a later frame.
    pub(super) fn apply(&mut self, ctx: &Context, client: &mut Client, command: Command) {
        ctx.request_repaint();
        let again = match &command {
            Command::Save(_, SaveKind::Add) => self.changes.adds(),
            Command::Save(task, SaveKind::Edit) => self.changes.edits(task.id),
            _ => false,
        };
        if again {
            return;
        }
        self.error = None;
        if self.changes.sent.len() >= MOST {
            return self.refuse(&command, BUSY.into());
        }
        if !self.changes.waits() {
            self.changes.kept.clone_from(&self.tasks);
            self.changes.chain = Chain::default();
        }
        // Words from before the last change go out with their own version, so
        // the computer refuses them.
        let (sent, shown) = (&self.changes.sent, &self.tasks);
        let follows = |task: &&Task| {
            sent.iter().any(|sent| sent.command.touches(task.id))
                && shown
                    .iter()
                    .any(|now| now.id == task.id && command.fits(task, now))
        };
        let follows = command.tasks().iter().filter(follows);
        let follows: Vec<u64> = follows.map(|task| task.id).collect();
        let accounts = client.supports_task_accounts();
        let sends = command.clone();
        let course = self.changes.chain.start(client, move |host, made| {
            let mut made = made.unwrap_or_default();
            let end = carry_out(host, &sends, accounts, &follows, &mut made);
            (end, Some(made))
        });
        let at = (wall_millis() / 1000) as i64;
        foresee(&mut self.tasks, &command, at);
        self.pressed(&command);
        self.changes.sent.push_back(Sent {
            command,
            at,
            course,
        });
        self.settle_changes(ctx, client);
    }

    /// Something that someone changed is not saved yet.
    pub(crate) fn saving(&self) -> bool {
        self.changes.waits() || self.suggestions.waits()
    }

    /// Takes what the computer answered to the presses on every tab. `here`
    /// says that someone looks at the page.
    pub(crate) fn settle(&mut self, ctx: &Context, client: &mut Client, here: bool) {
        self.settle_changes(ctx, client);
        self.settle_suggestions(ctx, client, here);
    }

    /// The New task dialog over another page made a task, which the Tasks page
    /// shows. It says so once.
    pub(crate) fn take_added(&mut self) -> bool {
        std::mem::take(&mut self.changes.added)
    }

    fn settle_changes(&mut self, ctx: &Context, client: &Client) {
        while let Some(first) = self.changes.sent.front() {
            let Some(end) = first.course.take(client) else {
                break;
            };
            let Some(Sent { command, .. }) = self.changes.sent.pop_front() else {
                break;
            };
            let End { now, refused } = end.unwrap_or_else(|_| End {
                refused: Some(Refused::Unclear),
                ..End::default()
            });
            for (id, task) in &now {
                self.keep(*id, task.as_ref(), command.saves(SaveKind::Add));
            }
            self.show_kept();
            let ids: Vec<u64> = command.tasks().iter().map(|task| task.id).collect();
            for (id, _) in now.iter().filter(|(_, task)| task.is_none()) {
                self.forget(*id);
            }
            match refused {
                None => self.counted(command, now),
                Some(refused) => self.refused(command, refused),
            }
            for id in ids {
                self.set_right(id);
            }
            self.refreshed = None;
            ctx.request_repaint();
        }
    }

    /// The computer has this list. What is on its way stays on top.
    pub(super) fn have(&mut self, tasks: Vec<Task>) {
        if self.changes.waits() {
            self.changes.kept = tasks;
            self.show_kept();
        } else {
            self.tasks = tasks;
        }
    }

    /// The computer has this task now.
    pub(super) fn update(&mut self, task: Task) {
        if self.changes.waits() {
            put(&mut self.changes.kept, task);
            self.show_kept();
        } else {
            put(&mut self.tasks, task);
        }
    }

    /// The last list of the computer, without what is on its way.
    pub(super) fn known_tasks(&self) -> &[Task] {
        match self.changes.waits() {
            true => &self.changes.kept,
            false => &self.tasks,
        }
    }

    /// The list with every change that is on its way.
    pub(super) fn show_kept(&mut self) {
        if !self.changes.waits() {
            self.tasks = std::mem::take(&mut self.changes.kept);
            return;
        }
        self.tasks.clone_from(&self.changes.kept);
        for sent in &self.changes.sent {
            foresee(&mut self.tasks, &sent.command, sent.at);
        }
    }

    /// Takes one task of an answer. A newer list can have come before it.
    fn keep(&mut self, id: u64, now: Option<&Task>, new: bool) {
        let kept = &mut self.changes.kept;
        let Some(now) = now else {
            return kept.retain(|task| task.id != id);
        };
        match kept.iter_mut().find(|task| task.id == id) {
            Some(task) if Versions::from(now) >= Versions::from(&*task) => task.clone_from(now),
            None if new => kept.push(now.clone()),
            _ => {}
        }
    }

    /// What shows before the answer to a press.
    fn pressed(&mut self, command: &Command) {
        match command {
            Command::Save(_, SaveKind::Add) => {
                let (name, details) = (&self.adding.name, &self.adding.details);
                self.adding.sent = Some((name.clone(), details.clone()));
            }
            Command::Save(task, SaveKind::Toggle) => {
                let mut tasks = self.tasks.iter();
                let undo = tasks.find(|shown| shown.id == task.id).cloned();
                self.message = undo.map(|mut undo| {
                    undo.done = !undo.done;
                    Message::marked(task.done, Undo::Local(undo))
                });
            }
            Command::Save(_, SaveKind::Edit | SaveKind::Undo) => self.message = None,
            Command::Link(_, session, true) => self.selected_session = Some(*session),
            Command::Link(..) => {}
            Command::Remove(_) | Command::Clear(_) => {
                // A narrow window goes back to the list. The page of the task
                // is there again when the computer keeps it.
                if let Some(TaskTarget::Local(id)) = self.selected
                    && command.touches(id)
                {
                    self.review_on_narrow = false;
                }
            }
        }
    }

    fn counted(&mut self, command: Command, now: Vec<(u64, Option<Task>)>) {
        match command {
            Command::Save(_, SaveKind::Add) => {
                let shows = self.adding.shows;
                self.adding.close();
                if !shows {
                    self.message = Some(Message::new("Task added", None));
                } else if let Some((id, _)) = now.first() {
                    self.changes.added = true;
                    self.open(TaskTarget::Local(*id), None);
                }
            }
            Command::Save(sent, SaveKind::Edit) => {
                if self.draft.as_ref().is_some_and(|draft| draft.id == sent.id) {
                    self.draft = None;
                }
                let words = |task: &Task| task.title == sent.title && task.notes == sent.notes;
                if self.edits.get(&sent.id).is_some_and(words) {
                    self.edits.remove(&sent.id);
                }
            }
            Command::Save(_, SaveKind::Toggle) => {
                // The way back starts from what the list shows now.
                let undo = self.message.as_mut().and_then(|said| said.undo.as_mut());
                if let Some(Undo::Local(undo)) = undo
                    && now.first().is_some_and(|(id, _)| *id == undo.id)
                    && let Some(now) = self.tasks.iter().find(|task| task.id == undo.id)
                {
                    undo.version = now.version;
                }
            }
            Command::Remove(_) => self.message = Some(Message::new("Task removed", None)),
            Command::Save(..) | Command::Link(..) | Command::Clear(_) => {}
        }
    }

    fn refused(&mut self, command: Command, refused: Refused) {
        let behind = matches!(refused, Refused::Behind);
        let why = match refused {
            Refused::No(why) => why,
            Refused::Unclear => command.unconfirmed().to_owned(),
            Refused::Behind => BEHIND.to_owned(),
        };
        // The one that did not count says more than those behind it.
        if !behind || self.error.is_none() {
            self.refuse(&command, why);
        }
        match command {
            // Nothing happened that someone could take back.
            Command::Save(task, SaveKind::Toggle) => {
                let undo = self.message.as_ref().and_then(|said| said.undo.as_ref());
                if matches!(undo, Some(Undo::Local(undo)) if undo.id == task.id) {
                    self.message = None;
                }
            }
            // Someone closed the dialog. It has the words when it opens again.
            Command::Save(task, SaveKind::Edit)
                if self.draft.as_ref().is_none_or(|draft| draft.id != task.id) =>
            {
                self.edits.entry(task.id).or_insert(task);
            }
            _ => {}
        }
    }

    fn refuse(&mut self, command: &Command, why: String) {
        if !command.saves(SaveKind::Add) {
            self.error = Some(why);
            return;
        }
        // The dialog keeps the words of the new task.
        self.adding.sent = None;
        if !self.adding.shows {
            self.error = Some(why.clone());
        }
        self.adding.refused = Some((self.adding.name.clone(), why));
    }

    /// What someone holds of a task can be from a change that did not count.
    /// Its words stay, and the rest is again as the list has it.
    fn set_right(&mut self, id: u64) {
        let Some(now) = self.tasks.iter().find(|task| task.id == id).cloned() else {
            return;
        };
        let asks: &mut [Task] = match &mut self.asks {
            Some(Question::Remove(task)) => std::slice::from_mut(task),
            Some(Question::Clear(tasks)) => tasks,
            _ => &mut [],
        };
        let held = self.draft.iter_mut().chain(self.edits.values_mut());
        for held in held.chain(asks).filter(|held| held.id == id) {
            if Versions::from(&*held) > Versions::from(&now) {
                held.version = now.version;
                held.links_version = now.links_version;
                held.done = now.done;
                held.sessions.clone_from(&now.sessions);
            }
        }
    }

    /// The task is gone, with everything that someone prepared for it.
    fn forget(&mut self, id: u64) {
        self.assignments.remove(&id);
        self.instructions.remove(&id);
        self.edits.remove(&id);
        self.draft.take_if(|draft| draft.id == id);
        if self.selected == Some(TaskTarget::Local(id)) {
            self.select(None);
        }
    }

    /// What the computer did with the suggestions that someone decided on.
    pub(super) fn settle_suggestions(&mut self, ctx: &Context, client: &mut Client, here: bool) {
        self.suggestions.send(ctx, client);
        while let Some(end) = self.suggestions.answered(client) {
            ctx.request_repaint();
            match end {
                Ok(Some(task)) => {
                    let id = task.id;
                    self.update(task);
                    self.refreshed = None;
                    self.message = Some(Message::new("Added to All as a to-do", None));
                    // The new task opens in All, where someone decides when
                    // to start it. Whoever went elsewhere stays there.
                    if here && self.tab == TaskTab::Suggested {
                        self.tab = TaskTab::All;
                        self.select(Some(TaskTarget::Local(id)));
                    }
                }
                Ok(None) => {}
                Err(error) => self.error = Some(error),
            }
        }
    }
}

fn put(tasks: &mut Vec<Task>, updated: Task) {
    match tasks.iter_mut().find(|task| task.id == updated.id) {
        Some(task) => *task = updated,
        None => tasks.push(updated),
    }
}

/// `follows` names the tasks that a change before this one is about. Their
/// versions are the ones that it made.
fn carry_out(
    host: &mut Client,
    command: &Command,
    accounts: bool,
    follows: &[u64],
    made: &mut Made,
) -> End {
    let mut end = End::default();
    for task in command.tasks() {
        let at = match follows.contains(&task.id) {
            true => made.get(&task.id).copied().flatten(),
            false => Some(Versions::from(task)),
        };
        let result = match at {
            None => Err(Refused::Behind),
            Some(at) => match host.call(command.action(task, at, accounts)) {
                Ok(Reply::Task(now)) if !command.removes() => Ok(Some(now)),
                Ok(Reply::Ok) if command.removes() => Ok(None),
                Ok(Reply::Error(why)) => Err(Refused::No(why)),
                _ => Err(Refused::Unclear),
            },
        };
        match result {
            Ok(now) => {
                let id = now.as_ref().map_or(task.id, |now| now.id);
                made.insert(id, now.as_ref().map(Versions::from));
                end.now.push((id, now));
            }
            Err(refused) => {
                made.insert(task.id, None);
                end.refused = Some(refused);
                break;
            }
        }
    }
    end
}

/// Shows a change until its answer is there. The New task dialog rests
/// meanwhile, and its task comes with the answer.
fn foresee(tasks: &mut Vec<Task>, command: &Command, at: i64) {
    if command.removes() {
        return tasks.retain(|task| !command.touches(task.id));
    }
    let about = command.tasks().first().map(|task| task.id);
    let Some(row) = tasks.iter_mut().find(|task| Some(task.id) == about) else {
        return;
    };
    match command {
        Command::Save(task, _) => {
            if row.done != task.done {
                row.updated_at = Some(at);
            }
            row.title.clone_from(&task.title);
            row.notes.clone_from(&task.notes);
            row.done = task.done;
            row.account = task.account;
            row.version += 1;
        }
        Command::Link(_, session, linked) if row.sessions.contains(session) != *linked => {
            if *linked {
                row.sessions.push(*session);
            } else {
                row.sessions.retain(|id| id != session);
            }
            row.updated_at = Some(at);
            row.links_version = Some(row.links_version.unwrap_or_default() + 1);
        }
        Command::Link(..) | Command::Remove(_) | Command::Clear(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up_host::Held;
    use std::sync::Mutex;

    const ELSEWHERE: &str = "This task changed in another window";

    fn task(id: u64, title: &str) -> Task {
        Task {
            id,
            version: 1,
            title: title.into(),
            notes: String::new(),
            done: false,
            updated_at: None,
            sessions: Vec::new(),
            links_version: None,
            account: Default::default(),
        }
    }

    /// A computer that keeps tasks and takes only changes to their newest
    /// version.
    fn computer(tasks: Vec<Task>) -> Held {
        let kept = Mutex::new(tasks);
        Held::start(move |action| {
            let mut kept = kept.lock().unwrap();
            let elsewhere = || Some(Reply::Error(ELSEWHERE.into()));
            Some(match action {
                Action::SaveTask {
                    id: None,
                    title,
                    notes,
                    ..
                } => {
                    let new = Task {
                        notes,
                        ..task(kept.len() as u64 + 1, &title)
                    };
                    kept.push(new.clone());
                    Reply::Task(new)
                }
                Action::SaveTask {
                    id: Some(id),
                    version,
                    title,
                    notes,
                    done,
                    ..
                } => {
                    let row = kept.iter_mut().find(|row| row.id == id)?;
                    if Some(row.version) != version {
                        return elsewhere();
                    }
                    (row.title, row.notes, row.done) = (title, notes, done);
                    row.version += 1;
                    Reply::Task(row.clone())
                }
                Action::LinkTaskSession {
                    task,
                    version,
                    links_version,
                    session,
                    ..
                } => {
                    let row = kept.iter_mut().find(|row| row.id == task)?;
                    if (row.version, row.links_version) != (version, links_version) {
                        return elsewhere();
                    }
                    row.sessions.push(session);
                    row.links_version = Some(row.links_version.unwrap_or_default() + 1);
                    Reply::Task(row.clone())
                }
                Action::RemoveTask { id, version, .. } => {
                    let at = kept.iter().position(|row| row.id == id)?;
                    if kept[at].version != version {
                        return elsewhere();
                    }
                    kept.remove(at);
                    Reply::Ok
                }
                _ => panic!("another request"),
            })
        })
    }

    fn panel(tasks: Vec<Task>) -> TaskPanel {
        TaskPanel {
            tasks,
            ..TaskPanel::default()
        }
    }

    fn done(task: &Task, done: bool, kind: SaveKind) -> Command {
        let task = Task {
            done,
            ..task.clone()
        };
        Command::Save(task, kind)
    }

    fn settle(panel: &mut TaskPanel, client: &Client) {
        Held::until(|| {
            panel.settle_changes(&Context::default(), client);
            (!panel.saving()).then_some(())
        });
    }

    #[test]
    fn a_task_turns_at_once_and_each_press_goes_out_once_in_its_order() {
        let host = computer(vec![task(1, "One"), task(2, "Two")]);
        let (mut client, _window) = host.client();
        let ctx = Context::default();
        let mut panel = panel(vec![task(1, "One"), task(2, "Two")]);
        let press = done(&panel.tasks[0], true, SaveKind::Toggle);
        panel.apply(&ctx, &mut client, press);
        assert!(panel.tasks[0].done && panel.saving());
        let Some(Undo::Local(undo)) = panel.message.take().and_then(|said| said.undo) else {
            panic!("no way back");
        };
        assert!(!undo.done);
        panel.apply(&ctx, &mut client, Command::Save(undo, SaveKind::Undo));
        let link = Command::Link(panel.tasks[0].clone(), 8, true);
        panel.apply(&ctx, &mut client, link);
        assert!(!panel.tasks[0].done && panel.tasks[0].sessions == [8]);
        assert_eq!(panel.selected_session, Some(8));
        // A list from before all of them brings nothing back.
        panel.have(vec![task(1, "One"), task(2, "Two")]);
        assert_eq!(panel.tasks[0].sessions, [8]);
        host.hold(false);
        settle(&mut panel, &client);
        let row = &panel.tasks[0];
        assert_eq!(Versions::from(row), Versions(3, Some(1)));
        assert!(!row.done && row.sessions == [8] && panel.error.is_none());
        assert_eq!(host.asked(), ["SaveTask", "SaveTask", "LinkTaskSession"]);
    }

    #[test]
    fn a_refusal_brings_the_task_back_with_one_note() {
        let newer = Task {
            version: 5,
            ..task(1, "One")
        };
        let host = computer(vec![newer, task(2, "Two")]);
        let (mut client, _window) = host.client();
        let ctx = Context::default();
        let mut panel = panel(vec![task(1, "One"), task(2, "Two")]);
        for (at, now) in [(0, true), (0, false), (1, true)] {
            let press = done(&panel.tasks[at], now, SaveKind::Toggle);
            panel.apply(&ctx, &mut client, press);
        }
        // Someone opens the words of a task that did not really turn.
        panel.draft = Some(panel.tasks[0].clone());
        assert_eq!(panel.tasks[0].version, 3);
        host.hold(false);
        settle(&mut panel, &client);
        assert!(!panel.tasks[0].done && panel.tasks[1].done);
        assert_eq!(panel.error.as_deref(), Some(ELSEWHERE));
        assert_eq!(panel.draft.as_ref().map(|draft| draft.version), Some(1));
        // The way back of the other task stays.
        assert!(panel.message.is_some());
        // The second press was about a task that never was.
        assert_eq!(host.asked(), ["SaveTask"; 2]);
    }

    #[test]
    fn a_change_without_an_answer_is_unconfirmed_and_never_goes_out_again() {
        let host = Held::start(|_| None);
        let (mut client, _window) = host.client();
        let ctx = Context::default();
        let mut panel = panel(vec![task(1, "One")]);
        let press = done(&panel.tasks[0], true, SaveKind::Toggle);
        panel.refreshed = Some(std::time::Instant::now());
        panel.apply(&ctx, &mut client, press);
        assert!(panel.tasks[0].done);
        host.hold(false);
        settle(&mut panel, &client);
        assert!(!panel.tasks[0].done && panel.message.is_none());
        let note = "Togle did not confirm this change. Check the task before you try again.";
        assert_eq!(panel.error.as_deref(), Some(note));
        // The list is read again, because it can have counted.
        assert!(panel.refreshed.is_none());
        panel.settle_changes(&ctx, &client);
        assert_eq!(host.asked(), ["SaveTask"]);
    }

    #[test]
    fn a_new_task_stays_in_its_dialog_until_the_computer_has_it() {
        let host = computer(vec![task(1, "One")]);
        let (mut client, _window) = host.client();
        let ctx = Context::default();
        let mut panel = panel(vec![task(1, "One")]);
        panel.adding.open();
        panel.adding.name = "Two".into();
        for _ in 0..3 {
            let new = Command::Save(task(0, "Two"), SaveKind::Add);
            panel.apply(&ctx, &mut client, new);
            assert!(panel.adding.sent.is_some() && panel.adding.shows);
        }
        assert_eq!(panel.tasks.len(), 1);
        host.hold(false);
        settle(&mut panel, &client);
        assert_eq!(panel.selected, Some(TaskTarget::Local(2)));
        assert!(!panel.adding.unfinished() && !panel.adding.shows);
        assert!(panel.take_added() && !panel.take_added());
        assert_eq!(host.asked(), ["SaveTask"]);
    }

    #[test]
    fn a_new_task_without_an_answer_keeps_its_words() {
        let host = Held::start(|_| None);
        let (mut client, _window) = host.client();
        let ctx = Context::default();
        let mut panel = TaskPanel::default();
        panel.adding.open();
        panel.adding.name = "Two".into();
        let new = Command::Save(task(0, "Two"), SaveKind::Add);
        panel.apply(&ctx, &mut client, new);
        host.hold(false);
        settle(&mut panel, &client);
        assert!(panel.adding.sent.is_none() && panel.adding.shows);
        let (name, why) = panel.adding.refused.clone().unwrap();
        assert_eq!((name.as_str(), panel.adding.name.as_str()), ("Two", "Two"));
        assert!(why.starts_with("Togle did not confirm the new task."));
        assert_eq!(host.asked(), ["SaveTask"]);
    }

    #[test]
    fn new_words_stay_after_a_refusal_also_when_their_dialog_closed() {
        let newer = Task {
            version: 5,
            ..task(1, "One")
        };
        let host = computer(vec![newer]);
        let (mut client, _window) = host.client();
        let ctx = Context::default();
        let mut panel = panel(vec![task(1, "One")]);
        let words = Task {
            notes: "Keep these".into(),
            ..task(1, "First")
        };
        for closes in [false, true] {
            host.hold(true);
            panel.draft = Some(words.clone());
            for _ in 0..2 {
                let save = Command::Save(words.clone(), SaveKind::Edit);
                panel.apply(&ctx, &mut client, save);
            }
            // The row has the words, and they are still not saved.
            assert_eq!(panel.tasks[0].title, "First");
            assert!(panel.changes.edits(1) && panel.edit_changed(&words));
            if closes {
                panel.draft = None;
            }
            host.hold(false);
            settle(&mut panel, &client);
            assert_eq!(panel.tasks[0].title, "One");
            assert_eq!(panel.error.as_deref(), Some(ELSEWHERE));
            let kept = panel.draft.take().or_else(|| panel.edits.remove(&1));
            assert_eq!(kept.map(|task| task.notes), Some("Keep these".into()));
        }
        assert_eq!(host.asked(), ["SaveTask"; 2]);
    }

    #[test]
    fn a_removed_task_leaves_at_once_and_comes_back_after_a_refusal() {
        let newer = Task {
            version: 5,
            ..task(2, "Two")
        };
        let host = computer(vec![task(1, "One"), newer]);
        let (mut client, _window) = host.client();
        let ctx = Context::default();
        let mut panel = panel(vec![task(1, "One"), task(2, "Two")]);
        panel.select(Some(TaskTarget::Local(2)));
        panel.instructions.insert(2, "Start with the tests".into());
        let clear = Command::Clear(panel.tasks.clone());
        panel.apply(&ctx, &mut client, clear);
        assert!(panel.tasks.is_empty() && !panel.review_on_narrow);
        host.hold(false);
        settle(&mut panel, &client);
        // The first one is gone, and the other one keeps its page.
        assert_eq!(panel.tasks.len(), 1);
        assert_eq!(panel.selected, Some(TaskTarget::Local(2)));
        assert_eq!(panel.instructions[&2], "Start with the tests");
        assert_eq!(panel.error.as_deref(), Some(ELSEWHERE));
        assert_eq!(host.asked(), ["RemoveTask"; 2]);

        host.hold(true);
        panel.tasks[0].version = 5;
        let remove = Command::Remove(panel.tasks[0].clone());
        panel.apply(&ctx, &mut client, remove);
        // Nobody says yet that it is gone.
        assert!(panel.tasks.is_empty() && panel.message.is_none());
        host.hold(false);
        settle(&mut panel, &client);
        assert!(panel.selected.is_none() && panel.instructions.is_empty());
        assert!(panel.message.is_some() && panel.error.is_none());
    }
}
