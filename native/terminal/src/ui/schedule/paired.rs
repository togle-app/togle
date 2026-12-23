//! Schedule menus belong to one host, one grant and one job revision. A
//! refreshed report, even from a host with the same name, cannot retarget a tap.
mod editor;
#[cfg(test)]
mod fixtures;
mod picker;
use crate::{
    theme,
    ui::{
        self, Density, Icon, SheetAction, ToolbarIcon,
        page::{ButtonStyle, button},
        schedule,
    },
};
use std::time::{SystemTime, UNIX_EPOCH};
use togle_session::schedules::remote::{ProjectSchedule, Request};
use togle_session::{
    Repeat,
    schedules::{Action, Change, Create, Details, Manage, Managed, Management, ScheduleRef},
};

/// A short-lived view of precisely one paired device and its shared project.
#[derive(Clone, Copy)]
pub struct Report<'a> {
    pub device: &'a str,
    pub name: &'a str,
    pub server: bool,
    pub scheduled: &'a [ProjectSchedule],
    pub schedule_setup: Option<&'a togle_session::schedules::Setup>,
}
pub struct Status<'a> {
    pub saving: bool,
    pub checking: bool,
    pub error: Option<&'a str>,
    /// Only the desktop may offer its own editor.
    pub local: Option<Local<'a>>,
}

impl Status<'_> {
    fn density(&self) -> Density {
        if self.local.is_some() {
            Density::Desktop
        } else {
            Density::Touch
        }
    }
}

pub struct Local<'a> {
    pub name: &'a str,
    pub agents: Vec<String>,
    pub ready: bool,
    pub alone: bool,
    pub timezone: &'a str,
}

pub enum Event {
    Change(String, Request),
    Here(String),
}
fn title_matches(title: &str, query: &str) -> bool {
    query.is_empty() || title.to_lowercase().contains(query)
}

pub fn schedule_caption(enabled: bool, next: Option<i64>, state: Option<&str>, now: i64) -> String {
    if !enabled {
        return "Paused".into();
    }
    if let Some(next) = next {
        let minutes = next.saturating_sub(now).max(0) / 60;
        return match minutes {
            0 if next > now => "In less than a minute".to_owned(),
            0 => "Due now".to_owned(),
            1..=59 => format!("In {minutes} min"),
            60..=1439 => format!("In {} h", minutes / 60),
            1440..=2879 => "In 1 day".into(),
            _ => format!("In {} days", minutes / 1440),
        };
    }
    state.unwrap_or("Scheduled").to_owned()
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Page {
    Menu,
    History,
    ConfirmRemove,
}
#[derive(Clone)]
struct Selection {
    device: String,
    target: ScheduleRef,
    managed: Option<Managed>,
    page: Page,
}
#[derive(Clone, Default)]
pub struct Schedules {
    selection: Option<Selection>,
    creator: editor::Creator,
}

/// One schedule on a paired device. It acts on the exact revision it shows.
pub struct Entry<'a> {
    pub device: &'a str,
    pub name: &'a str,
    pub server: bool,
    pub job: &'a ProjectSchedule,
    /// It had its only run.
    pub recent: bool,
    caption: String,
    managed: Option<Managed>,
}

impl<'a> Entry<'a> {
    /// Whether this computer may also edit or remove it.
    pub fn managed(&self) -> bool {
        self.managed.is_some()
    }

    pub fn allows(&self, action: Action) -> bool {
        self.job.details.as_ref().is_some_and(|details| {
            let available = details.availability(self.job.enabled, self.job.next);
            available.allows(action)
        })
    }

    pub fn change(&self, action: Action) -> Option<Event> {
        let target = self.job.details.as_ref()?.target.clone();
        let request = Request::Change(Change { target, action });
        Some(Event::Change(self.device.into(), request))
    }

    pub fn manage(&self, action: Management) -> Option<Event> {
        let job = self.managed.clone()?;
        let request = Request::Manage(Box::new(Manage { job, action }));
        Some(Event::Change(self.device.into(), request))
    }

