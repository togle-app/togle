use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};
use togle_native_reach::ProjectTasks;
use togle_native_terminal::theme::palette;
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
    title: String,
    done: bool,
    link: Option<SessionLink>,
}

#[derive(Clone, Deserialize, Serialize)]
struct AccountTasks {
    scope: [String; 2],
    next_id: u64,
    items: Vec<PersonalTask>,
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
    error: Option<&'static str>,
}

pub(super) enum Navigation {
    OpenSession(SessionLink),
    Retry,
}

impl PersonalTasks {
    pub(super) fn new(service: String, user: String) -> Self {
        Self {
            scope: [service, user],
            data: None,
            error: None,
        }
    }

    pub(super) fn load(&mut self, stored: Option<&str>) {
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
        self.data = None;
        self.error = Some("Could not read your tasks on this phone.");
    }

    pub(super) fn scope(&self) -> (&str, &str) {
        (&self.scope[0], &self.scope[1])
    }

    pub(super) fn available(&self) -> bool {
        self.data.is_some()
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
            if !ids.insert(task.id) || task.title.trim().is_empty() {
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
                title: task.title,
                done: task.done,
                link,
            })
        })
        .collect()
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    All,
    Scheduled,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Scheduled => "Scheduled",
        }
    }

    fn search_label(self) -> &'static str {
        match self {
            Self::All => "Search tasks",
            Self::Scheduled => "Search schedules",
        }
    }
}

#[derive(Clone)]
struct TaskList {
    tab: Tab,
    searching: bool,
    query: String,
    important_open: bool,
    resolved_open: bool,
    draft: String,
    selected: Option<u64>,
    edit: Option<String>,
    confirm_remove: bool,
}

