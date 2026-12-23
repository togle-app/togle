//! Mobile reads each granted source independently. An agent tab selection
//! never scopes the group's Inbox or its calendar.
use super::{DeviceTasks, Operation, Phone, Update, inbox};
use anyhow::Result;
use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_reach::DeviceReader;
use togle_native_terminal::theme;
use togle_native_terminal::ui::{
    Density,
    assistant::setup,
    group::{Calendar, Feed},
    page::{ButtonStyle, button},
};
use togle_session::group_reports::{Page, Report};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ProjectPage {
    Tasks,
    Inbox,
    Meetings,
}
impl ProjectPage {
    pub(super) const ALL: [(Self, &'static str); 3] = [
        (Self::Tasks, "Tasks"),
        (Self::Inbox, "Inbox"),
        (Self::Meetings, "Meetings"),
    ];
    fn shared(self) -> Option<Page> {
        match self {
            Self::Inbox => Some(Page::Inbox),
            Self::Meetings => Some(Page::Meetings),
            Self::Tasks => None,
        }
    }
}
pub(super) type Project = ProjectPage;

impl Project {
    pub(super) fn page(&self) -> ProjectPage {
        *self
    }
}

#[derive(Default)]
pub(super) struct Services {
    pub(super) feed: Feed,
    pub(super) request: Option<String>,
    returning: bool,
}
impl Phone {
    pub(super) fn project_access(&self, now: Instant) -> [bool; 3] {
        // A user can open an empty group view to set up sharing. Reading
        // its contents still requires a current grant from each source.
        let paired = !self.devices.is_empty();
        let tasks = self.personal_tasks.is_some()
            || self
                .agents
                .fresh_reports(now)
                .any(|(_, report)| report.project_tasks);
        [tasks, paired, paired]
    }
    pub(super) fn open_services(&mut self, page: ProjectPage, returning: bool) {
        let Some(service) = page.shared() else { return };
        self.new_session = false;
        self.project = Some(page);
        self.services = Services::default();
        self.services.returning = returning;
        self.services.feed.open(service, &self.devices);
        self.inbox.close();
        self.meetings = Default::default();
        // Start with a known available source while other hosts reconnect.
        if let Some((id, _)) = self
            .agents
            .fresh_reports(Instant::now())
            .find(|(_, tasks)| match service {
                Page::Inbox => tasks.project_inbox,
                Page::Meetings => tasks.project_calendar,
            })
        {
            self.services.feed.refresh(Some(id));
        }
    }
    pub(super) fn project_result(
        &mut self,
        host: String,
        tasks: DeviceTasks,
        report: Option<Report>,
    ) {
        let Some(page) = self.project else { return };
        if page.shared().is_none() || page.shared() != self.services.feed.page() {
            return;
        }
        let can_prepare = tasks.agent_setup;
        self.agents.receive(&host, &tasks);
        if self.active.as_ref() == Some(&host) {
            self.apply_sessions(tasks)
        }
        if report.is_some() {
            log::info!(
                "Paired project {} loaded",
                ProjectPage::ALL[page as usize].1
            );
        }
        self.services
            .feed
            .received(&host, report, can_prepare, Instant::now());
    }
    pub(super) fn show_project(&mut self, ui: &mut egui::Ui) {
        let Some(page) = self.project else { return };
        let Some(source) = page.shared() else { return };
        let now = Instant::now();
        let ready = self.pending.is_none();
        let services = &mut self.services;
        let feed = &mut services.feed;
        let live = feed.available(now);
        let mut request_setup = None;
        let offer_setup = !feed.checking() && self.geni.available();
        if services.returning && (live || !feed.checking()) {
            services.returning = false;
            let label = if live {
                ProjectPage::ALL[page as usize].1
            } else {
                "Agents"
            };
            log::info!("Paired view checked after returning: {label}");
            if !live {
                self.project = None;
                self.services = Services::default();
                ui.ctx().request_repaint();
                return;
            }
        }
        if let Some(label) = feed.unavailable(now).next() {
            ui.weak(format!("Couldn’t refresh {label}. Checking again…"));
        }
        if !live {
            self.inbox.close();
            self.meetings.clear_selection();
            egui::Frame::NONE.inner_margin(egui::Margin::symmetric(9,10)).show(ui, |ui| {
                ui.label(egui::RichText::new(ProjectPage::ALL[page as usize].1).font(theme::display(32.)));
                ui.add_space(14.);
                if feed.checking() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak("Checking shared sources…");
                    });
                    return;
                }
                egui::ScrollArea::vertical().id_salt(("empty-shared-page", page as usize)).show(ui, |ui| {
                    let (title, permission) = match source {
                        Page::Inbox => ("See your updates in one place", "Inbox"),
                        Page::Meetings => ("Bring your calendars together", "calendar"),
                    };
                    ui.label(egui::RichText::new(title).font(theme::semibold(16.)));
                    ui.add_space(5.);
                    ui.weak(format!("No shared {permission} is available. Connect a computer or VPS and give this phone {permission} access in Devices."));
                    ui.add_space(16.);
                    if offer_setup {
                        if setup::suggest(ui, Density::Touch, source) {request_setup = Some(source.into());}
                        ui.add_space(5.);
                    }
                    if button(ui, Density::Touch, "Check again", ButtonStyle::Secondary, ready).clicked() {
                        feed.refresh(None);
                    }
                });
            });
        } else {
            match page {
                ProjectPage::Tasks => return,
                ProjectPage::Inbox => {
                    let report = feed.inbox(now);
                    match inbox::show(&mut self.inbox, ui, &report, ready, offer_setup) {
                        Some(inbox::Effect::Setup(suggestion)) => request_setup = Some(suggestion),
                        Some(inbox::Effect::Message(host, request)) => {
                            let background =
                                matches!(request.command, togle_session::InboxCommand::Read);
                            self.run(Operation::Inbox(host, request));
                            self.refresh_in_background = background && self.pending.is_some();
                            return;
                        }
                        None => {}
                    }
                }
                ProjectPage::Meetings => {
                    let calendar = Calendar::collect(feed.calendars(now));
                    match self.meetings.show(ui, &calendar, ready, offer_setup) {
                        Some(super::meetings::Effect::Setup(suggestion)) => {
                            request_setup = Some(suggestion)
                        }
                        Some(super::meetings::Effect::Prepare(host, meeting)) => {
                            log::info!("Paired meeting preparation requested");
                            self.run(Operation::PrepareMeeting(host, meeting));
                            return;
                        }
                        None => {}
                    }
                }
            }
        }
        if let Some(suggestion) = request_setup {
            self.select_tab(ui.ctx(), super::navigation::Tab::Geni);
            self.geni.suggest_service(suggestion);
            ui.ctx().request_repaint();
            return;
        }
        if ready && let Some(host) = feed.next(now, self.active.as_deref()).map(str::to_owned) {
            self.run(Operation::Project(host, page));
            self.refresh_in_background = self.pending.is_some();
        }
        ui.ctx()
            .request_repaint_after(Duration::from_millis(if self.services.feed.checking() {
                250
            } else {
                750
            }));
    }
}

pub(super) fn read_project(
    reader: &mut DeviceReader,
    host: String,
    page: ProjectPage,
) -> Result<Update> {
    let tasks = reader.poll_tasks(Instant::now() + Duration::from_secs(5))?;
    let report = match page {
        ProjectPage::Inbox if tasks.project_inbox => Some(Report::Inbox(reader.inbox()?)),
        ProjectPage::Meetings if tasks.project_calendar => {
            Some(Report::Meetings(reader.project_calendar()?))
        }
        _ => None,
    };
    Ok(Update::Project(host, tasks, report))
}
