use super::task_feeds::{Feeds, Report};
#[path = "task_rows.rs"]
mod rows;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
#[path = "task_form.rs"]
mod form;
#[path = "task_launch.rs"]
mod launch;
#[path = "task_links.rs"]
mod links;
#[path = "task_schedules.rs"]
mod scheduled;
#[path = "task_shared.rs"]
mod shared;
#[path = "task_transfer.rs"]
mod transfer;
pub(super) use links::{LinkedTask, SessionAction, link_label, select_review, session_action};
#[path = "task_filters.rs"]
mod filters;
use filters::DeviceFilter;
use shared::SharedReview;

use togle_native_terminal::{
    theme::palette,
    ui::{
        self as components, Answer, Answers, Density, TaskHistory,
        page::{ButtonStyle, Field, Words, button},
    },
};
use zeroize::Zeroizing;

const TITLE_LIMIT: usize = 240;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(super) struct SessionLink {
    pub host: String,
    pub session: String,
}

#[derive(Clone, Deserialize, Serialize)]
struct PersonalTask {
    id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expo_id: Option<String>,
    title: String,
    done: bool,
    link: Option<SessionLink>,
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
    Change(String, super::task_feeds::Edit),
    Refresh,
    Retry,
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

    pub(super) fn has_open_link(&self, host: &str, key: &str) -> bool {
        self.items().iter().any(|task| {
            !task.done
                && task
                    .link
                    .as_ref()
                    .is_some_and(|link| link.host == host && link.session == key)
        })
    }

    fn items(&self) -> &[PersonalTask] {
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
            })
        })
        .collect()
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Tab {
    #[default]
    All,
    Suggested,
    Scheduled,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Suggested => "Suggested",
            Self::Scheduled => "Scheduled",
        }
    }

    fn search_label(self) -> &'static str {
        match self {
            Self::All => "Search tasks",
            Self::Suggested => "Search suggestions",
            Self::Scheduled => "Search schedules",
        }
    }
}

#[derive(Clone)]
struct TaskList {
    tab: Tab,
    filter: DeviceFilter,
    history: TaskHistory<rows::Key>,
    shared: SharedReview,
    schedules: scheduled::Schedules,
    launcher: launch::Launch,
    searching: bool,
    query: String,
    folds: components::TaskFolds,
    draft: String,
    selected: Option<u64>,
    linked: Option<SessionLink>,
    review_menu: bool,
    edit: Option<String>,
    confirm_remove: bool,
    options: bool,
    focus_draft: bool,
    confirm_clear: bool,
}