impl Default for TaskList {
    fn default() -> Self {
        Self {
            tab: Tab::All,
            searching: false,
            query: String::new(),
            important_open: true,
            resolved_open: false,
            draft: String::new(),
            selected: None,
            edit: None,
            confirm_remove: false,
        }
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    report: Option<&ProjectTasks>,
    mut personal: Option<&mut PersonalTasks>,
    can_open: impl Fn(&SessionLink) -> bool,
    mut save: impl FnMut(&str) -> bool,
) -> Option<Navigation> {
    let id = ui.make_persistent_id((
        "phone-task-list",
        personal.as_deref().map(PersonalTasks::scope),
    ));
    let mut view = ui.data_mut(|data| data.get_temp::<TaskList>(id).unwrap_or_default());
    let mut navigation = ui
        .push_id(id, |ui| {
            view.show(ui, report, personal.as_deref_mut(), &mut save)
        })
        .inner;
    if let Some(personal) = personal
        && let Some(open) = view.review(ui.ctx(), id, personal, can_open, &mut save)
    {
        navigation = Some(Navigation::OpenSession(open));
    }
    ui.data_mut(|data| data.insert_temp(id, view));
    navigation
}

impl TaskList {
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        report: Option<&ProjectTasks>,
        mut personal: Option<&mut PersonalTasks>,
        save: &mut impl FnMut(&str) -> bool,
    ) -> Option<Navigation> {
        let mut navigation = None;
        if report.is_none() && self.tab == Tab::Scheduled {
            self.tab = Tab::All;
            self.query.clear();
        }
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(9, 9))
            .show(ui, |ui| {
                super::onboarding::workspace_title(ui, "Tasks");
                ui.add_space(8.0);
                self.toolbar(ui, report.is_some());
                ui.add_space(8.0);
                if self.tab == Tab::All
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
                        match (self.tab, report) {
                            (Tab::Scheduled, Some(report)) => show_schedules(ui, report, &query),
                            _ => self.show_tasks(
                                ui,
                                report,
                                personal.as_deref().map_or(&[], PersonalTasks::items),
                                &query,
                            ),
                        }
                    });
            });
        navigation
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, has_schedules: bool) {
        let mut focus_search = false;
        let input_id = ui.id().with("task-search");
        ui.horizontal(|ui| {
            for tab in [Tab::All, Tab::Scheduled] {
                if tab == Tab::Scheduled && !has_schedules {
                    continue;
                }
                if tab_button(ui, tab, self.tab == tab).clicked() && self.tab != tab {
                    self.tab = tab;
                    self.searching = false;
                    self.query.clear();
                    ui.memory_mut(|memory| memory.surrender_focus(input_id));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if search_button(ui, self.searching, self.tab.search_label()).clicked() {
                    self.searching = !self.searching;
                    self.query.clear();
                    focus_search = self.searching;
                    if !self.searching {
                        ui.memory_mut(|memory| memory.surrender_focus(input_id));
                    }
                }
            });
        });
        if self.searching {
            let field = ui.add_sized(
                [ui.available_width(), 42.0],
                egui::TextEdit::singleline(&mut self.query)
                    .id(input_id)
                    .char_limit(256)
                    .hint_text(self.tab.search_label()),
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
        let colors = palette(ui.visuals());
        let input = ui.make_persistent_id("phone-add-task");
        let border = if ui.memory(|memory| memory.has_focus(input)) {
            colors.accent
        } else {
            colors.line
        };
        let mut add = false;
        egui::Frame::new()
            .fill(colors.surface)
            .corner_radius(10)
            .stroke(egui::Stroke::new(1.0_f32, border))
            .inner_margin(egui::Margin::symmetric(3, 1))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let plus = composer_button(ui, "Add a task", false, true);
                    let width = (ui.available_width() - 48.0).max(36.0);
                    let editor = ui.add_sized(
                        [width, 42.0],
                        egui::TextEdit::singleline(&mut self.draft)
                            .id(input)
                            .frame(false)
                            .char_limit(TITLE_LIMIT)
                            .hint_text("Add a task"),
                    );
                    ui.ctx()
                        .accesskit_node_builder(editor.id, |node| node.set_label("Add a task"));
                    if plus.clicked() {
                        editor.request_focus();
                    }
                    let enabled = valid_title(&self.draft);
                    let send = composer_button(ui, "Add", true, enabled);
                    add = send.clicked()
                        || (enabled
                            && editor.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter)));
                });
            });
        if add && personal.add_title(&self.draft, None, save) {
            self.draft.clear();
            self.important_open = true;
            self.query.clear();
            self.searching = false;
        }
    }

    fn review(
        &mut self,
        ctx: &egui::Context,
        id: egui::Id,
        personal: &mut PersonalTasks,
        can_open: impl Fn(&SessionLink) -> bool,
        save: &mut impl FnMut(&str) -> bool,
    ) -> Option<SessionLink> {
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
        let dialog = egui::Modal::new(id)
            .area(
                egui::Modal::default_area(id)
                    .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -24.0)),
            )
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 40.0).clamp(210.0, 450.0));
                ui.heading(if self.edit.is_some() {
                    "Edit task"
                } else {
                    &task.title
                });
                if let Some(error) = personal.error {
                    ui.colored_label(palette(ui.visuals()).danger, error);
                }
                if let Some(title) = &mut self.edit {
                    let response = ui.add_sized(
                        [ui.available_width(), 44.0],
                        egui::TextEdit::singleline(title).char_limit(TITLE_LIMIT),
                    );
                    ui.ctx()
                        .accesskit_node_builder(response.id, |node| node.set_label("Task title"));
                    let enabled = valid_title(title.trim());
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Button::new("Save")
                                .min_size(egui::vec2(ui.available_width(), 44.0)),
                        )
                        .clicked()
                        && personal.edit(
                            |list| {
                                let Some(item) =
                                    list.items.iter_mut().find(|item| item.id == selected)
                                else {
                                    return false;
                                };
                                item.title = title.trim().to_owned();
                                true
                            },
                            &mut *save,
                        )
                    {
                        self.selected = None;
                    }
                    if sheet_button(ui, "Cancel") {
                        self.edit = None;
                    }
                } else if self.confirm_remove {
                    ui.label("Remove this task from this phone?");
                    if sheet_button(ui, "Remove task")
                        && personal.edit(
                            |list| {
                                list.items.retain(|item| item.id != selected);
                                true
                            },
                            &mut *save,
                        )
                    {
                        self.selected = None;
                    }
                    if sheet_button(ui, "Cancel") {
                        self.confirm_remove = false;
                    }
                } else {
                    if let Some(link) = task.link {
                        if can_open(&link) {
                            if sheet_button(ui, "Open agent") {
                                self.selected = None;
                                return Some(link);
                            }
                        } else {
                            ui.weak("This session is unavailable. Your task is still here.");
                        }
                    }
                    if sheet_button(
                        ui,
                        if task.done {
                            "Reopen task"
                        } else {
                            "Mark as done"
                        },
                    ) && personal.edit(
                        |list| {
                            let Some(item) = list.items.iter_mut().find(|item| item.id == selected)
                            else {
                                return false;
                            };
                            item.done = !task.done;
                            true
                        },
                        &mut *save,
                    ) {
                        self.selected = None;
                    }
                    if sheet_button(ui, "Edit task") {
                        self.edit = Some(task.title);
                    }
                    if sheet_button(ui, "Remove task") {
                        self.confirm_remove = true;
                    }
                    if sheet_button(ui, "Close") {
                        self.selected = None;
                    }
                }
                None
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

    fn show_tasks(
        &mut self,
        ui: &mut egui::Ui,
        report: Option<&ProjectTasks>,
        personal: &[PersonalTask],
        query: &str,
    ) {
        let (important, resolved) = report
            .map(|report| matching_tasks(report, query))
            .unwrap_or_default();
        let (local_important, local_resolved): (Vec<_>, Vec<_>) = personal
            .iter()
            .filter(|task| title_matches(&task.title, query))
            .partition(|task| !task.done);
        if important.is_empty()
            && resolved.is_empty()
            && local_important.is_empty()
            && local_resolved.is_empty()
        {
            ui.weak(if query.is_empty() {
                "Nothing on your list. Add a task to get started."
            } else {
                "No matching tasks."
            });
            return;
        }
        let refining = !query.is_empty();
        for (label, rows, local, open, done) in [
            (
                "Important",
                important,
                local_important,
                &mut self.important_open,
                false,
            ),
            (
                "Resolved",
                resolved,
                local_resolved,
                &mut self.resolved_open,
                true,
            ),
        ] {
            let count = rows.len() + local.len();
            if count == 0 {
                continue;
            }
            if refining {
                ui.label(egui::RichText::new(format!("{label} · {count}")).strong());
            } else if group_button(ui, label, count, *open).clicked() {
                *open = !*open;
            }
            if refining || *open {
                for task in local {
                    let row = ui
                        .push_id(task.id, |ui| show_task(ui, &task.title, done, true))
                        .inner;
                    if row.is_some_and(|row| row.clicked()) {
                        self.selected = Some(task.id);
                        self.edit = None;
                        self.confirm_remove = false;
                    }
                }
                for title in rows {
                    show_task(ui, title, done, false);
                }
            }
            ui.add_space(7.0);
        }
    }
}