    fn new(report: &Report<'a>, job: &'a ProjectSchedule, now: i64) -> Self {
        let mut recent = false;
        let mut caption = schedule_caption(job.enabled, job.next, job.state.as_deref(), now);
        if let Some(details) = &job.details {
            let status = details.availability(job.enabled, job.next);
            recent = status.consumed && !status.busy;
            let timing = if details.repeat == Repeat::Every30Minutes {
                schedule::repeat_label(details.repeat).to_string()
            } else {
                schedule::timing(details.repeat, &details.time)
            };
            let state = if let Some(run) = details.history.first().filter(|_| recent || status.busy)
            {
                schedule::state_label(run.state).to_owned()
            } else {
                caption
            };
            caption = format!("{state} · {timing}");
        }
        let managed = job.details.as_ref().and_then(|details| {
            let setup = report.schedule_setup?;
            setup.managed.contains(&details.target).then(|| Managed {
                target: details.target.clone(),
                grant: setup.grant.clone(),
            })
        });
        Self {
            device: report.device,
            name: report.name,
            server: report.server,
            managed,
            job,
            caption,
            recent,
        }
    }

    fn selected(&self, focus: &Selection) -> bool {
        self.device == focus.device
            && self.managed == focus.managed
            && self
                .job
                .details
                .as_ref()
                .is_some_and(|d| d.target == focus.target)
    }

