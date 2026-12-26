//! The selected Geni always stays local to this desktop. A separate,
//! scoped service ticket addresses one paired host and one review.
mod draw;
mod enrollment;
mod servers;
mod sharing;
mod transport;
mod watcher;
use super::{Action, Client, Density, Geni, Reply, assistant};
use crate::devices::PairedSessions;
use crate::launcher::refresh::{self, Errand};
use assistant::setup::{Host, Query};
use eframe::egui;
pub(super) use enrollment::Enrollment;
pub(super) use servers::Servers;
use togle_native_terminal::ui::page::Page;
use togle_session::group_reports::{Request, Response};

const DESKTOP: Density = Density::Desktop;

impl Geni {
    pub(super) fn poll_setup(&mut self, client: &mut Client) {
        self.answered_here(client);
        let Some((id, query)) = self.setup_ticket.take() else {
            return;
        };
        let answer = match refresh::call(client, Action::DeviceRead { ticket: id }) {
            Ok(Reply::DeviceReadPending) => {
                self.setup_ticket = Some((id, query));
                return;
            }
            Ok(Reply::PairedService {
                device,
                scope,
                response: Response::Agent(result),
            }) if device == query.host.id && scope == query.host.scope => Some(result),
            _ => None,
        };
        self.service_setup.receive(&query, answer);
    }

    /// The answer of this computer to a check of its own.
    fn answered_here(&mut self, client: &Client) {
        let sent = self.setup_sent.as_ref();
        let Some(reply) = sent.and_then(|(sent, _)| sent.take(client)) else {
            return;
        };
        let answer = match reply {
            Ok(Reply::ServiceAgent(result)) => Some(result),
            _ => None,
        };
        if let Some((_, query)) = self.setup_sent.take() {
            self.service_setup.receive(&query, answer);
        }
    }

    pub(super) fn show_setup(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        devices: &PairedSessions,
        folder: &str,
        connected: bool,
    ) {
        if self.service_setup.guide_open() && connected && self.servers.launcher().is_some() {
            let waiting = self.enrollment.pending();
            let page = Page {
                density: DESKTOP,
                id: ui.id().with("vps-setup"),
                back: if self.service_setup.standalone_guide() {
                    "Back to Ask Geni"
                } else {
                    "Back to setup"
                },
                locked: waiting,
                busy: waiting,
            };
            let (enrollment, servers) = (&mut self.enrollment, &mut self.servers);
            let (back, left) = page.show(ui, |ui| enrollment.show(ui, client, servers));
            if left || back && self.enrollment.may_leave() {
                self.enrollment.clear();
                self.service_setup.go_back();
            }
            return;
        }
        self.enrollment.clear();
        let mut hosts = vec![Host::local(folder)];
        if client.supports_paired_services() {
            hosts.extend(devices.worker_hosts().map(|(host, scope)| Host {
                id: host.device.clone(),
                name: host.name.clone(),
                server: host.server,
                scope: scope.into(),
            }));
        }
        self.service_setup.roster(hosts);
        let idle = self.setup_ticket.is_none() && self.setup_sent.is_none();
        let Some(query) = self.service_setup.show(ui, DESKTOP, "", connected, idle) else {
            return;
        };
        self.start_setup(client, query);
    }
    fn start_setup(&mut self, client: &mut Client, query: Query) {
        let request = query.request.clone();
        let host = &query.host;
        if host.id.is_empty() {
            let folder = host.scope.clone().into();
            let check = Errand::start(client, Action::ServiceAgent { folder, request });
            self.setup_sent = Some((check, query));
            self.answered_here(client);
            return;
        }
        let action = Action::StartPairedService {
            device: host.id.clone(),
            scope: host.scope.clone(),
            request: Request::Agent(request),
        };
        let reply = refresh::change(client, action);
        if let Ok(Reply::DeviceReadTicket(id)) = reply {
            self.setup_ticket = Some((id, query));
        } else {
            self.service_setup.failed();
        }
    }
}
