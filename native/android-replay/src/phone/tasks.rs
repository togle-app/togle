use super::task_feeds::{Feeds, Report};
#[path = "task_rows.rs"]
mod rows;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
#[path = "task_board.rs"]
mod board;
#[path = "task_launch.rs"]
mod launch;
#[path = "task_links.rs"]
mod links;
#[path = "task_manage.rs"]
mod manage;
#[path = "task_new.rs"]
mod new;
#[path = "task_plans.rs"]
mod plans;
#[path = "task_send.rs"]
mod send;
#[path = "task_sentence.rs"]
pub(super) mod sentence;
#[path = "task_shared.rs"]
mod shared;
#[path = "task_transfer.rs"]
mod transfer;
pub(super) use board::{draw, plan_first, to_geni};
pub(super) use links::{LinkedTask, SessionAction, select_review, session_action};
pub(super) use new::Origin;
#[path = "task_filters.rs"]
mod filters;
use filters::DeviceFilter;
use shared::SharedReview;

use togle_native_terminal::{
    pages::{jobs::PlanKey, tasks::PlanPress},
    ui::{self as components, TaskHistory, schedule::paired},
};
use zeroize::Zeroizing;

const TITLE_LIMIT: usize = 240;
const SAVING: &str = "Saving the schedule…";
/// Why another page can't open the form of a new task.
pub(super) const EDITING: &str =
    "You have an edit in Tasks. Finish or cancel it before you add a task.";

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(super) struct SessionLink {
    pub host: String,
    pub session: String,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct PersonalTask {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expo_id: Option<String>,
    pub title: String,
    pub done: bool,
    pub link: Option<SessionLink>,
    /// The message that a suggestion came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The copy of it on a computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<TaskCopy>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(super) struct TaskCopy {
    pub host: String,
    /// What this phone calls the request, so that sending it again adds nothing.
    pub key: String,
    /// What went out under that name, until the computer said that it has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    words: Option<CopyWords>,
    /// The task there, once the computer said that it has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
}

/// What a computer gets of a private task.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
struct CopyWords {
    title: String,
    notes: String,
    account: togle_session::TaskAccount,
}

#[derive(Clone, Deserialize, Serialize)]
struct AccountTasks {
    scope: [String; 2],
    next_id: u64,
    items: Vec<PersonalTask>,
    #[serde(default)]
    reviewed: Vec<String>,
}

impl AccountTasks {
    fn add(&mut self, title: String, done: bool, link: Option<SessionLink>) -> bool {
        let Some(id) = self.next_id.checked_add(1) else {
            return false;
        };
        self.next_id = id;
        self.items.insert(
            0,
            PersonalTask {
                id,
                expo_id: None,
                title,
                done,
                link,
                source: None,
                copy: None,
            },
        );
        true
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct StoredTasks {
    accounts: Vec<AccountTasks>,
}

pub(super) struct PersonalTasks {
    scope: [String; 2],
    data: Option<StoredTasks>,
    // Never serialize a pending transfer or put its private key in egui state.
    transfer: Option<transfer::Transfer>,
    error: Option<&'static str>,
}

pub(super) enum Navigation {
    OpenSession(SessionLink),
    /// The message of a suggestion, on its computer. Without the access to
    /// it, the Inbox opens.
    Letter(String, Option<togle_session::InboxAccess>),
    Change(String, super::task_feeds::Edit),
    /// The next part of the runs of a schedule on that computer.
    EarlierRuns(String, u64),
    Refresh,
    Retry,
    /// The sessions of all computers.
    Sessions,
    Geni,
    /// Sends these words to Geni.
    Ask(String),
    /// The same with words that someone typed under Manage Tasks. They stay
    /// there until Geni has them.
    Question(String),
    Devices,
    /// The progress of the goal that runs a task.
    Goal(String),
    /// The page of the Geni session that has a task's agent.
    Lead(u64),
    /// Several of them have this agent, so someone chooses one.
    Leads(SessionLink),
    /// A press on the page of a background agent.
    Checks(PlanKey, PlanPress),
}

impl PersonalTasks {
    pub(super) fn new(service: String, user: String) -> Self {
        Self {
            scope: [service, user],
            data: None,
            transfer: None,
            error: None,
        }
    }

    pub(super) fn load(&mut self, stored: Option<&str>) {
        self.transfer = None;
        self.data = match stored {
            Some(json) => serde_json::from_str::<StoredTasks>(json)
                .ok()
                .filter(valid_store),
            None => Some(StoredTasks::default()),
        };
        self.error = self
            .data
            .is_none()
            .then_some("Could not read your tasks on this phone.");
    }

    pub(super) fn read_failed(&mut self) {
        self.transfer = None;
        self.data = None;
        self.error = Some("Could not read your tasks on this phone.");
    }

    pub(super) fn scope(&self) -> (&str, &str) {
        (&self.scope[0], &self.scope[1])
    }

    pub(super) fn save_error(&self) -> Option<&'static str> {
        self.error
    }

    pub(super) fn available(&self) -> bool {
        self.data.is_some()
    }

    pub(super) fn task(&self, id: u64) -> Option<&PersonalTask> {
        self.items().iter().find(|task| task.id == id)
    }

    /// Opens the import of tasks from another phone.
    fn start_import(&mut self) {
        self.transfer = Some(transfer::Transfer::default());
    }

    pub(super) fn items(&self) -> &[PersonalTask] {
        self.data
            .as_ref()
            .and_then(|data| data.accounts.iter().find(|list| list.scope == self.scope))
            .map_or(&[], |list| &list.items)
    }

    fn edit(
        &mut self,
        change: impl FnOnce(&mut AccountTasks) -> bool,
        save: impl FnOnce(&str) -> bool,
    ) -> bool {
        let Some(mut next) = self.data.clone() else {
            return false;
        };
        if !next.accounts.iter().any(|list| list.scope == self.scope) {
            next.accounts.push(AccountTasks {
                scope: self.scope.clone(),
                next_id: 0,
                items: Vec::new(),
                reviewed: Vec::new(),
            });
        }
        let Some(list) = next
            .accounts
            .iter_mut()
            .find(|list| list.scope == self.scope)
        else {
            return false;
        };
        if !change(list) {
            return false;
        }
        if !serde_json::to_string(&next)
            .map(Zeroizing::new)
            .is_ok_and(|json| save(&json))
        {
            self.error = Some("Could not save your tasks. Try again.");
            return false;
        }
        self.data = Some(next);
        self.error = None;
        true
    }

    fn set_done(&mut self, id: u64, done: bool, save: impl FnOnce(&str) -> bool) -> bool {
        self.edit(
            |list| {
                let item = list.items.iter_mut().find(|item| item.id == id);
                item.map(|item| item.done = done).is_some()
            },
            save,
        )
    }

    /// Names the copy before it goes out, so that a second try after a lost
    /// answer adds no second task there. A computer answers for a name with
    /// the words that it got first, so other words get a new one.
    fn start_copy(
        &mut self,
        id: u64,
        host: &str,
        key: String,
        words: CopyWords,
        save: impl FnOnce(&str) -> bool,
    ) -> Option<String> {
        let kept = self.task(id)?.copy.as_ref();
        let same = |copy: &&TaskCopy| {
            copy.host == host && copy.id.is_none() && copy.words.as_ref() == Some(&words)
        };
        if let Some(copy) = kept.filter(same) {
            return Some(copy.key.clone());
        }
        let copy = TaskCopy {
            host: host.into(),
            key: key.clone(),
            words: Some(words),
            id: None,
        };
        let saved = self.edit(
            |list| {
                let item = list.items.iter_mut().find(|item| item.id == id);
                item.map(|item| item.copy = Some(copy)).is_some()
            },
            save,
        );
        saved.then_some(key)
    }

    /// Whether a task of this phone went out as a copy under this name.
    fn copies(&self, key: &str) -> bool {
        let mut copies = self.items().iter().filter_map(|item| item.copy.as_ref());
        copies.any(|copy| copy.key == key)
    }

    /// The computer said which task the copy became.
    fn copied(&mut self, key: &str, task: u64, save: impl FnOnce(&str) -> bool) -> bool {
        self.edit(
            |list| {
                let mut items = list.items.iter_mut();
                let copy = items.find_map(|item| item.copy.as_mut().filter(|one| one.key == key));
                copy.map(|copy| (copy.id, copy.words) = (Some(task), None))
                    .is_some()
            },
            save,
        )
    }

    /// A launch can only complete the original, still unassigned entry.
    fn attach_master(
        &mut self,
        id: u64,
        expected: &str,
        link: SessionLink,
        save: impl FnOnce(&str) -> bool,
    ) -> bool {
        self.edit(
            |list| {
                if list
                    .items
                    .iter()
                    .any(|item| item.link.as_ref() == Some(&link))
                {
                    return false;
                }
                let Some(task) = list.items.iter_mut().find(|item| item.id == id) else {
                    return false;
                };
                if task.done || task.link.is_some() || task.title != expected {
                    return false;
                }
                task.link = Some(link);
                true
            },
            save,
        )
    }

    pub(super) fn link_session(
        &mut self,
        title: &str,
        link: SessionLink,
        save: impl FnOnce(&str) -> bool,
    ) -> bool {
        if self
            .items()
            .iter()
            .any(|task| task.link.as_ref() == Some(&link))
        {
            return true;
        }
        // Paired session titles may be longer than the editable local task field.
        let title: String = title.trim().chars().take(TITLE_LIMIT).collect();
        let title = if title.is_empty() {
            "Agent session"
        } else {
            &title
        };
        self.add_title(title, Some(link), save)
    }

    fn add_title(
        &mut self,
        title: &str,
        link: Option<SessionLink>,
        save: impl FnOnce(&str) -> bool,
    ) -> bool {
        let title = title.trim();
        if !valid_title(title) {
            return false;
        }
        self.edit(|list| list.add(title.to_owned(), false, link), save)
    }

    pub(super) fn needs_import(&self) -> bool {
        self.data
            .as_ref()
            .is_some_and(|data| !data.accounts.iter().any(|list| list.scope == self.scope))
    }

    pub(super) fn import_expo(&mut self, source: &str, save: impl FnOnce(&str) -> bool) {
        if !self.needs_import() {
            return;
        }
        let imported = serde_json::from_str::<Vec<ExpoTask>>(source)
            .ok()
            .and_then(expo_tasks);
        if let Some(items) = imported {
            if !self.edit(
                |list| {
                    list.next_id = items.len() as u64;
                    list.items = items;
                    true
                },
                save,
            ) {
                self.import_failed();
            }
        } else {
            self.import_failed();
        }
    }

    pub(super) fn import_failed(&mut self) {
        self.transfer = None;
        self.data = None;
        self.error = Some("Could not import tasks from the previous Togle app.");
    }
}

fn valid_title(title: &str) -> bool {
    !title.trim().is_empty() && title.chars().count() <= TITLE_LIMIT
}

fn valid_store(stored: &StoredTasks) -> bool {
    let mut scopes = BTreeSet::new();
    stored.accounts.iter().all(|list| {
        let mut ids = BTreeSet::new();
        scopes.insert(&list.scope)
            && list.items.iter().all(|task| {
                !task.title.trim().is_empty()
                    && task.id > 0
                    && task.id <= list.next_id
                    && ids.insert(task.id)
            })
    })
}

#[derive(Deserialize)]
struct ExpoTask {
    id: String,
    title: String,
    done: bool,
    session: Option<String>,
}

fn expo_tasks(items: Vec<ExpoTask>) -> Option<Vec<PersonalTask>> {
    let mut ids = BTreeSet::new();
    items
        .into_iter()
        .enumerate()
        .map(|(index, task)| {
            if !ids.insert(task.id.clone()) || task.title.trim().is_empty() {
                return None;
            }
            let link = match task.session {
                Some(key) => {
                    let (host, session) = key.strip_prefix("remote:")?.split_once(':')?;
                    if host.is_empty() || session.is_empty() {
                        return None;
                    }
                    Some(SessionLink {
                        host: host.into(),
                        session: session.into(),
                    })
                }
                None => None,
            };
            Some(PersonalTask {
                id: index as u64 + 1,
                expo_id: Some(task.id),
                title: task.title,
                done: task.done,
                link,
                source: None,
                copy: None,
            })
        })
        .collect()
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(super) enum Tab {
    #[default]
    All,
    Suggested,
    Scheduled,
}

/// A change of the schedules on its way to a computer. The words come back
/// when that computer does not confirm it, and only then the receipt shows.
#[derive(Clone)]
enum Sent {
    Box {
        words: String,
        receipt: String,
    },
    Form {
        form: Box<new::Form>,
        receipt: String,
    },
    /// This schedule goes, by its computer and its ID.
    Removal(String, u64),
}

/// What someone looks at on the Tasks screen.
#[derive(Clone, Default)]
pub(super) struct TaskList {
    tab: Tab,
    filter: DeviceFilter,
    history: TaskHistory<rows::Key>,
    shared: SharedReview,
    schedules: paired::Schedules,
    launcher: launch::Launch,
    searching: bool,
    query: String,
    /// The parts of the list that someone opened or closed.
    folded: BTreeSet<String>,
    selected: Option<u64>,
    suggestion: Option<String>,
    plan: Option<(String, u64)>,
    /// The background agent whose page is open.
    source: Option<PlanKey>,
    plan_review: Option<plans::Asked>,
    plan_details: bool,
    /// What someone writes in the box over the schedules.
    asked: String,
    /// Why those words made no schedule.
    refused: Option<String>,
    sent: Option<Sent>,
    /// A form that came back while someone wrote in another one.
    returned: Option<new::Form>,
    linked: Option<SessionLink>,
    /// The menu of the open task.
    more: bool,
    edit: Option<String>,
    confirm_remove: bool,
    confirm_clear: bool,
    new_task: Option<new::Form>,
    /// The box that copies a private task to a computer.
    send: Option<send::Form>,
    managing: bool,
    manage: manage::State,
    /// Words about what just happened, and since when they show.
    said: Option<(String, f64)>,
    /// Someone reads older messages of the open task.
    away: bool,
    /// The conversation moves to its end in the next frame.
    to_end: bool,
}

fn view_id(personal: Option<&PersonalTasks>) -> egui::Id {
    egui::Id::new(("phone-task-list", personal.map(PersonalTasks::scope)))
}

pub(super) fn scheduling(
    ctx: &egui::Context,
    personal: Option<&PersonalTasks>,
) -> impl Fn(&str, &str, bool, &str) -> bool {
    let view = ctx
        .data(|data| data.get_temp::<TaskList>(view_id(personal)))
        .filter(|v| v.tab == Tab::Scheduled && v.schedules.active());
    move |device, name, server, grant| {
        view.as_ref().is_some_and(|v| {
            v.filter.includes(Some(device)) && v.schedules.reviewing(device, name, server, grant)
        })
    }
}

pub(super) fn suggested(ctx: &egui::Context, personal: Option<&PersonalTasks>) -> bool {
    ctx.data(|data| data.get_temp::<TaskList>(view_id(personal)))
        .is_some_and(|view| view.tab == Tab::Suggested)
}

/// A task, a suggestion or a schedule is on the screen in place of the list.
pub(super) fn opened(ctx: &egui::Context, personal: Option<&PersonalTasks>) -> bool {
    ctx.data(|data| data.get_temp::<TaskList>(view_id(personal)))
        .is_some_and(|view| view.opened())
}

/// The background agent whose page is open.
pub(super) fn open_source(
    ctx: &egui::Context,
    personal: Option<&PersonalTasks>,
) -> Option<PlanKey> {
    TaskList::load(ctx, personal).source
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub(super) enum Review {
    Personal(u64),
    Shared(String, u64),
}

pub(super) fn current_review(
    ctx: &egui::Context,
    personal: Option<&PersonalTasks>,
) -> Option<Review> {
    let view = ctx.data(|data| data.get_temp::<TaskList>(view_id(personal)))?;
    view.review_key()
}

impl TaskList {
    fn review_key(&self) -> Option<Review> {
        self.selected.map(Review::Personal).or_else(|| {
            self.shared
                .selected
                .as_ref()
                .map(|(host, id)| Review::Shared(host.clone(), *id))
        })
    }

    fn editing(&self) -> bool {
        self.edit.is_some()
            || self.confirm_remove
            || self.confirm_clear
            || self.new_task.is_some()
            || self.send.is_some()
            || self.schedules.editing()
            || self.launcher.active()
            || self.shared.editor.editing()
    }

    /// Turns to another tab, as a press on it does.
    fn apply_tab(&mut self, tab: Tab) {
        self.close();
        self.filter = DeviceFilter::default();
        self.folded.clear();
        self.searching = false;
        self.query.clear();
        self.tab = tab;
    }
}

#[cfg(target_os = "android")]
pub(super) fn current_tab(ctx: &egui::Context, personal: Option<&PersonalTasks>) -> Tab {
    ctx.data(|data| data.get_temp::<TaskList>(view_id(personal)))
        .map(|view| view.tab)
        .unwrap_or_default()
}

#[cfg(target_os = "android")]
pub(super) fn restore_tab(
    ctx: &egui::Context,
    personal: Option<&PersonalTasks>,
    tab: Tab,
    review: Option<Review>,
    devices: &[(String, String)],
) {
    let mut view = TaskList {
        tab,
        ..Default::default()
    };
    if tab == Tab::All {
        match review {
            Some(Review::Personal(key))
                if personal.is_some_and(|list| list.task(key).is_some()) =>
            {
                view.selected = Some(key);
            }
            Some(Review::Shared(host, id)) if devices.iter().any(|(key, _)| key == &host) => {
                view.shared.selected = Some((host, id));
            }
            _ => {}
        }
    }
    ctx.data_mut(|data| data.insert_temp(view_id(personal), view));
}

/// Opens a task that another page names. An edit that someone began stays.
pub(super) fn open_review(ctx: &egui::Context, personal: Option<&PersonalTasks>, task: Review) {
    change(ctx, personal, |view| match task {
        Review::Personal(id) => view.selected = Some(id),
        Review::Shared(host, id) => view.shared.selected = Some((host, id)),
    });
}

/// Opens the form of a new task.
pub(super) fn write_task(ctx: &egui::Context, personal: Option<&PersonalTasks>) {
    change(ctx, personal, |view| {
        view.new_task = Some(Default::default())
    });
}

/// Shows what agents suggest.
pub(super) fn show_suggested(ctx: &egui::Context, personal: Option<&PersonalTasks>) {
    change(ctx, personal, |view| view.tab = Tab::Suggested);
}

/// Opens the checks of a background agent on Scheduled.
pub(super) fn show_source(ctx: &egui::Context, personal: Option<&PersonalTasks>, key: PlanKey) {
    change(ctx, personal, |view| {
        view.close();
        view.tab = Tab::Scheduled;
        view.source = Some(key);
    });
}

/// The same with a title to start from, and "Work" or "Personal" when the
/// words named one. False while someone edits something else in Tasks, which
/// stays.
pub(super) fn write_task_titled(
    ctx: &egui::Context,
    personal: Option<&PersonalTasks>,
    title: String,
    account: Option<&str>,
) -> bool {
    change(ctx, personal, |view| {
        view.new_task = Some(new::Form::named(title, account));
    })
}

/// Geni has these words from the box under Manage Tasks.
pub(super) fn asked(ctx: &egui::Context, personal: Option<&PersonalTasks>, words: &str) {
    let mut view = TaskList::load(ctx, personal);
    view.manage.taken(words);
    view.store(ctx, personal);
}

/// Opens the form of a new task that comes from a message. False while someone
/// edits something else in Tasks, which stays.
pub(super) fn write_task_from(
    ctx: &egui::Context,
    personal: Option<&PersonalTasks>,
    origin: Origin,
) -> bool {
    let mut view = TaskList::load(ctx, personal);
    if view.editing() {
        return false;
    }
    view.new_task = Some(new::Form::from_message(origin));
    view.store(ctx, personal);
    ctx.request_repaint();
    true
}

/// Whether the form of a task from a message is open.
pub(super) fn from_message(ctx: &egui::Context, personal: Option<&PersonalTasks>) -> bool {
    let view = TaskList::load(ctx, personal);
    view.new_task.is_some_and(|form| form.origin().is_some())
}

/// Closes the message to that form once its computer no longer shares it with
/// the same permission.
pub(super) fn check_message(
    ctx: &egui::Context,
    personal: Option<&PersonalTasks>,
    shares: impl Fn(&str, &togle_session::InboxAccess) -> bool,
) {
    let mut view = TaskList::load(ctx, personal);
    if view
        .new_task
        .as_mut()
        .is_some_and(|form| form.check(shares))
    {
        view.store(ctx, personal);
        ctx.request_repaint();
    }
}

/// Draws that form over the page of its message.
pub(super) fn show_from_message(
    ctx: &egui::Context,
    feeds: &Feeds,
    mut personal: Option<&mut PersonalTasks>,
    mut save: impl FnMut(&str) -> bool,
) -> Option<Navigation> {
    if !from_message(ctx, personal.as_deref()) {
        return None;
    }
    let mut view = TaskList::load(ctx, personal.as_deref());
    let navigation = new::show(&mut view, ctx, feeds, personal.as_deref_mut(), &mut save);
    view.store(ctx, personal.as_deref());
    navigation
}

/// Whether the open form sent the to-do with this key.
pub(super) fn sent_from_form(
    ctx: &egui::Context,
    personal: Option<&PersonalTasks>,
    key: &str,
) -> bool {
    let view = TaskList::load(ctx, personal);
    view.new_task.is_some_and(|form| form.sent(key))
}

fn change(
    ctx: &egui::Context,
    personal: Option<&PersonalTasks>,
    shows: impl FnOnce(&mut TaskList),
) -> bool {
    let changed = ctx.data_mut(|data| {
        let view = data.get_temp_mut_or_default::<TaskList>(view_id(personal));
        if view.editing() {
            return false;
        }
        view.tab = Tab::All;
        view.close();
        view.linked = None;
        view.managing = false;
        shows(view);
        true
    });
    ctx.request_repaint();
    changed
}

pub(super) fn open_shared_tab(
    ctx: &egui::Context,
    personal: Option<&PersonalTasks>,
    tab: Tab,
    host: &str,
    name: &str,
) -> bool {
    if has_input(ctx, personal) {
        return false;
    }
    let last = TaskList::load(ctx, personal);
    let view = TaskList {
        tab,
        filter: DeviceFilter::remote(host, name),
        asked: last.asked,
        sent: last.sent,
        returned: last.returned,
        ..Default::default()
    };
    ctx.data_mut(|data| data.insert_temp(view_id(personal), view));
    true
}

pub(super) fn schedule_task(
    ctx: &egui::Context,
    personal: Option<&PersonalTasks>,
    device: &str,
    name: &str,
    text: &str,
) {
    let id = view_id(personal);
    ctx.data_mut(|data| {
        if let Some(mut view) = data.get_temp::<TaskList>(id)
            && view.tab == Tab::Scheduled
            && !view.editing()
        {
            // A new draft has no owner yet. Geni stays on its chosen host
            // while the phone checks scheduling access directly with each member.
            view.filter = DeviceFilter::default();
            view.schedules
                .propose_from_geni(device, name, text.to_owned());
            data.insert_temp(id, view);
        }
    });
}

/// Opens the schedules of every computer.
pub(super) fn show_schedules(ctx: &egui::Context, personal: Option<&PersonalTasks>) {
    change(ctx, personal, |view| view.apply_tab(Tab::Scheduled));
}

pub(super) fn agent_started(
    ctx: &egui::Context,
    personal: Option<&mut PersonalTasks>,
    host: &str,
    receipt: &togle_session::task_launch::Receipt,
    save: impl FnOnce(&str) -> bool,
) -> Option<bool> {
    let id = view_id(personal.as_deref());
    let mut view = ctx.data(|data| data.get_temp::<TaskList>(id))?;
    let mut draft = String::new();
    let confirmed = view
        .launcher
        .received(host, receipt.task, &mut draft, |key, title| {
            personal.is_some_and(|tasks| {
                tasks.attach_master(
                    key,
                    title,
                    SessionLink {
                        host: host.into(),
                        session: receipt.master.clone(),
                    },
                    save,
                )
            })
        })?;
    ctx.data_mut(|data| data.insert_temp(id, view));
    Some(confirmed)
}

/// A computer added what this phone sent it. The page of that task opens.
/// Returns the words for the person.
pub(super) fn added(
    ctx: &egui::Context,
    personal: Option<&mut PersonalTasks>,
    (host, computer): (&str, &str),
    add: &togle_session::ProjectTaskAdd,
    result: togle_session::ProjectTaskAddResult,
    save: impl FnOnce(&str) -> bool,
) {
    use togle_session::ProjectTaskAddResult as Outcome;
    let id = view_id(personal.as_deref());
    let mut view = ctx.data_mut(|data| data.get_temp::<TaskList>(id).unwrap_or_default());
    let task = match result {
        Outcome::Added { id } => Some(id),
        Outcome::AlreadyAdded => None,
        _ => return,
    };
    let form = view.new_task.as_mut().filter(|form| form.sent(&add.key));
    let fresh = form.is_some();
    let message = form.as_ref().and_then(|form| form.origin());
    let message = message.map(|from| from.suggestion.clone());
    if let (Some(form), None) = (form, task) {
        form.is_taken();
        ctx.data_mut(|data| data.insert_temp(id, view));
        return;
    }
    // A suggestion leaves the list, and someone goes on with the next one.
    if add.source.is_some() && !fresh {
        if let Some(list) = personal {
            shared::settled(list, &add.key, save);
        }
        view.suggestion = None;
        match task {
            Some(_) => view.say(ctx, board::ADDED),
            None => view.say(ctx, &format!("It has a task on {computer} already")),
        }
        ctx.data_mut(|data| data.insert_temp(id, view));
        return;
    }
    let Some(task) = task else { return };
    if fresh {
        view.new_task = None;
    }
    let mut save = Some(save);
    let mut personal = personal;
    // Its message is no suggestion anymore.
    if let (Some(key), Some(list)) = (message, personal.as_deref_mut())
        && let Some(save) = save.take()
    {
        shared::settled(list, &key, save);
    }
    let copy = personal.filter(|list| list.copies(&add.key));
    let copied = copy.is_some();
    let kept = copy
        .zip(save)
        .is_none_or(|(list, save)| list.copied(&add.key, task, save));
    view.close();
    view.apply_tab(Tab::All);
    view.shared.selected = Some((host.into(), task));
    let words = match (copied, kept) {
        (false, _) => format!("Task added on {computer}"),
        (true, true) => format!("Copied to {computer}"),
        (true, false) => format!("Copied to {computer}. This phone could not save the link."),
    };
    view.say(ctx, &words);
    ctx.data_mut(|data| data.insert_temp(id, view));
}

pub(super) fn edit_schedule(
    ctx: &egui::Context,
    personal: Option<&PersonalTasks>,
    host: String,
    job: togle_session::schedules::Managed,
    task: togle_session::schedules::Create,
) -> Result<(), &'static str> {
    let id = view_id(personal);
    ctx.data_mut(|data| {
        let Some(mut view) = data.get_temp::<TaskList>(id) else {
            return Err("Reopen Scheduled to edit this job.");
        };
        if view.tab != Tab::Scheduled || !view.filter.includes(Some(&host)) {
            return Err("The selected computer changed. Choose the schedule again.");
        }
        if view.editing() {
            return Err("Finish the open task edit before changing this schedule.");
        }
        if !view.schedules.edit(host, job, task) {
            return Err("Close the open menu before editing this schedule.");
        }
        data.insert_temp(id, view);
        Ok(())
    })
}

/// The computer has the change of a schedule that went out last.
pub(super) fn schedule_saved(ctx: &egui::Context, personal: Option<&PersonalTasks>, host: &str) {
    let mut view = TaskList::load(ctx, personal);
    let sent = view.sent.take();
    let edited = view.schedules.saved(host);
    if sent.is_none() && !edited {
        return;
    }
    if let Some(sent) = sent {
        view.confirmed(ctx, sent);
    }
    if edited {
        view.filter = DeviceFilter::default();
        view.searching = false;
        view.query.clear();
    }
    view.store(ctx, personal);
    ctx.request_repaint();
}

/// Gives back what no computer confirmed, on whatever page someone is. The
/// next change must not count as the answer to it.
pub(super) fn give_back(ctx: &egui::Context, personal: Option<&PersonalTasks>, feeds: &Feeds) {
    let mut view = TaskList::load(ctx, personal);
    if feeds.saving() || view.sent.is_none() {
        return;
    }
    view.give_back(feeds);
    view.store(ctx, personal);
    ctx.request_repaint();
}

pub(super) fn has_input(ctx: &egui::Context, personal: Option<&PersonalTasks>) -> bool {
    personal.is_some_and(|tasks| tasks.transfer.is_some())
        || ctx
            .data(|data| data.get_temp::<TaskList>(view_id(personal)))
            .is_some_and(|view| view.editing() || view.linked.is_some())
}

/// Draws the screen for a list or a page without a conversation.
pub(super) fn show<'a>(
    ui: &mut egui::Ui,
    feeds: &Feeds,
    mut personal: Option<&mut PersonalTasks>,
    agent: impl Fn(&str, &str) -> Option<&'a togle_native_reach::DeviceTask>,
    mut save: impl FnMut(&str) -> bool,
) -> Option<Navigation> {
    let ctx = ui.ctx().clone();
    let mut view = TaskList::load(&ctx, personal.as_deref());
    view.settle(feeds, personal.as_deref());
    let navigation = if view.managing {
        manage::show(&mut view, ui, feeds, personal.as_deref(), &agent)
    } else {
        let mut query = view.query.clone();
        let mut asked = view.asked.clone();
        let mut list = view.list(&mut query, feeds, personal.as_deref(), &agent);
        if let Some(search) = &mut list.search {
            search.focused = ctx.memory(|memory| memory.has_focus(search.id));
        }
        if view.tab == Tab::Scheduled && feeds.members().next().is_some() {
            list.request = Some(togle_native_terminal::pages::tasks::Request {
                id: egui::Id::new("phone-task-request"),
                words: &mut asked,
                focused: false,
                problem: view.refused.clone(),
                waits: view.saves_schedule(feeds).then_some(SAVING),
            });
        }
        let open = view.opened();
        let detail = view.detail(feeds, personal.as_deref(), &agent);
        let actions = board::draw(ui, list, detail, open).actions;
        view.query = query;
        if view.asked != asked {
            view.asked = asked;
            view.refused = None;
        }
        let mut navigation = None;
        for action in actions {
            let list = personal.as_deref_mut();
            navigation = view
                .apply(&ctx, action, feeds, list, &agent, &mut save)
                .or(navigation);
            ctx.request_repaint();
        }
        navigation
    };
    let dialogs = view.dialogs(&ctx, feeds, personal.as_deref_mut(), &agent, &mut save);
    view.store(&ctx, personal.as_deref());
    dialogs.or(navigation)
}

fn title_matches(title: &str, query: &str) -> bool {
    query.is_empty() || title.to_lowercase().contains(query)
}

#[cfg(test)]
use togle_native_terminal::ui::schedule::paired::schedule_caption;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_caption_respects_paused_schedules_and_real_due_times() {
        assert_eq!(schedule_caption(false, Some(180), None, 60), "Paused");
        assert_eq!(schedule_caption(true, Some(86_400), None, 0), "In 1 day");
        assert_eq!(schedule_caption(true, Some(172_800), None, 0), "In 2 days");
        assert_eq!(schedule_caption(true, Some(180), None, 60), "In 2 min");
        assert_eq!(
            schedule_caption(true, Some(180), None, 179),
            "In less than a minute"
        );
        assert_eq!(schedule_caption(true, Some(180), None, 180), "Due now");
    }

    #[test]
    fn closes_the_done_group_and_switches_to_schedules_from_the_phone_controls() {
        let report = serde_json::from_value(serde_json::json!({
            "tasks": [{"id":1, "title": "Release completed", "done": true}],
            "scheduled": [{"title": "Review every Friday", "enabled": false, "next": 4102444800i64,
                "details": {
                    "target": {"id": 1, "version": 1, "grant": "b".repeat(32)},
                    "repeat": "weekly", "time": "09:00", "timezone": "UTC", "history": []
                }}]
        }))
        .expect("task and schedule report");
        let feeds = Feeds::fixture(report);
        let ctx = egui::Context::default();
        togle_native_terminal::theme::apply(&ctx);
        let draw = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(390.0, 690.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| show(ui, &feeds, None, |_, _| None, |_| false));
                },
            )
        };
        let position = |output: &egui::FullOutput, label: &str| {
            output.shapes.iter().find_map(|shape| {
                let egui::Shape::Text(text) = &shape.shape else {
                    return None;
                };
                (text.galley.text() == label).then(|| text.visual_bounding_rect().center())
            })
        };
        let click = |pos| {
            let pointer = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            draw(vec![egui::Event::PointerMoved(pos), pointer(true)]);
            draw(vec![pointer(false)]);
            draw(Vec::new())
        };

        let initial = draw(Vec::new());
        assert!(position(&initial, "Release completed").is_some());
        let closed = click(position(&initial, "DONE").expect("the title of the done group"));
        assert!(position(&closed, "Release completed").is_none());
        let revealed = click(position(&closed, "DONE").expect("the title of the done group"));
        assert!(position(&revealed, "Release completed").is_some());
        let scheduled = click(position(&revealed, "Scheduled").expect("scheduled tab"));
        assert!(position(&scheduled, "Review every Friday").is_some());
        assert!(position(&scheduled, "Release completed").is_none());
    }

    #[test]
    fn linked_reviews_keep_account_scope_completion_and_undo() {
        let ctx = egui::Context::default();
        let mut mine = PersonalTasks::new("dev".into(), "owner".into());
        mine.load(None);
        let mut feeds = Feeds::default();
        let link = SessionLink {
            host: "desktop".into(),
            session: "42".into(),
        };
        assert!(mine.link_session("Check the project", link.clone(), |_| true));
        let selected = mine.items()[0].id;
        let view = TaskList {
            selected: Some(selected),
            ..Default::default()
        };
        ctx.data_mut(|d| d.insert_temp(view_id(Some(&mine)), view));
        let current = |mine: &PersonalTasks, feeds: &Feeds| {
            LinkedTask::current(&ctx, feeds, Some(mine)).unwrap()
        };
        let review = current(&mine, &feeds);
        assert_eq!(review.link, link);
        assert!(!review.done && review.writable && !review.undo);
        review.toggle(&ctx, &mut feeds, Some(&mut mine), false, |_| false);
        assert!(!current(&mine, &feeds).done && !current(&mine, &feeds).undo);
        review.toggle(&ctx, &mut feeds, Some(&mut mine), false, |_| true);
        let completed = current(&mine, &feeds);
        assert!(completed.done && completed.undo);
        review.toggle(&ctx, &mut feeds, Some(&mut mine), false, |_| {
            panic!("stale completion")
        });
        completed.toggle(&ctx, &mut feeds, Some(&mut mine), true, |_| true);
        assert!(!current(&mine, &feeds).done && !current(&mine, &feeds).undo);
        let other = PersonalTasks::new("dev".into(), "other".into());
        assert!(LinkedTask::current(&ctx, &feeds, Some(&other)).is_none());
        review.leave(&ctx, Some(&mine));
        assert!(LinkedTask::current(&ctx, &feeds, Some(&mine)).is_none());
    }

    #[test]
    fn a_shared_review_requires_one_current_link_on_the_selected_host() {
        use togle_native_reach::ProjectTasks;
        use togle_session::PairedProjectTask;
        let ctx = egui::Context::default();
        let feeds = |agents| {
            Feeds::fixture(ProjectTasks {
                tasks: vec![PairedProjectTask {
                    id: 12,
                    title: "Latest run".into(),
                    agents,
                    done: false,
                    revision: None,
                }],
                scheduled: vec![],
                task_start: None,
                schedule_setup: None,
                plans: None,
                task_add: None,
            })
        };
        let select = |host: &str| {
            let mut view = TaskList::default();
            view.shared.selected = Some((host.into(), 12));
            ctx.data_mut(|d| d.insert_temp(view_id(None), view));
        };
        select("vps");
        let mut report = feeds(vec!["7".into()]);
        assert!(LinkedTask::current(&ctx, &report, None).is_none());
        select("desktop");
        let review = LinkedTask::current(&ctx, &report, None).unwrap();
        assert_eq!(review.link.session, "7");
        assert!(!review.writable);
        review.toggle(&ctx, &mut report, None, false, |_| {
            panic!("shared task must never use phone storage")
        });
        assert!(!report.saving());
        for keys in [vec![], vec!["7".into(), "8".into()]] {
            assert!(LinkedTask::current(&ctx, &feeds(keys), None).is_none());
        }
        report.reset();
        assert!(LinkedTask::current(&ctx, &report, None).is_none());
    }

    #[test]
    fn task_tab_follows_the_master_and_never_discards_an_edit() {
        let ctx = egui::Context::default();
        let id = view_id(None);
        let link = SessionLink {
            host: "desktop".into(),
            session: "session:4".into(),
        };
        let mut view = TaskList {
            query: "next task".into(),
            selected: Some(2),
            edit: Some("still typing".into()),
            ..Default::default()
        };
        ctx.data_mut(|d| d.insert_temp(id, view.clone()));
        let stored = || ctx.data(|d| d.get_temp::<TaskList>(id)).unwrap();
        select_review(&ctx, None, Some(link.clone()));
        select_review(&ctx, None, None);
        assert_eq!(current_review(&ctx, None), Some(Review::Personal(2)));
        assert_eq!(stored().edit.as_deref(), Some("still typing"));
        view.edit = None;
        view.selected = None;
        view.shared.selected = Some(("vps".into(), 4));
        view.more = true;
        view.managing = true;
        ctx.data_mut(|d| d.insert_temp(id, view));
        select_review(&ctx, None, Some(link.clone()));
        assert_eq!(stored().linked, Some(link));
        assert_eq!(current_review(&ctx, None), None);
        assert!(!stored().more && !stored().managing);
        select_review(&ctx, None, None);
        assert!(stored().linked.is_none());
        assert_eq!(stored().query, "next task");
    }

    #[test]
    fn session_actions_follow_the_master_on_the_right_device() {
        let ctx = egui::Context::default();
        let mut tasks = PersonalTasks::new("dev".into(), "owner".into());
        let mut row: togle_native_reach::DeviceTask = serde_json::from_value(serde_json::json!({
            "key":"session:8", "title":"Build", "agent":"Claude", "state":"ready",
            "folder":"project", "canRead":true, "remoteTerminal":true,
            "nativePanes":[{"id":"session:9","label":"Build"}]
        }))
        .unwrap();
        let action = |list: &PersonalTasks, host: &str, row: &togle_native_reach::DeviceTask| {
            session_action(&ctx, Some(list), host, row)
        };
        assert_eq!(action(&tasks, "desktop", &row), None);
        tasks.load(None);
        assert_eq!(action(&tasks, "desktop", &row), Some(SessionAction::Make));
        let link = SessionLink {
            host: "desktop".into(),
            session: row.key.clone(),
        };
        assert!(!tasks.link_session(&row.title, link.clone(), |_| false));
        assert_eq!(action(&tasks, "desktop", &row), Some(SessionAction::Make));
        assert!(tasks.link_session(&"👋".repeat(TITLE_LIMIT + 1), link.clone(), |_| true));
        assert_eq!(tasks.items()[0].title.chars().count(), TITLE_LIMIT);
        assert_eq!(tasks.items()[0].link.as_ref(), Some(&link));
        assert_eq!(action(&tasks, "desktop", &row), Some(SessionAction::Open));
        assert_eq!(action(&tasks, "vps", &row), Some(SessionAction::Make));
        row.linked_task = true;
        assert_eq!(action(&tasks, "vps", &row), Some(SessionAction::Open));
        row.agent = "terminal".into();
        assert_eq!(action(&tasks, "desktop", &row), None);
        row.agent = "Claude".into();
        row.linked_task = false;
        row.can_read = false;
        assert_eq!(action(&tasks, "vps", &row), None);
        row.can_read = true;
        let view = TaskList {
            edit: Some("draft".into()),
            ..Default::default()
        };
        ctx.data_mut(|d| d.insert_temp(view_id(Some(&tasks)), view));
        assert_eq!(action(&tasks, "desktop", &row), None);
        assert_eq!(action(&tasks, "vps", &row), None);
    }

    #[test]
    fn a_saved_task_keeps_one_master_across_reopen_without_silent_replacement() {
        let mut tasks = PersonalTasks::new("service".into(), "me".into());
        tasks.load(None);
        assert!(tasks.add_title("Release review", None, |_| true));
        assert!(tasks.add_title("QA", None, |_| true));
        let master = SessionLink {
            host: "home".into(),
            session: "15".into(),
        };
        assert!(!tasks.attach_master(3, "QA", master.clone(), |_| panic!()));
        assert!(!tasks.attach_master(1, "Changed", master.clone(), |_| panic!()));
        assert!(tasks.edit(
            |list| {
                list.items[0].done = true;
                true
            },
            |_| true
        ));
        assert!(!tasks.attach_master(2, "QA", master.clone(), |_| panic!()));
        assert!(!tasks.attach_master(1, "Release review", master.clone(), |_| false));
        assert!(tasks.items()[1].link.is_none());
        assert!(tasks.edit(
            |list| {
                list.items[0].done = false;
                true
            },
            |_| true
        ));
        let mut saved = String::new();
        assert!(
            tasks.attach_master(1, "Release review", master.clone(), |data| {
                saved = data.into();
                true
            })
        );
        tasks.load(Some(&saved));
        assert_eq!(tasks.items().len(), 2);
        assert_eq!(tasks.items()[1].title, "Release review");
        assert_eq!(tasks.items()[1].link.as_ref(), Some(&master));
        assert!(!tasks.attach_master(2, "QA", master, |_| panic!()));
        let other = SessionLink {
            host: "vps".into(),
            session: "15".into(),
        };
        assert!(!tasks.attach_master(1, "Release review", other, |_| panic!()));
        let mut switched = PersonalTasks::new("service".into(), "other".into());
        switched.load(Some(&saved));
        assert!(switched.items().is_empty());
    }
    #[test]
    fn preserves_phone_tasks_after_reopen_and_only_imports_each_account_once() {
        let file = tempfile::NamedTempFile::new().expect("disposable task record");
        let read = || std::fs::read_to_string(file.path()).expect("read local task record");
        let save = |text: &str| std::fs::write(file.path(), text).is_ok();
        let source = r#"[
            {"id":"one","title":"Review the release","done":false,"session":"remote:host-1:session:7"},
            {"id":"two","title":"Ship the release","done":true}
        ]"#;
        let mut tasks = PersonalTasks::new("beta/project".into(), "account-a".into());
        tasks.load(None);
        tasks.import_expo(source, save);
        assert_eq!(tasks.items().len(), 2);
        assert_eq!(tasks.items()[0].title, "Review the release");
        let link = SessionLink {
            host: "host-1".into(),
            session: "session:7".into(),
        };
        assert_eq!(tasks.items()[0].link.as_ref(), Some(&link));
        assert!(tasks.items()[1].done);
        assert!(tasks.link_session("Existing task", link, |_| panic!(
            "must not duplicate a link"
        )));

        let mut other_account = PersonalTasks::new("beta/project".into(), "account-b".into());
        other_account.load(Some(&read()));
        assert!(other_account.items().is_empty());
        assert!(other_account.add_title("Another account’s task", None, save));

        let mut reopened = PersonalTasks::new("beta/project".into(), "account-a".into());
        reopened.load(Some(&read()));
        reopened.import_expo(source, |_| panic!("must not import again"));
        assert!(!reopened.add_title("Unsaved task", None, |_| false));
        assert_eq!(reopened.items().len(), 2);
        assert!(reopened.items()[1].done);
    }

    #[test]
    fn adds_a_phone_task_in_the_ui_and_only_offers_live_session_links() {
        use std::cell::Cell;
        let ctx = egui::Context::default();
        togle_native_terminal::theme::apply(&ctx);
        ctx.enable_accesskit();
        let file = tempfile::NamedTempFile::new().expect("disposable task record");
        let save = |text: &str| std::fs::write(file.path(), text).is_ok();
        let mut local = PersonalTasks::new("fixture".into(), "account".into());
        local.load(None);
        let link = SessionLink {
            host: "fixture-host".into(),
            session: "fixture-session".into(),
        };
        assert!(local.link_session("Keep this conversation", link.clone(), save));
        let allowed = Cell::new(false);
        let agent=serde_json::from_value(serde_json::json!({"key":"fixture-session","agent":"Claude","title":"Agent","folder":"Example","state":"idle","canRead":true})).unwrap();
        let mut draw = |events| {
            let mut action = None;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(390.0, 740.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        action = show(
                            ui,
                            &Feeds::default(),
                            Some(&mut local),
                            |host, key| {
                                (host == link.host && key == link.session && allowed.get())
                                    .then_some(&agent)
                            },
                            save,
                        );
                    });
                },
            );
            (output, action)
        };
        fn text(frame: &egui::FullOutput, title: &str) -> Option<egui::Pos2> {
            frame.shapes.iter().find_map(|shape| {
                let egui::Shape::Text(rendered) = &shape.shape else {
                    return None;
                };
                (rendered.galley.text() == title).then(|| rendered.visual_bounding_rect().center())
            })
        }
        let click = |position,
                     draw: &mut dyn FnMut(
            Vec<egui::Event>,
        ) -> (egui::FullOutput, Option<Navigation>)| {
            let pointer = |pressed| egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            draw(vec![egui::Event::PointerMoved(position), pointer(true)]);
            draw(vec![pointer(false)])
        };

        let frame = draw(Vec::new()).0;
        click(text(&frame, "New task").expect("new task"), &mut draw);
        draw(Vec::new());
        draw(Vec::new());
        draw(vec![egui::Event::Text("Write launch notes".into())]);
        let frame = draw(Vec::new()).0;
        click(
            text(&frame, "Create task").expect("a task of this phone"),
            &mut draw,
        );
        let frame = draw(Vec::new()).0;
        assert!(text(&frame, "Write launch notes").is_some());
        click(
            text(&frame, "Keep this conversation").expect("session task"),
            &mut draw,
        );
        let frame = draw(Vec::new()).0;
        assert!(text(&frame, "Open agent").is_none());
        assert!(
            text(
                &frame,
                "This session is unavailable. Your task is still here."
            )
            .is_some()
        );
        allowed.set(true);
        let frame = draw(Vec::new()).0;
        assert!(
            matches!(click(text(&frame, "Open agent").expect("authorized session"), &mut draw).1,
            Some(Navigation::OpenSession(target)) if target == link)
        );
    }

    /// TSK-05: a running plan says when its task is done.
    #[test]
    fn a_task_of_a_running_plan_waits_for_the_plan() {
        use togle_native_terminal::pages::tasks::{Decision, Detail};
        let agent = |_: &str, _: &str| None;
        for (phase, free) in [("implement", false), ("ready", true)] {
            let step = |task: Option<u64>| {
                serde_json::json!({"provider": "codex", "profile": "p", "instruction": "Fix it.",
                    "task": task, "session": task})
            };
            let report = serde_json::json!({
                "tasks": [{"id": 1, "title": "Fix dates in exports", "done": false,
                    "revision": {"version": 1, "links": 1, "grant": "a".repeat(32), "can_rename": true}}],
                "scheduled": [],
                "plans": {"plans": [{
                    "id": "plan", "title": "Exports", "folder": "", "project": "storefront",
                    "implement": step(Some(1)), "review": step(None), "phase": phase,
                    "started": 1, "changed": 1
                }]}
            });
            let feeds = Feeds::fixture(serde_json::from_value(report).unwrap());
            let mut view = TaskList::default();
            view.shared.selected = Some(("desktop".into(), 1));
            let Detail::Task(page) = view.detail(&feeds, None, &agent) else {
                panic!("the page of the task")
            };
            assert_eq!(page.decision, Some((Decision::Done, free)), "{phase}");
            let warning = (!free).then_some(togle_session::plans::KEEPS);
            assert_eq!(page.warning.as_deref(), warning, "{phase}");
        }
    }

    /// JOB-07: a yes belongs to the schedule that someone saw.
    #[test]
    fn a_schedule_that_changed_is_not_removed_before_another_review() {
        use super::super::task_feeds::Edit;
        use togle_native_terminal::pages::tasks::{Detail, PlanPress, TasksAction};
        use togle_session::schedules::Management;

        let feeds = |title: &str, version: u64| {
            let target = serde_json::json!({"id": 4, "version": version, "grant": "a".repeat(32)});
            let report = serde_json::json!({
                "tasks": [],
                "scheduled": [{
                    "title": title, "enabled": true, "next": 4_000_000_000_i64, "state": null,
                    "details": {"target": &target, "repeat": "daily", "time": "09:00",
                        "timezone": "UTC", "history": []}
                }],
                "schedule_setup": {
                    "grant": "b".repeat(32), "folder": "Store", "timezone": "UTC",
                    "day": "2040-01-01", "time": "09:00", "reading": false, "workers": [],
                    "managed": [&target]
                }
            });
            Feeds::fixture(serde_json::from_value(report).unwrap())
        };
        let (before, after) = (feeds("Review builds", 1), feeds("Review releases", 2));
        let ctx = egui::Context::default();
        let mut view = TaskList {
            plan: Some(("desktop".into(), 4)),
            ..TaskList::default()
        };
        let agent = |_: &str, _: &str| None;
        let press = |view: &mut TaskList, feeds: &Feeds, press| {
            let action = TasksAction::Plan(press);
            view.apply(&ctx, action, feeds, None, &agent, &mut |_| true)
        };
        let stale = |view: &TaskList, feeds: &Feeds| {
            let Detail::Plan(page) = view.detail(feeds, None, &agent) else {
                panic!("the page of the schedule")
            };
            page.review.expect("the question").stale
        };
        assert!(press(&mut view, &before, PlanPress::Remove).is_none());
        assert_eq!(stale(&view, &before), None);
        assert!(press(&mut view, &after, PlanPress::Confirm).is_none());
        assert_eq!(
            stale(&view, &after).as_deref(),
            Some("The schedule changed. Review its latest status.")
        );
        press(&mut view, &after, PlanPress::Cancel);
        press(&mut view, &after, PlanPress::Remove);
        let Some(Navigation::Change(device, Edit::Manage(manage))) =
            press(&mut view, &after, PlanPress::Confirm)
        else {
            panic!("the reviewed schedule is removed")
        };
        assert_eq!((device.as_str(), manage.job.target.version), ("desktop", 2));
        assert!(matches!(manage.action, Management::Remove));

        // Nobody confirmed it, so its page stays and says why.
        let mut lost = feeds("Review releases", 2);
        lost.error = Some("Desktop did not answer.".into());
        view.settle(&lost, None);
        let Detail::Plan(page) = view.detail(&lost, None, &agent) else {
            panic!("the page of the schedule")
        };
        assert_eq!(page.warning.as_deref(), Some("Desktop did not answer."));
        assert!(view.sent.is_none() && view.said.is_none());
        press(&mut view, &after, PlanPress::Remove);
        assert!(press(&mut view, &after, PlanPress::Confirm).is_some());
        view.store(&ctx, None);
        schedule_saved(&ctx, None, "desktop");
        let view = TaskList::load(&ctx, None);
        assert!(view.plan.is_none() && view.sent.is_none());
        assert_eq!(view.said.expect("the news").0, "Schedule removed");
    }

    /// JOB-09, for a schedule of another computer.
    #[test]
    fn a_skipped_run_says_why_and_promises_no_report() {
        use togle_native_terminal::pages::tasks::Detail;
        let why = togle_session::schedules::below_reserve(20);
        let run = |at: i64, state: &str| serde_json::json!({"at": at, "state": state});
        let report = serde_json::json!({
            "tasks": [],
            "scheduled": [{
                "title": "Review builds", "enabled": true, "next": 4_000_000_000_i64,
                "state": "skipped",
                "details": {
                    "target": {"id": 4, "version": 1, "grant": "a".repeat(32)},
                    "repeat": "daily", "time": "09:00", "timezone": "UTC",
                    "history": [run(30, "skipped"), run(20, "skipped"), run(10, "finished")],
                    "reasons": [{"at": 30, "words": why}]
                }
            }]
        });
        let feeds = Feeds::fixture(serde_json::from_value(report).unwrap());
        let view = TaskList {
            plan: Some(("desktop".into(), 4)),
            ..TaskList::default()
        };
        let Detail::Plan(page) = view.detail(&feeds, None, &|_: &str, _: &str| None) else {
            panic!("the page of the schedule")
        };
        assert!(page.timing.contains("Oct 2 at 09:00"), "{}", page.timing);
        let computer = &page.device.1;
        assert_eq!(
            page.runs
                .iter()
                .map(|run| &*run.summary)
                .collect::<Vec<_>>(),
            [
                why,
                format!("The reason stays on {computer}."),
                format!("The report stays on {computer}."),
            ]
        );
    }

    #[test]
    fn the_box_over_the_schedules_saves_one_schedule() {
        use super::super::task_feeds::Edit;
        use togle_native_terminal::pages::tasks::TasksAction;

        let setup = serde_json::json!({
            "grant": "a".repeat(32), "folder": "Store", "timezone": "UTC",
            "day": "2040-01-01", "time": "09:00", "reading": false,
            "workers": [{"key": "b".repeat(64), "name": "Codex", "remaining": 80, "automatic": true}]
        });
        let report = serde_json::json!({"tasks": [], "scheduled": [], "schedule_setup": setup});
        let feeds = Feeds::fixture(serde_json::from_value(report).unwrap());
        let ctx = egui::Context::default();
        let mut view = TaskList::default();
        let agent = |_: &str, _: &str| None;
        let send = |view: &mut TaskList| {
            let action = TasksAction::Request(String::new());
            view.apply(&ctx, action, &feeds, None, &agent, &mut |_| true)
        };
        view.asked = "Review builds every weekday at 9 AM on Studio".into();
        assert!(send(&mut view).is_none());
        assert_eq!(
            view.refused.as_deref(),
            Some("I can’t find that computer. Check its name in Devices.")
        );
        assert!(!view.asked.is_empty());
        view.asked = "Review builds every weekday at 9 AM on Desktop".into();
        let Some(Navigation::Change(device, Edit::Create(create))) = send(&mut view) else {
            panic!("a new schedule")
        };
        assert_eq!(
            (device.as_str(), create.title.as_str()),
            ("desktop", "Review builds")
        );
        assert!(view.asked.is_empty() && view.refused.is_none());
    }

    /// JOB-03: a computer that saved nothing gives the words back.
    #[test]
    fn a_schedule_that_was_not_saved_gives_its_words_back() {
        use togle_native_terminal::pages::tasks::TasksAction;

        let setup = serde_json::json!({
            "grant": "a".repeat(32), "folder": "Store", "timezone": "UTC",
            "day": "2040-01-01", "time": "09:00", "reading": false,
            "workers": [{"key": "b".repeat(64), "name": "Codex", "remaining": 80, "automatic": true}]
        });
        let report = serde_json::json!({"tasks": [], "scheduled": [], "schedule_setup": setup});
        let fresh = || serde_json::from_value(report.clone()).unwrap();
        let mut feeds = Feeds::fixture(fresh());
        let ctx = egui::Context::default();
        let mut view = TaskList::default();
        let agent = |_: &str, _: &str| None;
        let words = "Review builds every weekday at 9 AM on Desktop";
        let send = |view: &mut TaskList, feeds: &mut Feeds| {
            let action = TasksAction::Request(String::new());
            let asked = view.apply(&ctx, action, feeds, None, &agent, &mut |_| true);
            let Some(Navigation::Change(device, change)) = asked else {
                return false;
            };
            feeds.queue(device, change);
            true
        };
        view.asked = words.into();
        assert!(send(&mut view, &mut feeds));
        view.settle(&feeds, None);
        assert!(view.asked.is_empty());
        // Nothing else goes out before this one has its answer.
        view.asked = "Check exports every day at 8 AM on Desktop".into();
        assert!(!send(&mut view, &mut feeds));
        assert!(view.asked.starts_with("Check exports"));
        view.asked.clear();

        let devices = [("desktop".to_owned(), "Desktop".to_owned())];
        let now = std::time::Instant::now();
        let every = std::time::Duration::from_secs(60);
        let goes_out = |feeds: &mut Feeds| {
            let next = feeds.next_for_review(&devices, None, now, every, |_, _, _, _| false);
            matches!(next, Some(super::super::Operation::TaskChange(..)))
        };
        assert!(goes_out(&mut feeds));
        assert!(feeds.failed("Desktop did not answer."));
        view.settle(&feeds, None);
        assert_eq!(view.asked, words);

        // The app lost the front before the answer. What someone wrote in the
        // meantime stays below the words.
        for out in [false, true] {
            view.asked = words.into();
            feeds.add_fixture("Desktop", false, fresh());
            assert!(send(&mut view, &mut feeds));
            if out {
                assert!(goes_out(&mut feeds));
            }
            view.asked = "Check exports".into();
            feeds.ask_again();
            view.settle(&feeds, None);
            assert_eq!(view.asked, format!("{words}\nCheck exports"));
            assert!(feeds.error.is_some() && view.said.is_none());
        }

        // Once it is saved, the words are gone for good. Only then the list
        // says when it runs.
        view.asked = words.into();
        feeds.add_fixture("Desktop", false, fresh());
        assert!(send(&mut view, &mut feeds));
        assert!(goes_out(&mut feeds));
        view.settle(&feeds, None);
        assert!(view.saves_schedule(&feeds) && view.said.is_none());
        assert!(feeds.saved("desktop"));
        view.store(&ctx, None);
        schedule_saved(&ctx, None, "desktop");
        let mut view = TaskList::load(&ctx, None);
        view.settle(&feeds, None);
        assert!(view.asked.is_empty() && view.sent.is_none());
        let (says, _) = view.said.expect("the receipt");
        assert!(says.ends_with("Desktop"), "{says}");
    }

    #[test]
    fn manage_tasks_opens_over_the_list_and_leaves_private_tasks_out() {
        let report = serde_json::from_value(serde_json::json!({
            "tasks": [{"id": 1, "title": "Fix dates in exports", "done": false}],
            "scheduled": []
        }))
        .expect("a shared task");
        let feeds = Feeds::fixture(report);
        let mut local = PersonalTasks::new("fixture".into(), "account".into());
        local.load(None);
        assert!(local.add_title("Call the landlord", None, |_| true));
        let ctx = egui::Context::default();
        togle_native_terminal::theme::apply(&ctx);
        let mut draw = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(390.0, 740.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show(ui, &feeds, Some(&mut local), |_, _| None, |_| true)
                    });
                },
            )
        };
        let texts = |frame: &egui::FullOutput| {
            let shapes = frame.shapes.iter();
            let texts = shapes.filter_map(|shape| {
                let egui::Shape::Text(text) = &shape.shape else {
                    return None;
                };
                let place = text.visual_bounding_rect().center();
                Some((text.galley.text().to_owned(), place))
            });
            texts.collect::<Vec<_>>()
        };
        let list = texts(&draw(Vec::new()));
        assert!(list.iter().any(|(words, _)| words == "Call the landlord"));
        let manage = list.iter().find(|(words, _)| words == "Manage Tasks");
        let pos = manage.expect("the way to Manage Tasks").1;
        let pointer = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(vec![egui::Event::PointerMoved(pos), pointer(true)]);
        draw(vec![pointer(false)]);
        draw(Vec::new());
        let panel = texts(&draw(Vec::new()));
        assert!(!panel.iter().any(|(words, _)| words.contains("landlord")));
        let id = view_id(Some(&PersonalTasks::new(
            "fixture".into(),
            "account".into(),
        )));
        assert!(
            ctx.data(|data| data.get_temp::<TaskList>(id))
                .unwrap()
                .managing
        );
    }
}
