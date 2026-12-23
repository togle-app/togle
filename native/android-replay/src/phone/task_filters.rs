//! Phone task filters. Choices are labels only and never select a session.
use super::{Feeds, Report, Tab};
use eframe::egui;
use togle_native_terminal::{
    theme,
    ui::{
        self, Density, TaskStatus,
        page::{ButtonStyle, button},
    },
};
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

    pub fn all_devices(&self) -> bool {
        self.device == Device::All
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

    fn chips(&mut self, ui: &mut egui::Ui, rows: &[super::rows::Row]) {
        if !self.active() {
            return;
        }
        let width = ui.available_width();
        ui.add_space(5.);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6., 6.);
            let status = self
                .status
                .map(TaskStatus::label)
                .or_else(|| self.enabled.map(|on| if on { "Active" } else { "Paused" }));
            if let Some(label) = status
                && ui::filter_chip(ui, width, &format!("Clear filter · {label}")).clicked()
            {
                self.status = None;
                self.enabled = None;
            }
            let name = match &self.device {
                Device::Phone => Some("This phone"),
                Device::Remote(_, name) => Some(name.as_str()),
                Device::All => None,
            };
            if let Some(name) = name
                && ui::filter_chip(ui, width, &format!("Device · {name}")).clicked()
            {
                self.device = Device::All;
            }
            if let Some(project) = &self.project {
                let name = rows
                    .iter()
                    .filter_map(|row| row.activity.project.as_ref())
                    .find(|name| name.to_lowercase() == *project)
                    .map_or("Unavailable project", String::as_str);
                if ui::filter_chip(ui, width, &format!("Project · {name}")).clicked() {
                    self.project = None;
                }
            }
        });
    }

    fn choices(
        &mut self,
        ui: &mut egui::Ui,
        reports: &[Report<'_>],
        tab: Tab,
        rows: &[super::rows::Row],
    ) -> bool {
        ui.label(egui::RichText::new("Filter tasks").font(theme::display(20.)));
        ui.add_space(13.);
        if ui::sheet_choice(
            ui,
            "any-status",
            "All statuses",
            self.status.is_none() && self.enabled.is_none(),
        )
        .clicked()
        {
            self.status = None;
            self.enabled = None;
            return true;
        }
        if tab == Tab::Scheduled {
            for (label, on) in [("Active", true), ("Paused", false)] {
                ui.add_space(13.);
                if ui::sheet_choice(ui, ("schedule", on), label, self.enabled == Some(on)).clicked()
                {
                    self.enabled = Some(on);
                    return true;
                }
            }
        }
        if tab == Tab::All {
            for status in TaskStatus::ALL {
                ui.add_space(13.);
                if ui::sheet_choice(
                    ui,
                    ("status", status),
                    status.label(),
                    self.status == Some(status),
                )
                .clicked()
                {
                    self.status = Some(status);
                    return true;
                }
            }
            if self.devices(ui, reports) || self.projects(ui, rows) {
                return true;
            }
        }
        ui.add_space(13.);
        button(ui, Density::Touch, "Cancel", ButtonStyle::Link, true).clicked()
    }

    fn devices(&mut self, ui: &mut egui::Ui, reports: &[Report<'_>]) -> bool {
        if reports.is_empty() && self.device == Device::All {
            return false;
        }
        ui.add_space(13.);
        ui.label(egui::RichText::new("Device").font(theme::semibold(15.)));
        if ui::sheet_choice(ui, "any-device", "All devices", self.device == Device::All).clicked() {
            self.device = Device::All;
            return true;
        }
        if ui::sheet_choice(ui, "phone", "This phone", self.device == Device::Phone).clicked() {
            self.device = if self.device == Device::Phone {
                Device::All
            } else {
                Device::Phone
            };
            return true;
        }
        let mut ordered = reports.iter().collect::<Vec<_>>();
        ordered.sort_by_cached_key(|report| report.name.to_lowercase());
        for report in ordered {
            let selected = matches!(&self.device,Device::Remote(id,_) if id==report.device);
            if ui::sheet_choice(ui, ("device", report.device), report.name, selected).clicked() {
                self.device = if selected {
                    Device::All
                } else {
                    Device::Remote(report.device.into(), report.name.into())
                };
                return true;
            }
        }
        false
    }

    fn projects(&mut self, ui: &mut egui::Ui, rows: &[super::rows::Row]) -> bool {
        let projects: std::collections::BTreeMap<_, _> = rows
            .iter()
            .filter_map(|row| row.activity.project.as_ref())
            .map(|name| (name.to_lowercase(), name))
            .collect();
        if projects.is_empty() && self.project.is_none() {
            return false;
        }
        ui.add_space(13.);
        ui.label(egui::RichText::new("Project").font(theme::semibold(15.)));
        if ui::sheet_choice(ui, "any-project", "All projects", self.project.is_none()).clicked() {
            self.project = None;
            return true;
        }
        for (key, name) in projects {
            let selected = self.project.as_ref() == Some(&key);
            if ui::sheet_choice(ui, ("project", &key), name, selected).clicked() {
                self.project = (!selected).then_some(key);
                return true;
            }
        }
        false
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

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        reports: &[Report<'_>],
        tab: Tab,
        feeds: &Feeds,
        rows: &[super::rows::Row],
    ) -> bool {
        self.chips(ui, rows);
        let offline: Vec<_> = feeds.offline().collect();
        let mut refresh = false;
        if !offline.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!("Reconnecting to {}", offline.join(", ")));
                refresh = ui.link("Retry").clicked();
            });
        }
        if self.open {
            let dialog = ui::touch_sheet(
                ui.ctx(),
                ui.id().with(("task-filters", tab.label())),
                |ui| self.choices(ui, reports, tab, rows),
            );
            if dialog.inner || dialog.should_close() {
                self.open = false;
            }
        }
        refresh
    }
}
