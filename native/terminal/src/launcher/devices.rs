//! The page of the computers and phones that belong together.
use super::{Launcher, Page, SettingsSection};
use eframe::egui;
use togle_native_terminal::{
    pages::devices::{Devices, DevicesAction, Machine, access, devices},
    view,
};
use togle_session::{PairedPhone, Service};

impl Launcher {
    pub(super) fn show_devices(&mut self, ctx: &egui::Context) {
        self.refresh_sessions(ctx);
        self.tasks.refresh(ctx, &mut self.client);
        self.devices.refresh(ctx, &mut self.client);
        let mut computers = self.computers();
        let schedules = self.tasks.schedules(ctx, &mut self.client);
        let (reached, routines) = (schedules.reached(), schedules.routines());
        let mut here = String::new();
        if let Some(own) = computers.iter_mut().find(|one| one.device.is_none()) {
            let accounts = reached.into_iter();
            own.accounts = accounts.map(|row| (row.service, row.words)).collect();
            own.routines = routines.iter().map(|row| row.words.clone()).collect();
            here.clone_from(&own.name);
            if let Some(part) = self.devices.part() {
                own.system = part.to_owned();
            }
        }
        if let Some(front) = &self.device_in_front {
            // The others keep their order behind it.
            computers.sort_by_key(|computer| computer.key() != *front);
        }
        let p = togle_native_terminal::theme::palette(&ctx.style().visuals);
        self.follow_access();
        let paused = self.devices.blocked();
        let phones = self.paired.phones().iter();
        let pending = self.devices.pending_phone().map(|(device, name)| {
            Machine::absent_phone(format!("phone/{device}"), name.to_owned(), "Pending")
        });
        let machines = computers
            .iter()
            .map(|computer| {
                let reached = computer.online && !computer.connects;
                let machine = Machine::of(p, computer);
                if paused && computer.device.is_some() && !reached {
                    machine.paused()
                } else {
                    machine
                }
            })
            .chain(phones.map(|one| phone(one, &here, paused)))
            .chain(pending);
        let page = Devices {
            machines: machines.collect(),
            narrow: view::narrow(ctx),
            phone: false,
        };
        let seen = view::page(ctx, |ui| {
            let rect = ui.max_rect();
            view::show(ui, rect, devices(p, &page, rect.width()))
        });
        for action in seen.actions {
            ctx.request_repaint();
            match action {
                DevicesAction::Usage => self.open_settings(ctx, SettingsSection::Usage),
                DevicesAction::Manage(key) => {
                    let computer = computers.iter().find(|computer| computer.key() == key);
                    let device = match computer {
                        Some(computer) => computer.device.clone(),
                        None => key.strip_prefix("phone/").map(str::to_owned),
                    };
                    self.open_device_settings(ctx, device);
                }
                DevicesAction::Account(key, index) => {
                    let computer = computers.iter().find(|computer| computer.key() == key);
                    let account = computer.and_then(|computer| computer.accounts.get(index));
                    self.page = match account.map(|(service, _)| *service) {
                        Some(Service::Calendar) => Page::Meetings,
                        _ => Page::Inbox,
                    };
                }
                DevicesAction::Routine(_, index) => {
                    if let Some(routine) = routines.get(index) {
                        self.tasks.reveal_schedule(routine.job);
                    }
                    self.page = Page::Tasks;
                }
                DevicesAction::Session(key) => {
                    let mut agents = computers.iter().flat_map(|computer| &computer.agents);
                    if let Some(agent) = agents.find(|agent| agent.place.name() == key) {
                        self.enter_place(ctx, agent.place.clone());
                    }
                }
                DevicesAction::Agents => {
                    let words = "Which agents handle my inbox and calendar?";
                    self.geni.ask(words.into());
                }
                // Only a phone offers to pair itself.
                DevicesAction::Add | DevicesAction::Pair => self.add_device(ctx),
                DevicesAction::Sessions => self.browse_sessions(ctx),
                DevicesAction::Geni => self.geni.open = true,
            }
        }
    }
}

/// `paused` says that Togle connects no devices for this account now.
fn phone(one: &PairedPhone, computer: &str, paused: bool) -> Machine {
    let (key, name) = (format!("phone/{}", one.device), one.name.clone());
    let reads = one.project_tasks || one.chat;
    let access = vec![access(computer, one.terminal, reads)];
    let machine = Machine::phone(key, name, one.online, access);
    if paused && one.online != Some(true) {
        machine.paused()
    } else {
        machine
    }
}