    fn row(&self, ui: &mut egui::Ui, saving: bool, distinguish: bool) -> Option<Selection> {
        let title = &self.job.title;
        let accessible = if distinguish {
            format!("{title} on {}", self.name)
        } else {
            title.to_owned()
        };
        let Some(details) = &self.job.details else {
            ui.weak(self.name);
            ui.label(egui::RichText::new(title).font(theme::semibold(15.)));
            ui.weak(&self.caption);
            ui.add_space(12.);
            return None;
        };
        let can_act = self.managed.is_some()
            || !details
                .availability(self.job.enabled, self.job.next)
                .consumed;
        let mut page = None;
        let key = (
            self.device,
            details.target.id,
            details.target.version,
            &details.target.grant,
        );
        ui.push_id(key, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                let width = (ui.available_width() - if can_act { 44. } else { 0. }).max(1.);
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 65.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        let row = SheetAction {
                            title,
                            icon: if self.recent {
                                Icon::History
                            } else if self.job.enabled {
                                Icon::Clock
                            } else {
                                Icon::Pause
                            },
                            label: &format!("History for {accessible}"),
                            detail: Some(&format!("{} · {}", self.name, self.caption)),
                            danger: false,
                        };
                        if row.show(ui, !saving).clicked() {
                            page = Some(Page::History);
                        }
                    },
                );
                if can_act
                    && ui
                        .add_enabled_ui(!saving, |ui| {
                            ToolbarIcon::More.show(
                                ui,
                                Density::Touch,
                                false,
                                &format!("Options for {accessible}"),
                            )
                        })
                        .inner
                        .clicked()
                {
                    page = Some(Page::Menu);
                }
            });
        });
        page.map(|page| Selection {
            device: self.device.into(),
            target: details.target.clone(),
            managed: self.managed.clone(),
            page,
        })
    }

    fn sheet(
        &self,
        ui: &mut egui::Ui,
        details: &Details,
        page: Page,
        saving: bool,
    ) -> Option<Choice> {
        ui.label(egui::RichText::new(&self.job.title).font(theme::display(20.)));
        ui.weak(format!("{} · {}", self.name, self.caption));
        if let Some(at) = self.job.next.filter(|_| self.job.enabled) {
            ui.weak(format!(
                "Next run {} · {}",
                schedule::date_label(at, &details.timezone),
                details.timezone
            ));
        } else {
            ui.weak(&details.timezone);
        }
        ui.add_space(12.);
        let close = match page {
            Page::Menu => {
                let available = details.availability(self.job.enabled, self.job.next);
                let can = |action| !saving && available.allows(action);
                if SheetAction::new(Icon::Play, "Run now")
                    .show(ui, can(Action::Run))
                    .clicked()
                {
                    return Some(Choice::Apply(Action::Run));
                }
                if SheetAction::new(Icon::History, "View history")
                    .show(ui, true)
                    .clicked()
                {
                    return Some(Choice::History);
                }
                if self.managed.is_some()
                    && !available.consumed
                    && SheetAction::new(Icon::Clock, "Edit schedule")
                        .show(ui, !saving && !available.busy)
                        .clicked()
                {
                    return Some(Choice::Inspect);
                }
                let (icon, label, action) = if self.job.enabled {
                    (Icon::Pause, "Pause", Action::Pause)
                } else {
                    (Icon::Play, "Resume", Action::Resume)
                };
                if (SheetAction {
                    danger: self.job.enabled,
                    ..SheetAction::new(icon, label)
                })
                .show(ui, can(action))
                .clicked()
                {
                    return Some(Choice::Apply(action));
                }
                if self.managed.is_some()
                    && (SheetAction {
                        danger: true,
                        ..SheetAction::new(Icon::Close, "Remove schedule")
                    })
                    .show(ui, !saving && !available.busy)
                    .clicked()
                {
                    return Some(Choice::ConfirmRemove);
                }
                "Cancel"
            }
            Page::ConfirmRemove => {
                ui.label(egui::RichText::new("Remove this schedule?").font(theme::semibold(17.)));
                ui.add_space(6.);
                ui.label("Future runs will stop. Earlier reports stay on the computer.");
                ui.add_space(8.);
                if self.managed.is_some()
                    && (SheetAction {
                        danger: true,
                        ..SheetAction::new(Icon::Close, "Confirm removal")
                    })
                    .show(ui, !saving)
                    .clicked()
                {
                    return Some(Choice::Remove);
                }
                "Cancel"
            }
            Page::History => {
                ui.label(egui::RichText::new("Run history").font(theme::semibold(16.)));
                if details.history.is_empty() {
                    ui.add_space(12.);
                    ui.weak("No runs yet");
                }
                for run in &details.history {
                    ui.add_space(12.);
                    ui.label(
                        egui::RichText::new(schedule::state_label(run.state))
                            .font(theme::semibold(15.)),
                    );
                    ui.weak(schedule::date_label(run.at, &details.timezone));
                }
                "Close history"
            }
        };
        ui.add_space(12.);
        button(ui, Density::Touch, close, ButtonStyle::Link, true)
            .clicked()
            .then_some(Choice::Close)
    }
}

/// The schedules that match, with the next one first.
pub fn entries<'a>(reports: &[Report<'a>], query: &str, enabled: Option<bool>) -> Vec<Entry<'a>> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64);
    let mut entries = reports
        .iter()
        .flat_map(|report| {
            let jobs = report.scheduled.iter();
            jobs.map(move |job| Entry::new(report, job, now))
        })
        .filter(|entry| {
            enabled.is_none_or(|on| !entry.recent && on == entry.job.enabled)
                && (title_matches(&entry.job.title, query)
                    || title_matches(&entry.caption, query)
                    || title_matches(entry.name, query))
        })
        .collect::<Vec<_>>();
    entries.sort_by_key(|entry| {
        (
            entry.recent,
            !entry.job.enabled,
            entry.job.next.unwrap_or(i64::MAX),
        )
    });
    entries
}

enum Choice {
    Apply(Action),
    Inspect,
    ConfirmRemove,
    Remove,
    History,
    Close,
}

impl Schedules {
    pub fn propose(&mut self, host: Option<String>, instructions: String) {
        self.close_menu();
        self.creator.propose(host, instructions);
    }

