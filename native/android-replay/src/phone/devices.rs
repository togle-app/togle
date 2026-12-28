//! The page of the computers and of this phone.
use super::{Phone, ProjectPage, navigation::Tab, phone_name, settings::Whose, task_list};
use eframe::egui::{Context, Ui};
use std::time::Instant;
use togle_native_terminal::{
    pages::{
        computers::Computer,
        devices::{Devices, DevicesAction, Machine, access, devices},
    },
    view,
};
use togle_session::Service;

/// The key of this phone on the page.
const THIS: &str = "phone";
const READERS: &str = "Which agents handle my inbox and calendar?";

impl Phone {
    pub(super) fn show_devices(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        let mut computers = self.computers(now);
        if let Some(front) = &self.device_in_front {
            // The others keep their order behind it.
            computers.sort_by_key(|computer| computer.key() != *front);
        }
        let p = view::colors(ui);
        let machines = computers.iter().map(|computer| {
            let mut machine = Machine::of(p, computer);
            if self.agents.list_timed_out(&computer.key()) {
                machine.absent = Some("No reply");
            }
            if let Some(help) = self.connection_help(&computer.key(), now) {
                machine.impact = Some(help.to_owned());
            }
            machine
        });
        let page = Devices {
            machines: machines.chain([self.this_phone(&computers)]).collect(),
            narrow: true,
            phone: true,
        };
        let room = ui.available_rect_before_wrap();
        let seen = view::show(ui, room, devices(p, &page, room.width()));
        for action in seen.actions {
            self.follow_devices(&ctx, &computers, action);
        }
    }

    /// This phone, with what each computer lets it do.
    fn this_phone(&self, computers: &[Computer]) -> Machine {
        let grants = self.devices.iter().filter_map(|(id, _)| {
            let report = self.agents.last_report(id)?;
            let name = self.agents.host(id).name;
            if let Some(rights) = &report.access {
                let reads = rights.chat || rights.project_tasks;
                return Some(access(name, rights.terminal, reads));
            }
            let terminal = report.tasks.iter().any(|row| row.remote_terminal);
            let reads = report.project_tasks || report.tasks.iter().any(|row| row.can_read);
            // Without a session nobody can tell.
            let known = terminal || reads || !report.tasks.is_empty();
            known.then(|| access(name, terminal, reads))
        });
        // It is online while it reaches one of them.
        let online = match computers.iter().any(|one| one.online) {
            false if computers.iter().any(|one| one.connects) => None,
            online => Some(online),
        };
        let name = phone_name().to_owned();
        let mut own = Machine::phone(THIS.into(), name, online, grants.collect());
        own.system = if cfg!(target_os = "ios") {
            "iPhone"
        } else {
            "Android"
        }
        .into();
        own
    }

    fn follow_devices(&mut self, ctx: &Context, computers: &[Computer], action: DevicesAction) {
        ctx.request_repaint();
        match action {
            DevicesAction::Usage => self.open_usage(),
            DevicesAction::Manage(key) if key == THIS => self.open_access(Whose::Phone),
            DevicesAction::Manage(key) => self.open_access(Whose::Computer(key)),
            DevicesAction::Add => self.add_device(),
            DevicesAction::Pair => self.replacing_group = true,
            DevicesAction::Account(key, index) => {
                let computer = computers.iter().find(|computer| computer.key() == key);
                let account = computer.and_then(|computer| computer.accounts.get(index));
                self.open_page(match account.map(|(service, _)| *service) {
                    Some(Service::Calendar) => ProjectPage::Meetings,
                    _ => ProjectPage::Inbox,
                });
            }
            DevicesAction::Routine(key, _) => {
                let name = self.agents.host(&key).name.to_owned();
                let tab = task_list::Tab::Scheduled;
                let personal = self.personal_tasks.as_ref();
                task_list::open_shared_tab(ctx, personal, tab, &key, &name);
                self.open_page(ProjectPage::Tasks);
            }
            DevicesAction::Session(key) => self.open_session(ctx, computers, &key),
            DevicesAction::Agents => {
                self.ask_geni(ctx, READERS.into());
            }
            DevicesAction::Sessions => self.select_tab(ctx, Tab::Agents),
            DevicesAction::Geni => self.select_tab(ctx, Tab::Geni),
        }
    }
}
