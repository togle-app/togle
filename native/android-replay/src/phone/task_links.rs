//! Task navigation uses an account-scoped phone list and a fresh report
//! from exactly one computer. A matching title is never a session identity.
use super::{Feeds, PersonalTasks, SessionLink, Tab, TaskList, components, view_id};
use eframe::egui;
use togle_native_terminal::ui::{
    Density,
    page::{ButtonStyle, Item, Words, button},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::phone) enum SessionAction {
    Make,
    Open,
}

impl SessionAction {
    pub(in crate::phone) fn button(self, ui: &mut egui::Ui, enabled: bool) -> bool {
        let label = match self {
            Self::Open => "Open task",
            Self::Make => "Make task",
        };
        button(ui, Density::Touch, label, ButtonStyle::Secondary, enabled).clicked()
    }
}

pub(in crate::phone) fn session_action(
    ctx: &egui::Context,
    personal: Option<&PersonalTasks>,
    device: &str,
    task: &togle_native_reach::DeviceTask,
) -> Option<SessionAction> {
    if !components::is_agent_report(&task.agent, task.can_read)
        || !(task.remote_terminal || task.can_read)
        || ctx
            .data(|data| data.get_temp::<TaskList>(view_id(personal)))
            .is_some_and(|view| view.editing())
    {
        return None;
    }
    let linked = task.linked_task
        || personal.is_some_and(|list| {
            list.items().iter().any(|item| {
                item.link
                    .as_ref()
                    .is_some_and(|link| link.host == device && link.session == task.key)
            })
        });
    if linked {
        Some(SessionAction::Open)
    } else if task.can_read && personal.is_some_and(PersonalTasks::available) {
        Some(SessionAction::Make)
    } else {
        None
    }
}

/// A second tap on Tasks returns to the list. Keep the list's draft, query
/// and filters. A task edit must survive a round trip to a different tab.
pub(in crate::phone) fn select_review(
    ctx: &egui::Context,
    personal: Option<&PersonalTasks>,
    link: Option<SessionLink>,
) {
    ctx.data_mut(|data| {
        let view = data.get_temp_mut_or_default::<TaskList>(view_id(personal));
        if view.editing() {
            return;
        }
        if link.is_some() {
            view.tab = Tab::All;
        }
        view.selected = None;
        view.review_menu = false;
        view.shared = Default::default();
        view.options = false;
        view.linked = link;
    });
    ctx.request_repaint();
}

enum Target {
    Personal(u64),
    Shared(u64),
}

impl TaskList {
    pub(super) fn review_linked(
        &mut self,
        ctx: &egui::Context,
        id: egui::Id,
        feeds: &Feeds,
        personal: Option<&PersonalTasks>,
    ) {
        let Some(link) = &self.linked else { return };
        let device = &link.host;
        let mut choices = Vec::new();
        if let Some(list) = personal {
            for task in list
                .items()
                .iter()
                .filter(|t| t.link.as_ref() == Some(link))
            {
                let place = "This phone".to_owned();
                choices.push((Target::Personal(task.id), task.title.clone(), place));
            }
        }
        for report in feeds.reports().into_iter().filter(|r| r.device == device) {
            for task in &report.tasks.tasks {
                if task.agents.contains(&link.session) {
                    let place = report.name.to_owned();
                    choices.push((Target::Shared(task.id), task.title.clone(), place));
                }
            }
        }
        let mut selected = None;
        let mut close = false;
        if feeds.checked(device) && choices.len() == 1 {
            selected = choices.pop().map(|(target, ..)| target);
        } else {
            let dialog = components::dialog(ctx, id.with("linked-tasks"), Density::Touch, |ui| {
                let density = Density::Touch;
                Words::Heading.show(ui, density, "Linked tasks");
                if !feeds.checked(device) {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        Words::Note.show(ui, density, "Checking shared tasks…");
                    });
                } else if choices.is_empty() {
                    Words::Note.show(ui, density, "This agent has no available tasks.");
                }
                for (target, title, place) in choices {
                    let name = format!("{title} · {place}");
                    let row = Item::new(&title, &place).label(&name);
                    if row.show(ui, density, true).clicked() {
                        selected = Some(target);
                    }
                }
                close = button(ui, density, "Close", ButtonStyle::Link, true).clicked();
            });
            close |= dialog.should_close();
        }
        if let Some(target) = selected {
            match target {
                Target::Personal(key) => self.selected = Some(key),
                Target::Shared(key) => self.shared.selected = Some((device.clone(), key)),
            }
            close = true;
        }
        if close {
            self.linked = None;
            ctx.request_repaint();
        }
    }
}

