//! Convert paired task snapshots and commands at the phone transport boundary.
use super::super::task_feeds::{Edit, Feeds};
use super::{Navigation, Report};
use eframe::egui;
pub(super) use paired::Schedules;
use togle_native_terminal::ui::schedule::paired;
use togle_session::schedules::remote::Request;

pub(super) fn show(
    schedules: &mut Schedules,
    ui: &mut egui::Ui,
    reports: &[&Report<'_>],
    query: &str,
    enabled: Option<bool>,
    feeds: &Feeds,
) -> Option<Navigation> {
    let rows = reports
        .iter()
        .map(|r| paired::Report {
            device: r.device,
            name: r.name,
            server: r.server,
            scheduled: &r.tasks.scheduled,
            schedule_setup: r.tasks.schedule_setup.as_ref(),
        })
        .collect::<Vec<_>>();
    let status = paired::Status {
        saving: feeds.saving(),
        checking: feeds.locating_hosts(),
        error: feeds.error.as_deref(),
        local: None,
    };
    let paired::Event::Change(host, request) =
        schedules.show(ui, &rows, query, enabled, &status)?
    else {
        return None;
    };
    let edit = match request {
        Request::Create(data) => Edit::Create(data),
        Request::Change(data) => Edit::Schedule(data),
        Request::Manage(data) => Edit::Manage(*data),
        Request::List | Request::Review { .. } => return None,
    };
    Some(Navigation::Change(host, edit))
}