    pub fn propose_from_geni(&mut self, device: &str, name: &str, instructions: String) {
        if !self.creator.active() {
            let (origin, task) = picker::Origin::from_prompt(device, name, instructions);
            self.propose(None, task);
            self.creator.geni_host = Some(origin);
        }
    }
    /// Both clients restrict allowance reads to the open picker or its chosen host.
    pub fn reviewing(&self, device: &str, name: &str, server: bool, grant: &str) -> bool {
        self.selection.is_none() && self.creator.reviewing(device, name, server, grant)
    }
    pub fn active(&self) -> bool {
        self.creator.active() || self.selection.is_some()
    }
    pub fn editing(&self) -> bool {
        self.creator.editing()
    }
    pub fn edit(&mut self, host: String, job: Managed, task: Create) -> bool {
        if self.selection.is_some() || self.creator.active() {
            return false;
        }
        self.creator.edit(host, job, task);
        true
    }
    pub fn saved(&mut self, host: &str) -> bool {
        self.creator.saved(host)
    }
    pub fn close_menu(&mut self) {
        self.selection = None;
    }

    /// The steps to a new schedule or to a changed one, over the page.
    pub fn steps(
        &mut self,
        ctx: &egui::Context,
        reports: &[Report<'_>],
        feeds: &Status<'_>,
    ) -> Option<Event> {
        if self.selection.is_some() {
            return None;
        }
        self.creator.show(ctx, reports, feeds)
    }

    /// The list of a phone, with a sheet for each schedule.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        reports: &[Report<'_>],
        query: &str,
        enabled: Option<bool>,
        feeds: &Status<'_>,
    ) -> Option<Event> {
        let saving = feeds.saving;
        if self.selection.is_none() {
            self.creator.button(ui, reports, saving);
        }
        if let Some(action) = self.steps(ui.ctx(), reports, feeds) {
            return Some(action);
        }
        let entries = entries(reports, query, enabled);
        if entries.is_empty() {
            ui.weak(if query.is_empty() && enabled.is_none() {
                "No shared schedules on the selected devices."
            } else {
                "No matching schedules."
            });
        }
        let mut titles = std::collections::BTreeMap::new();
        for entry in &entries {
            *titles.entry(&entry.job.title).or_insert(0usize) += 1;
        }
        let mut recent = false;
        for entry in &entries {
            if entry.recent && !recent {
                recent = true;
                ui.add_space(8.);
                ui.label(egui::RichText::new("Recent runs").font(theme::semibold(16.)));
            }
            if let Some(selection) = entry.row(
                ui,
                saving || self.creator.active(),
                titles[&entry.job.title] > 1,
            ) {
                self.selection = Some(selection);
            }
        }
        let mut focus = self.selection.take()?;
        let entry = entries.iter().find(|entry| entry.selected(&focus))?;
        let details = entry.job.details.as_ref()?;
        let dialog = ui::touch_sheet(
            ui.ctx(),
            ui.id().with((
                "schedule",
                &focus.device,
                focus.target.id,
                focus.target.version,
                &focus.target.grant,
                focus.page,
            )),
            |ui| entry.sheet(ui, details, focus.page, saving),
        );
        if dialog.should_close() {
            return None;
        }
        match dialog.inner {
            Some(Choice::Close) => return None,
            Some(Choice::Apply(action)) => {
                return Some(Event::Change(
                    focus.device,
                    Request::Change(Change {
                        target: focus.target,
                        action,
                    }),
                ));
            }
            Some(Choice::ConfirmRemove) => {
                focus.page = Page::ConfirmRemove;
                ui.ctx().request_repaint();
            }
            Some(action @ (Choice::Inspect | Choice::Remove)) => {
                let action = if matches!(action, Choice::Inspect) {
                    Management::Inspect
                } else {
                    Management::Remove
                };
                return Some(Event::Change(
                    focus.device,
                    Request::Manage(Box::new(Manage {
                        job: focus.managed?,
                        action,
                    })),
                ));
            }
            Some(Choice::History) => {
                focus.page = Page::History;
                ui.ctx().request_repaint();
            }
            None => {}
        }
        self.selection = Some(focus);
        None
    }
}
