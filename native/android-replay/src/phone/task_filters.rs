//! Phone task filters. Choices are labels only and never select a session.
use super::{Report, Tab};
use eframe::egui;
use std::collections::BTreeMap;
use togle_native_terminal::{
    pages::tree::form::{Choices, Fields, Took},
    ui::TaskStatus,
    view::{self, Dialog, Look, btn},
};

/// The lists of the dialog.
const DEVICE: &str = "filter-device";
const STATE: &str = "filter-state";
const PROJECT: &str = "filter-project";

/// The ways to limit one list, with their names. The first one lifts it.
type Offered<T> = Vec<(T, String)>;

/// The state of a task or of a schedule. Each tab has only one of them.
type State = (Option<TaskStatus>, Option<bool>);

/// The list of a select, with what limits the tasks now.
fn choices<T: PartialEq>(offered: &[(T, String)], now: &T) -> Choices {
    let at = offered.iter().position(|(one, _)| one == now);
    Choices::new(offered.iter().map(|(_, name)| name), at)
}

#[derive(Clone, Default, PartialEq, Eq, Hash)]
enum Device {
    #[default]
    All,
    Phone,
    Remote(String, String),
}

#[derive(Clone, Default)]
pub(super) struct DeviceFilter {
    device: Device,
    pub status: Option<TaskStatus>,
    pub enabled: Option<bool>,
    pub project: Option<String>,
    pub open: bool,
}

impl DeviceFilter {
    pub fn remote(id: &str, name: &str) -> Self {
        Self {
            device: Device::Remote(id.into(), name.into()),
            ..Self::default()
        }
    }

    pub fn active(&self) -> bool {
        self.device != Device::All
            || self.status.is_some()
            || self.enabled.is_some()
            || self.project.is_some()
    }

    pub fn includes(&self, device: Option<&str>) -> bool {
        match &self.device {
            Device::All => true,
            Device::Phone => device.is_none(),
            Device::Remote(id, _) => device == Some(id),
        }
    }

    pub fn local(&self) -> bool {
        !matches!(self.device, Device::Remote(..))
    }