fn sheet_button(ui: &mut egui::Ui, label: &str) -> bool {
    ui.add_sized([ui.available_width(), 44.0], egui::Button::new(label))
        .clicked()
}

fn composer_button(ui: &mut egui::Ui, label: &str, arrow: bool, enabled: bool) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(39.0, 42.0), egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
        });
        button_background(ui, rect.shrink(3.0), &response, false);
        let colors = palette(ui.visuals());
        let center = rect.center();
        let position = |x, y| center + egui::vec2(x, y);
        let stroke = egui::Stroke::new(
            1.65_f32,
            if arrow && enabled {
                colors.accent
            } else {
                colors.muted
            },
        );
        if arrow {
            ui.painter()
                .line_segment([position(0.0, -6.0), position(0.0, 6.0)], stroke);
            ui.painter().add(egui::Shape::line(
                vec![
                    position(-4.0, -1.8),
                    position(0.0, -6.0),
                    position(4.0, -1.8),
                ],
                stroke,
            ));
        } else {
            ui.painter()
                .line_segment([position(-5.5, 0.0), position(5.5, 0.0)], stroke);
            ui.painter()
                .line_segment([position(0.0, -5.5), position(0.0, 5.5)], stroke);
        }
        response
    })
    .inner
}

fn matching_tasks<'a>(report: &'a ProjectTasks, query: &str) -> (Vec<&'a str>, Vec<&'a str>) {
    let (mut important, mut resolved) = (Vec::new(), Vec::new());
    for task in &report.tasks {
        if title_matches(&task.title, query) {
            if task.done {
                resolved.push(task.title.as_str());
            } else {
                important.push(task.title.as_str());
            }
        }
    }
    (important, resolved)
}