impl Default for TaskList {
    fn default() -> Self {
        Self {
            tab: Tab::All,
            filter: DeviceFilter::default(),
            history: Default::default(),
            shared: SharedReview::default(),
            schedules: Default::default(),
            launcher: Default::default(),
            searching: false,
            query: String::new(),
            folds: Default::default(),
            draft: String::new(),
            selected: None,
            linked: None,
            review_menu: false,
            edit: None,
            confirm_remove: false,
            options: false,
            focus_draft: false,
            confirm_clear: false,
        }
    }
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

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
            || self.schedules.editing()
            || self.launcher.active()
            || self.shared.editor.editing()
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
                if personal.is_some_and(|list| list.items().iter().any(|task| task.id == key)) =>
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
    let view = TaskList {
        tab,
        filter: DeviceFilter::remote(host, name),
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

pub(super) fn agent_started(
    ctx: &egui::Context,
    personal: Option<&mut PersonalTasks>,
    host: &str,
    receipt: &togle_session::task_launch::Receipt,
    save: impl FnOnce(&str) -> bool,
) -> Option<bool> {
    let id = view_id(personal.as_deref());
    let mut view = ctx.data(|data| data.get_temp::<TaskList>(id))?;
    let confirmed = view
        .launcher
        .received(host, receipt.task, &mut view.draft, |key, title| {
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

pub(super) fn schedule_saved(ctx: &egui::Context, personal: Option<&PersonalTasks>, host: &str) {
    let id = view_id(personal);
    ctx.data_mut(|data| {
        if let Some(mut view) = data.get_temp::<TaskList>(id)
            && view.schedules.saved(host)
        {
            view.filter = DeviceFilter::default();
            view.searching = false;
            view.query.clear();
            data.insert_temp(id, view);
        }
    });
}

pub(super) fn has_input(ctx: &egui::Context, personal: Option<&PersonalTasks>) -> bool {
    personal.is_some_and(|tasks| tasks.transfer.is_some())
        || ctx
            .data(|data| data.get_temp::<TaskList>(view_id(personal)))
            .is_some_and(|view| !view.draft.is_empty() || view.editing() || view.linked.is_some())
}

pub(super) fn show<'a>(
    ui: &mut egui::Ui,
    feeds: &Feeds,
    mut personal: Option<&mut PersonalTasks>,
    agent: impl Fn(&str, &str) -> Option<&'a togle_native_reach::DeviceTask>,
    mut save: impl FnMut(&str) -> bool,
) -> Option<Navigation> {
    let id = view_id(personal.as_deref());
    let mut view = ui.data_mut(|data| data.get_temp::<TaskList>(id).unwrap_or_default());
    let previous = (view.selected, view.shared.selected.clone());
    let menu = view.review_menu;
    let mut navigation = ui
        .push_id(id, |ui| {
            view.show(ui, feeds, personal.as_deref_mut(), &agent, &mut save)
        })
        .inner;
    if view.linked.is_some() {
        view.review_linked(ui.ctx(), id, feeds, personal.as_deref());
    }
    // The page can switch to a linked conversation on the next frame.
    // Do not briefly paint an action sheet over the selected row.
    let selected_now = previous.0 != view.selected || previous.1 != view.shared.selected;
    if view.launcher.active() {
        let reports = feeds.reports();
        navigation = view
            .launcher
            .show(ui.ctx(), id, &view.filter.visible(&reports), feeds);
    } else if selected_now {
        // A row's options button asks for the menu itself.
        view.review_menu &= !menu;
        ui.ctx().request_discard("Select task review");
    } else if let Some(personal) = personal
        && let Some(open) = view.review(
            ui.ctx(),
            id,
            personal,
            |link| agent(&link.host, &link.session).is_some(),
            &mut save,
        )
    {
        navigation = Some(Navigation::OpenSession(open));
    }
    if !selected_now
        && !view.launcher.active()
        && let Some(action) = view.shared.review(ui.ctx(), id, feeds, |host, key| {
            agent(host, key).map(|row| row.title.as_str())
        })
    {
        navigation = Some(action);
    }
    if view.selected.is_none() && view.shared.selected.is_none() {
        view.review_menu = false;
    }
    ui.data_mut(|data| data.insert_temp(id, view));
    navigation
}

impl TaskList {
    fn show<'a>(
        &mut self,
        ui: &mut egui::Ui,
        feeds: &Feeds,
        mut personal: Option<&mut PersonalTasks>,
        agent: &impl Fn(&str, &str) -> Option<&'a togle_native_reach::DeviceTask>,
        save: &mut impl FnMut(&str) -> bool,
    ) -> Option<Navigation> {
        let mut navigation = None;
        let reports = feeds.reports();
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(9, 9))
            .show(ui, |ui| {
                super::onboarding::workspace_title(ui, "Tasks");
                ui.add_space(8.0);
                self.toolbar(ui);
                let rows = if self.tab == Tab::All {
                    rows::collect(
                        &reports,
                        personal.as_deref().map_or(&[], PersonalTasks::items),
                        agent,
                    )
                } else {
                    Vec::new()
                };
                if self.filter.show(ui, &reports, self.tab, feeds, &rows) {
                    navigation = Some(Navigation::Refresh);
                }
                if let Some(error) = &feeds.error {
                    ui.colored_label(palette(ui.visuals()).danger, error);
                }
                ui.add_space(8.0);
                if self.tab == Tab::All
                    && !self.searching
                    && self.filter.local()
                    && let Some(personal) = personal.as_deref_mut()
                {
                    if personal.data.is_some() {
                        self.composer(ui, personal, &mut *save);
                        ui.add_space(8.0);
                    } else if ui.button("Try again").clicked() {
                        navigation = Some(Navigation::Retry);
                    }
                    if let Some(error) = personal.error {
                        ui.colored_label(palette(ui.visuals()).danger, error);
                    }
                }
                egui::ScrollArea::vertical()
                    .id_salt(self.tab.label())
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let query = self.query.trim().to_lowercase();
                        let visible = self.filter.visible(&reports);
                        match self.tab {
                            Tab::Scheduled => {
                                if let Some(action) = scheduled::show(
                                    &mut self.schedules,
                                    ui,
                                    &visible,
                                    &query,
                                    self.filter.enabled,
                                    feeds,
                                ) {
                                    navigation = Some(action);
                                }
                            }
                            Tab::Suggested => {
                                shared::suggestions(ui, &visible, &query, personal, save)
                            }
                            Tab::All => match self.show_tasks(ui, rows, &query) {
                                Some(rows::Pressed::Check(id, done)) => {
                                    if let Some(personal) = personal {
                                        personal.set_done(id, done, save);
                                    }
                                }
                                Some(rows::Pressed::Agent(link)) => {
                                    navigation = Some(Navigation::OpenSession(link));
                                }
                                None => {}
                            },
                        }
                    });
            });
        navigation
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let mut focus_search = false;
        let input_id = ui.id().with("task-search");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let tabs = [
                (Tab::All, Tab::All.label()),
                (Tab::Suggested, Tab::Suggested.label()),
                (Tab::Scheduled, Tab::Scheduled.label()),
            ];
            if let Some(tab) = components::tabs(ui, Density::Touch, &tabs, self.tab) {
                self.filter = DeviceFilter::default();
                self.schedules.close_menu();
                self.folds = Default::default();
                self.tab = tab;
                self.searching = false;
                self.query.clear();
                ui.memory_mut(|memory| memory.surrender_focus(input_id));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if components::ToolbarIcon::search(
                    ui,
                    Density::Touch,
                    self.searching,
                    self.tab.search_label(),
                )
                .clicked()
                {
                    self.searching = !self.searching;
                    self.query.clear();
                    focus_search = self.searching;
                    if !self.searching {
                        ui.memory_mut(|memory| memory.surrender_focus(input_id));
                    }
                }
                // The current shared suggestion feed contains follow-ups only.
                if self.tab != Tab::Suggested
                    && components::ToolbarIcon::Filter
                        .show(ui, Density::Touch, self.filter.active(), "Filter tasks")
                        .clicked()
                {
                    ui.memory_mut(|memory| memory.surrender_focus(input_id));
                    self.filter.open = true;
                }
            });
        });
        if self.searching {
            let field = components::search_field(
                ui,
                Density::Touch,
                egui::TextEdit::singleline(&mut self.query)
                    .id(input_id)
                    .char_limit(256),
                self.tab.search_label(),
            );
            if focus_search {
                field.request_focus();
            }
        }
    }

    fn composer(
        &mut self,
        ui: &mut egui::Ui,
        personal: &mut PersonalTasks,
        save: &mut impl FnMut(&str) -> bool,
    ) {
        let input = ui.make_persistent_id("phone-add-task");
        let (options, sent) = components::task_composer(
            ui,
            Density::Touch,
            input,
            &mut self.draft,
            std::mem::take(&mut self.focus_draft),
            TITLE_LIMIT,
        );
        if options.clicked() {
            self.options = true;
        }
        if sent && valid_title(&self.draft) && personal.add_title(&self.draft, None, save) {
            self.draft.clear();
            self.folds.important_open = true;
            self.query.clear();
            self.searching = false;
        }
    }

    fn options_sheet(
        &mut self,
        ui: &mut egui::Ui,
        personal: &mut PersonalTasks,
        save: &mut impl FnMut(&str) -> bool,
    ) {
        let density = Density::Touch;
        if self.confirm_clear {
            Words::Heading.show(ui, density, "Clear local tasks?");
            let loss = "This removes all local tasks saved on this phone.";
            Words::Body.show(ui, density, loss);
            match Answers::new("Clear list", ButtonStyle::Danger).show(ui, density) {
                Some(Answer::Confirm) => {
                    let clear = |list: &mut AccountTasks| {
                        list.items.clear();
                        true
                    };
                    if personal.edit(clear, save) {
                        self.options = false;
                        self.confirm_clear = false;
                    }
                }
                Some(_) => self.confirm_clear = false,
                None => (),
            }
            return;
        }
        Words::Heading.show(ui, density, "Task options");
        let mut add = |label, style| button(ui, density, label, style, true).clicked();
        if !self.editing() && add("Start with an agent", ButtonStyle::Secondary) {
            self.options = false;
            self.launcher.open(&self.draft);
        }
        if add("Schedule a task", ButtonStyle::Secondary) {
            self.options = false;
            self.tab = Tab::Scheduled;
            self.filter = DeviceFilter::default();
            self.searching = false;
            self.query.clear();
            self.schedules.propose(None, self.draft.trim().to_owned());
        }
        if personal.available() && add("Import phone tasks", ButtonStyle::Secondary) {
            self.options = false;
            personal.transfer = Some(transfer::Transfer::default());
        }
        if !personal.items().is_empty() && add("Clear list", ButtonStyle::Link) {
            self.confirm_clear = true;
        }
        if add("Cancel", ButtonStyle::Link) {
            self.options = false;
        }
        ui.ctx().request_repaint();
    }

    fn review(
        &mut self,
        ctx: &egui::Context,
        id: egui::Id,
        personal: &mut PersonalTasks,
        can_open: impl Fn(&SessionLink) -> bool,
        save: &mut impl FnMut(&str) -> bool,
    ) -> Option<SessionLink> {
        if self.options {
            let id = id.with("phone-task-options");
            let sheet = components::dialog(ctx, id, Density::Touch, |ui| {
                self.options_sheet(ui, personal, save);
            });
            if sheet.should_close() {
                self.options = false;
                self.confirm_clear = false;
            }
            return None;
        }
        let selected = self.selected?;
        let Some(task) = personal
            .items()
            .iter()
            .find(|task| task.id == selected)
            .cloned()
        else {
            self.selected = None;
            return None;
        };
        let id = id.with(("phone-task-review", selected));
        let dialog = components::dialog(ctx, id, Density::Touch, |ui| {
            let density = Density::Touch;
            if let Some(error) = personal.error {
                Words::Problem.show(ui, density, error);
            }
            if let Some(title) = &mut self.edit {
                Words::Heading.show(ui, density, "Edit task");
                Field::line("Task title", "", TITLE_LIMIT).show(ui, density, title);
                let title = title.trim().to_owned();
                let answers = Answers::new("Save", ButtonStyle::Primary);
                match answers.enabled(valid_title(&title)).show(ui, density) {
                    Some(Answer::Confirm) => {
                        let rename = |list: &mut AccountTasks| {
                            let item = list.items.iter_mut().find(|item| item.id == selected);
                            item.map(|item| item.title = title).is_some()
                        };
                        if personal.edit(rename, &mut *save) {
                            self.selected = None;
                        }
                    }
                    Some(_) => self.edit = None,
                    None => (),
                }
                return None;
            }
            if self.confirm_remove {
                Words::Heading.show(ui, density, "Remove this task?");
                Words::Body.show(ui, density, &task.title);
                match Answers::new("Remove", ButtonStyle::Danger).show(ui, density) {
                    Some(Answer::Confirm) => {
                        let remove = |list: &mut AccountTasks| {
                            list.items.retain(|item| item.id != selected);
                            true
                        };
                        if personal.edit(remove, &mut *save) {
                            self.selected = None;
                        }
                    }
                    Some(_) => self.confirm_remove = false,
                    None => (),
                }
                return None;
            }
            Words::Heading.show(ui, density, &task.title);
            let mut add = |label, style| button(ui, density, label, style, true).clicked();
            let mut opened = None;
            if let Some(link) = &task.link {
                if can_open(link) {
                    if add("Open agent", ButtonStyle::Primary) {
                        opened = Some(link.clone());
                    }
                } else {
                    let gone = "This session is unavailable. Your task is still here.";
                    Words::Note.show(ui, density, gone);
                }
            }
            let mut add = |label, style| button(ui, density, label, style, true).clicked();
            let (label, style) = if task.done {
                ("Reopen task", ButtonStyle::Secondary)
            } else if task.link.is_some() {
                ("Mark as done", ButtonStyle::Secondary)
            } else {
                ("Mark as done", ButtonStyle::Primary)
            };
            if add(label, style) && personal.set_done(selected, !task.done, &mut *save) {
                self.selected = None;
            }
            let free = task.link.is_none() && !task.done && !self.editing();
            if free && add("Start with an agent", ButtonStyle::Secondary) {
                self.selected = None;
                self.launcher.open_personal(task.id, &task.title);
                ctx.request_repaint();
            }
            if add("Edit task", ButtonStyle::Secondary) {
                self.edit = Some(task.title.clone());
            }
            if add("Remove task", ButtonStyle::Danger) {
                self.confirm_remove = true;
            }
            if opened.is_some() || add("Cancel", ButtonStyle::Link) {
                self.selected = None;
            }
            opened
        });
        if dialog.should_close() {
            self.selected = None;
        }
        if self.selected.is_none() {
            self.edit = None;
            self.confirm_remove = false;
        }
        dialog.inner
    }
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
    fn opens_resolved_rows_and_switches_to_schedules_from_the_phone_controls() {
        let report = serde_json::from_value(serde_json::json!({
            "tasks": [{"id":1, "title": "Release completed", "done": true}],
            "scheduled": [{"title": "Review every Friday", "enabled": false}]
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
        assert!(position(&initial, "Release completed").is_none());
        let revealed = click(position(&initial, "Resolved").expect("resolved button"));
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
        review.leave(&ctx, Some(&mine), false);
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
            draft: "next task".into(),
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
        view.review_menu = true;
        ctx.data_mut(|d| d.insert_temp(id, view));
        select_review(&ctx, None, Some(link.clone()));
        assert_eq!(stored().linked, Some(link));
        assert_eq!(current_review(&ctx, None), None);
        assert!(!stored().review_menu);
        select_review(&ctx, None, None);
        assert!(stored().linked.is_none());
        assert_eq!(stored().draft, "next task");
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
            {"id":"one","title":"Review Expo release","done":false,"session":"remote:host-1:session:7"},
            {"id":"two","title":"Ship Expo release","done":true}
        ]"#;
        let mut tasks = PersonalTasks::new("beta/project".into(), "account-a".into());
        tasks.load(None);
        tasks.import_expo(source, save);
        assert_eq!(tasks.items().len(), 2);
        assert_eq!(tasks.items()[0].title, "Review Expo release");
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
        click(
            text(&frame, "Add a task").expect("phone composer"),
            &mut draw,
        );
        draw(vec![
            egui::Event::Text("Write launch notes".into()),
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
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
}