    pub fn visible<'a, 'b>(&self, reports: &'a [Report<'b>]) -> Vec<&'a Report<'b>> {
        reports
            .iter()
            .filter(|report| match &self.device {
                Device::All => true,
                Device::Phone => false,
                Device::Remote(device, _) => report.device == device,
            })
            .collect()
    }

    /// The computers that can start an agent for a task of the list. A list
    /// of the phone's own tasks leaves none out.
    pub fn computers<'a, 'b>(&self, reports: &'a [Report<'b>]) -> Vec<&'a Report<'b>> {
        match self.device {
            Device::Phone => reports.iter().collect(),
            Device::All | Device::Remote(..) => self.visible(reports),
        }
    }

    fn states(tab: Tab) -> Offered<State> {
        let mut offered = vec![((None, None), "All statuses".to_owned())];
        match tab {
            Tab::All => {
                let every = TaskStatus::ALL.into_iter();
                offered.extend(every.map(|one| ((Some(one), None), one.label().to_owned())));
            }
            Tab::Scheduled => offered.extend(
                [("Active", true), ("Paused", false)]
                    .map(|(name, on)| ((None, Some(on)), name.to_owned())),
            ),
            Tab::Suggested => {}
        }
        offered
    }

    /// `checks` names the computers whose background agents are listed. Such a
    /// computer may share no tasks.
    fn devices(
        &self,
        reports: &[Report<'_>],
        checks: &[(&str, &str)],
        tab: Tab,
    ) -> Offered<Device> {
        let mut known: Vec<_> = reports
            .iter()
            .map(|report| (report.device, report.name))
            .collect();
        if tab == Tab::Scheduled {
            for one in checks {
                if !known.iter().any(|(id, _)| *id == one.0) {
                    known.push(*one);
                }
            }
        }
        if tab == Tab::Suggested || (known.is_empty() && self.device == Device::All) {
            return Vec::new();
        }
        // The chosen one stays in the list while it is away.
        if let Device::Remote(id, name) = &self.device
            && !known.iter().any(|(known, _)| known == id)
        {
            known.push((id, name));
        }
        known.sort_by_cached_key(|(_, name)| name.to_lowercase());
        let mut offered = vec![(Device::All, "All devices".to_owned())];
        // Nothing is scheduled on the phone itself.
        if tab == Tab::All {
            offered.push((Device::Phone, "This phone".to_owned()));
        }
        offered.extend(known.into_iter().map(|(id, name)| {
            // A computer that got another name is still the chosen one.
            let device = match &self.device {
                Device::Remote(chosen, _) if chosen == id => self.device.clone(),
                _ => Device::Remote(id.into(), name.into()),
            };
            (device, name.to_owned())
        }));
        offered
    }

    fn projects(&self, tab: Tab, rows: &[super::rows::Row]) -> Offered<Option<String>> {
        let mut projects: BTreeMap<_, _> = rows
            .iter()
            .filter_map(|row| row.activity.project.as_ref())
            .map(|name| (name.to_lowercase(), name.clone()))
            .collect();
        if let Some(chosen) = &self.project {
            let name = || chosen.clone();
            projects.entry(chosen.clone()).or_insert_with(name);
        }
        if tab != Tab::All || projects.is_empty() {
            return Vec::new();
        }
        let every = (None, "All projects".to_owned());
        let projects = projects.into_iter().map(|(key, name)| (Some(key), name));
        std::iter::once(every).chain(projects).collect()
    }

    pub fn filter_id(&self, query: &str) -> Option<egui::Id> {
        (self.active() || !query.is_empty()).then(|| {
            egui::Id::new((
                &self.device,
                self.status,
                self.enabled,
                &self.project,
                query,
            ))
        })
    }

    /// Everything that the list is limited to, for the choice of devices.
    /// `answers` says which computers can be reached.
    pub fn label(&self, answers: impl Fn(&str) -> bool) -> String {
        let device = match &self.device {
            Device::All => "All devices".to_owned(),
            Device::Phone => "This phone only".to_owned(),
            Device::Remote(id, name) => {
                if answers(id) {
                    name.clone()
                } else {
                    format!("{name} · Offline")
                }
            }
        };
        let status = self.status.map(|status| status.label().to_owned());
        let enabled = self
            .enabled
            .map(|on| if on { "Active" } else { "Paused" }.to_owned());
        let project = self.project.clone();
        let parts = [Some(device), status, enabled, project]
            .into_iter()
            .flatten();
        parts.collect::<Vec<_>>().join(" · ")
    }

    /// The choices, while someone has them open. One of them is enough to go
    /// back to the list.
    pub fn sheet(
        &mut self,
        ctx: &egui::Context,
        reports: &[Report<'_>],
        checks: &[(&str, &str)],
        tab: Tab,
        rows: &[super::rows::Row],
    ) {
        if !self.open {
            return;
        }
        let form = Fields::new(ctx);
        let devices = self.devices(reports, checks, tab);
        let states = Self::states(tab);
        let projects = self.projects(tab, rows);
        let device = choices(&devices, &self.device);
        let state = choices(&states, &(self.status, self.enabled));
        let project = choices(&projects, &self.project);
        let title = match tab {
            Tab::Scheduled => "Filter schedules",
            Tab::All | Tab::Suggested => "Filter tasks",
        };
        let dialog = Dialog {
            title: title.to_owned(),
            width: 478.,
            body: form
                .rows()
                .kid_if(!devices.is_empty(), || form.list(DEVICE, "Device", &device))
                .kid(form.list(STATE, "Status", &state))
                .kid_if(!projects.is_empty(), || {
                    form.list(PROJECT, "Project", &project)
                }),
            footer: vec![btn(form.p, Look::Plain, "Cancel").on(())],
            close: (),
        };
        let id = egui::Id::new(("task-filters", tab));
        let seen = view::dialog(ctx, id, form.narrow, dialog);
        let taken = |key: &str, of: &Choices| match of.pick(seen.answer(key)) {
            Some(Took::One(at)) => Some(at),
            Some(Took::More(_)) | None => None,
        };
        let device = taken(DEVICE, &device).and_then(|at| devices.into_iter().nth(at));
        let state = taken(STATE, &state).and_then(|at| states.into_iter().nth(at));
        let project = taken(PROJECT, &project).and_then(|at| projects.into_iter().nth(at));
        self.open =
            seen.actions.is_empty() && device.is_none() && state.is_none() && project.is_none();
        if let Some((device, _)) = device {
            self.device = device;
        }
        if let Some((state, _)) = state {
            (self.status, self.enabled) = state;
        }
        if let Some((project, _)) = project {
            self.project = project;
        }
        if !self.open {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names<T>(offered: &[(T, String)]) -> Vec<&str> {
        offered.iter().map(|(_, name)| name.as_str()).collect()
    }

    #[test]
    fn a_list_of_the_phones_own_tasks_leaves_no_computer_out() {
        let tasks = serde_json::from_str(r#"{"tasks": [], "scheduled": []}"#).unwrap();
        let on = |device| Report {
            device,
            name: "Studio PC",
            tasks: &tasks,
            server: false,
            offline: false,
            suggestions: &[],
            suggestions_due: false,
            suggestions_failed: false,
        };
        let reports = [on("pc"), on("vps")];
        let mut filter = DeviceFilter {
            device: Device::Phone,
            ..DeviceFilter::default()
        };
        assert!(filter.visible(&reports).is_empty());
        assert_eq!(filter.computers(&reports).len(), 2);
        filter.device = Device::Remote("vps".into(), "VEGA".into());
        assert_eq!(filter.computers(&reports).len(), 1);
        filter.device = Device::All;
        assert_eq!(filter.computers(&reports).len(), 2);
    }

    #[test]
    fn each_tab_offers_what_limits_its_list() {
        let filter = DeviceFilter::default();
        let checks = [("vps", "VEGA"), ("pc", "Studio PC")];
        assert!(filter.devices(&[], &checks, Tab::All).is_empty());
        let devices = filter.devices(&[], &checks, Tab::Scheduled);
        assert_eq!(names(&devices), ["All devices", "Studio PC", "VEGA"]);
        assert_eq!(choices(&devices, &filter.device).at, Some(0));
        let states = DeviceFilter::states(Tab::Scheduled);
        assert_eq!(names(&states), ["All statuses", "Active", "Paused"]);
        assert_eq!(states[2].0, (None, Some(false)));
        let states = DeviceFilter::states(Tab::All);
        assert_eq!(states.len(), TaskStatus::ALL.len() + 1);
        assert!(filter.projects(Tab::All, &[]).is_empty());
    }

    #[test]
    fn a_choice_stays_in_its_list_while_the_computer_is_away() {
        let mut filter = DeviceFilter::remote("vps", "VEGA");
        filter.project = Some("storefront".into());
        let devices = filter.devices(&[], &[], Tab::All);
        assert_eq!(names(&devices), ["All devices", "This phone", "VEGA"]);
        assert_eq!(choices(&devices, &filter.device).at, Some(2));
        // The computer has another name now.
        let checks = [("vps", "Server")];
        let devices = filter.devices(&[], &checks, Tab::Scheduled);
        assert_eq!(names(&devices), ["All devices", "Server"]);
        assert_eq!(choices(&devices, &filter.device).at, Some(1));
        let projects = filter.projects(Tab::All, &[]);
        assert_eq!(names(&projects), ["All projects", "storefront"]);
        assert_eq!(choices(&projects, &filter.project).at, Some(1));
        assert!(filter.projects(Tab::Scheduled, &[]).is_empty());
    }
}