fn title_matches(title: &str, query: &str) -> bool {
    query.is_empty() || title.to_lowercase().contains(query)
}

fn tab_button(ui: &mut egui::Ui, tab: Tab, selected: bool) -> egui::Response {
    let colors = palette(ui.visuals());
    let label = tab.label();
    let font = egui::FontId::proportional(14.0);
    let width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), colors.ink)
        .size()
        .x;
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width + 22.0, 42.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    let background = rect.shrink2(egui::vec2(0.0, 4.0));
    button_background(ui, background, &response, selected);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        colors.ink,
    );
    response
}

fn search_button(ui: &mut egui::Ui, searching: bool, label: &str) -> egui::Response {
    let colors = palette(ui.visuals());
    let label = if searching { "Close search" } else { label };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(42.0, 42.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), searching, label)
    });
    button_background(ui, rect.shrink(3.0), &response, searching);
    let center = rect.center();
    let position = |x, y| center + egui::vec2(x, y);
    let stroke = egui::Stroke::new(1.6_f32, if searching { colors.accent } else { colors.ink });
    if searching {
        ui.painter()
            .line_segment([position(-5.0, -5.0), position(5.0, 5.0)], stroke);
        ui.painter()
            .line_segment([position(-5.0, 5.0), position(5.0, -5.0)], stroke);
    } else {
        ui.painter()
            .circle_stroke(position(-1.7, -1.7), 4.9, stroke);
        ui.painter()
            .line_segment([position(2.0, 2.0), position(6.5, 6.5)], stroke);
    }
    response
}

fn button_background(ui: &egui::Ui, rect: egui::Rect, response: &egui::Response, selected: bool) {
    let colors = palette(ui.visuals());
    if selected || response.hovered() {
        ui.painter().rect_filled(rect, 8, colors.raised);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            8,
            egui::Stroke::new(1.0_f32, colors.accent),
            egui::StrokeKind::Inside,
        );
    }
}

fn group_button(ui: &mut egui::Ui, label: &str, count: usize, expanded: bool) -> egui::Response {
    let colors = palette(ui.visuals());
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::CollapsingHeader,
            ui.is_enabled(),
            expanded,
            format!("{label}, {count} tasks"),
        )
    });
    button_background(ui, rect.shrink2(egui::vec2(0.0, 3.0)), &response, false);
    let painter = ui.painter();
    let label = painter.text(
        rect.left_center() + egui::vec2(2.0, 0.0),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(14.0),
        colors.ink,
    );
    let count = painter.text(
        label.right_center() + egui::vec2(4.0, 0.0),
        egui::Align2::LEFT_CENTER,
        format!("· {count}"),
        egui::FontId::proportional(13.0),
        colors.muted,
    );
    let center = count.right_center() + egui::vec2(12.0, 0.0);
    let chevron = if expanded {
        [(-3.5, -1.8), (0.0, 1.8), (3.5, -1.8)]
    } else {
        [(-1.8, -3.5), (1.8, 0.0), (-1.8, 3.5)]
    };
    painter.add(egui::Shape::line(
        chevron.map(|(x, y)| center + egui::vec2(x, y)).to_vec(),
        egui::Stroke::new(1.25_f32, colors.muted),
    ));
    response
}