// Only a unique task link can open a conversation automatically. For a task
// with multiple agents, the existing chooser keeps the choice explicit.
pub(in crate::phone) struct LinkedTask {
    pub link: SessionLink,
    pub title: String,
    pub done: bool,
    pub options: bool,
    pub writable: bool,
    pub undo: bool,
    source: super::Review,
    change: Option<togle_session::ProjectTaskChange>,
    undo_id: egui::Id,
}

impl LinkedTask {
    pub(in crate::phone) fn current(
        ctx: &egui::Context,
        feeds: &Feeds,
        personal: Option<&PersonalTasks>,
    ) -> Option<Self> {
        let view = ctx.data(|data| data.get_temp::<TaskList>(view_id(personal)))?;
        if view.review_menu || view.editing() {
            return None;
        }
        let source = view.review_key()?;
        let (link, title, done, options, change) = match &source {
            super::Review::Personal(id) => {
                let item = personal?.items().iter().find(|item| item.id == *id)?;
                (
                    item.link.clone()?,
                    item.title.clone(),
                    item.done,
                    true,
                    None,
                )
            }
            super::Review::Shared(host, id) => {
                let reports = feeds.reports();
                let report = reports.iter().find(|report| report.device == host)?;
                let task = report.tasks.tasks.iter().find(|item| item.id == *id)?;
                let [session] = task.agents.as_slice() else {
                    return None;
                };
                let link = SessionLink {
                    host: host.clone(),
                    session: session.clone(),
                };
                let change =
                    task.change(togle_session::ProjectTaskEdit::SetDone { done: !task.done });
                let rename = task
                    .revision
                    .as_ref()
                    .is_some_and(|revision| revision.can_rename);
                (link, task.title.clone(), task.done, rename, change)
            }
        };
        let writable = matches!(source, super::Review::Personal(_)) || change.is_some();
        let undo_id = view_id(personal).with((
            "completion",
            &source,
            &link.host,
            &link.session,
            change.as_ref().map(|edit| &edit.revision.grant),
        ));
        let undo = ctx
            .data(|d| d.get_temp::<(bool, std::time::Instant)>(undo_id))
            .is_some_and(|(value, until)| done == value && std::time::Instant::now() < until);
        Some(Self {
            link,
            title,
            done,
            options,
            writable,
            undo,
            source,
            change,
            undo_id,
        })
    }

    pub(in crate::phone) fn toggle(
        &self,
        ctx: &egui::Context,
        feeds: &mut Feeds,
        personal: Option<&mut PersonalTasks>,
        undo: bool,
        save: impl FnOnce(&str) -> bool,
    ) {
        if !self.writable || feeds.saving() || (undo && !self.undo) {
            return;
        }
        match &self.source {
            super::Review::Personal(id) => {
                if !personal.is_some_and(|list| {
                    list.edit(
                        |account| {
                            let Some(item) = account.items.iter_mut().find(|item| {
                                item.id == *id
                                    && item.link.as_ref() == Some(&self.link)
                                    && item.done == self.done
                            }) else {
                                return false;
                            };
                            item.done = !item.done;
                            true
                        },
                        save,
                    )
                }) {
                    return;
                }
            }
            super::Review::Shared(host, _) => {
                if let Some(change) = &self.change {
                    feeds.queue(host.clone(), change.clone());
                }
            }
        }
        let timeout = std::time::Duration::from_secs(5);
        ctx.data_mut(|data| {
            if undo {
                data.remove::<(bool, std::time::Instant)>(self.undo_id);
            } else {
                data.insert_temp(
                    self.undo_id,
                    (!self.done, std::time::Instant::now() + timeout),
                );
            }
        });
        ctx.request_repaint_after(timeout);
        ctx.request_repaint();
    }

    pub(in crate::phone) fn leave(
        &self,
        ctx: &egui::Context,
        personal: Option<&PersonalTasks>,
        menu: bool,
    ) {
        if super::current_review(ctx, personal).as_ref() != Some(&self.source) {
            return;
        }
        let id = view_id(personal);
        ctx.data_mut(|data| {
            let view = data.get_temp_mut_or_default::<TaskList>(id);
            view.review_menu = menu;
            if !menu {
                view.selected = None;
                view.shared.selected = None;
            }
        });
        ctx.request_repaint();
    }
}
