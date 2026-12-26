//! Task navigation uses an account-scoped phone list and a fresh report
//! from exactly one computer. A matching title is never a session identity.
use super::{Feeds, PersonalTasks, SessionLink, Tab, TaskList, components, view_id};
use eframe::egui;
use togle_native_terminal::{
    pages::choices::{About, Choice, choose},
    theme::Palette,
    ui::Symbol,
    view::{self, El, Look},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::phone) enum SessionAction {
    Make,
    Open,
}

impl SessionAction {
    /// Its button in the details of a session.
    pub(in crate::phone) fn button(self, p: &'static Palette, enabled: bool) -> El<'static, Self> {
        let (look, symbol, words) = match self {
            Self::Open => (Look::Soft, Symbol::Tasks, "Open task"),
            Self::Make => (Look::Outline, Symbol::AddTask, "Make task"),
        };
        view::btn_with(p, look, symbol, words)
            .disabled(!enabled)
            .reach(44.)
            .on(self)
    }

    /// The button where the next widget stands. Returns whether someone
    /// pressed it.
    pub(in crate::phone) fn show(self, ui: &mut egui::Ui, enabled: bool) -> bool {
        let button = self.button(view::colors(ui), enabled);
        let seen = view::show_flow(ui, view::row().kid(button).id("task"));
        !seen.actions.is_empty()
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
        view.close();
        view.managing = false;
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
            let checked = feeds.checked(device);
            let words = match (checked, choices.is_empty()) {
                (false, _) => "Checking shared tasks…",
                (true, true) => "This agent has no available tasks.",
                (true, false) => "",
            };
            let about = About {
                title: "Linked tasks",
                words,
                problem: None,
            };
            if !checked {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
            let rows = choices.into_iter().map(|(target, title, place)| {
                Choice::new(Symbol::Tasks, title, Some(target)).note(place)
            });
            let id = id.with("linked-tasks");
            if let Some(chosen) = choose(ctx, id, about, rows.collect(), None) {
                close = chosen.is_none();
                selected = chosen;
            }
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
    /// The computer and the number of a task that a computer shares.
    pub(in crate::phone) fn shared(&self) -> Option<(&str, u64)> {
        match &self.source {
            super::Review::Shared(host, id) => Some((host, *id)),
            super::Review::Personal(_) => None,
        }
    }

    pub(in crate::phone) fn current(
        ctx: &egui::Context,
        feeds: &Feeds,
        personal: Option<&PersonalTasks>,
    ) -> Option<Self> {
        let view = ctx.data(|data| data.get_temp::<TaskList>(view_id(personal)))?;
        if view.editing() {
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
        let timeout = togle_native_terminal::view::note_stays(true);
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

    /// Ends the offer to take the change back.
    pub(in crate::phone) fn keep(&self, ctx: &egui::Context) {
        ctx.data_mut(|data| data.remove::<(bool, std::time::Instant)>(self.undo_id));
        ctx.request_repaint();
    }

    /// Goes back to the list, unless someone chose another task meanwhile.
    pub(in crate::phone) fn leave(&self, ctx: &egui::Context, personal: Option<&PersonalTasks>) {
        if super::current_review(ctx, personal).as_ref() != Some(&self.source) {
            return;
        }
        let id = view_id(personal);
        ctx.data_mut(|data| data.get_temp_mut_or_default::<TaskList>(id).close());
        ctx.request_repaint();
    }
}