fn show_task(ui: &mut egui::Ui, title: &str, done: bool, local: bool) -> Option<egui::Response> {
    let colors = palette(ui.visuals());
    let row = ui.horizontal_top(|ui| {
        let (mark, _) = ui.allocate_exact_size(egui::vec2(25.0, 23.0), egui::Sense::hover());
        let center = mark.center();
        let icon = if done { colors.ok } else { colors.muted };
        let stroke = egui::Stroke::new(1.5_f32, icon);
        ui.painter().circle_stroke(center, 7.4, stroke);
        if done {
            ui.painter().add(egui::Shape::line(
                [(-3.3, 0.0), (-1.0, 2.3), (3.7, -2.5)]
                    .map(|(x, y)| center + egui::vec2(x, y))
                    .to_vec(),
                stroke,
            ));
        }
        ui.vertical(|ui| {
            let font = super::onboarding::workspace_semibold(ui, 14.0);
            ui.add(egui::Label::new(egui::RichText::new(title).font(font)).selectable(false));
            ui.add(
                egui::Label::new(
                    egui::RichText::new(if done { "Done" } else { "To do" })
                        .size(13.0)
                        .color(icon),
                )
                .selectable(false),
            );
        });
    });
    ui.add_space(12.0);
    local.then(|| {
        let response = row.response.interact(egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                true,
                format!("{title}, on this phone"),
            )
        });
        response
    })
}

fn show_schedules(ui: &mut egui::Ui, report: &ProjectTasks, query: &str) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64);
    let mut showing = report
        .scheduled
        .iter()
        .filter(|job| title_matches(&job.title, query))
        .peekable();
    if showing.peek().is_none() {
        ui.weak(if query.is_empty() {
            "No shared schedules in this project."
        } else {
            "No matching schedules."
        });
    }
    for job in showing {
        ui.label(egui::RichText::new(&job.title).size(14.0).strong());
        ui.weak(schedule_caption(
            job.enabled,
            job.next,
            job.state.as_deref(),
            now,
        ));
        ui.add_space(12.0);
    }
}

fn schedule_caption(enabled: bool, next: Option<i64>, state: Option<&str>, now: i64) -> String {
    if enabled && let Some(next) = next {
        let minutes = next.saturating_sub(now).max(0) / 60;
        return match minutes {
            0 if next > now => "In less than a minute".to_owned(),
            0 => "Due now".to_owned(),
            1..=59 => format!("In {minutes} min"),
            60..=1439 => format!("In {} h", minutes / 60),
            _ => format!("In {} days", minutes / 1440),
        };
    }
    state
        .unwrap_or(if enabled { "Scheduled" } else { "Paused" })
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_open_and_resolved_tasks_without_changing_default_folds() {
        let view = TaskList::default();
        let report = serde_json::from_value(serde_json::json!({
            "tasks": [
                {"title": "Plan the release", "done": false},
                {"title": "Verify the Release", "done": true},
                {"title": "Meeting notes", "done": true}
            ],
            "scheduled": []
        }))
        .expect("task report");
        let (important, resolved) = matching_tasks(&report, "release");
        assert_eq!(important, ["Plan the release"]);
        assert_eq!(resolved, ["Verify the Release"]);
        assert!(view.important_open && !view.resolved_open);
    }

    #[test]
    fn schedule_caption_respects_paused_schedules_and_real_due_times() {
        assert_eq!(schedule_caption(false, Some(180), None, 60), "Paused");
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
            "tasks": [{"title": "Release completed", "done": true}],
            "scheduled": [{"title": "Review every Friday", "enabled": false}]
        }))
        .expect("task and schedule report");
        let ctx = egui::Context::default();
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
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show(ui, Some(&report), None, |_| false, |_| false)
                    });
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
                            None,
                            Some(&mut local),
                            |target| target == &link && allowed.get(),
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
