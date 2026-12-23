//! Setting up a background agent. Inbox and Calendars have the same form.
use crate::jobs::account_name;
use eframe::egui;
use std::path::PathBuf;
use togle_native_terminal::ui::{
    Density,
    page::{ButtonStyle, Select, Toggle, Words, actions, button, segments},
};
use togle_session::{Action, AgentProfile, Service};

const DESKTOP: Density = Density::Desktop;

pub(super) struct ConnectionDraft {
    pub service: Service,
    pub profile: String,
    pub recurring: bool,
}

pub(super) enum Connect {
    Check(Box<Action>),
    /// No agent can do it yet.
    Profiles,
    Cancel,
}

#[derive(Clone, Copy)]
pub(super) struct Form<'a> {
    pub workers: &'a [&'a AgentProfile],
    pub folder: &'a str,
    pub timezone: &'a str,
}

impl ConnectionDraft {
    pub fn new(service: Service) -> Self {
        Self {
            service,
            profile: String::new(),
            recurring: false,
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, form: Form<'_>) -> Option<Connect> {
        let calendar = self.service == Service::Calendar;
        if self.profile.is_empty()
            && let [worker] = form.workers
        {
            self.profile = worker.schedule_key();
        }
        if calendar {
            Words::Title.show(ui, DESKTOP, "Use an agent’s calendar");
            Words::Note.show(ui, DESKTOP, "Read the next 7 days through a profile with calendar MCP access. Each check uses that profile’s allowance.");
        } else {
            let services = Service::INBOX.map(|service| (service, service.label()));
            segments(ui, DESKTOP, &services, &mut self.service);
            let text = "Use a profile with an authorized MCP connection.";
            Words::Note.show(ui, DESKTOP, text);
        }
        if form.workers.is_empty() {
            return answer(ui, "Set up an agent profile", true, || Connect::Profiles);
        }
        let known = self.choose(ui, form.workers);
        self.repeat(ui, form.timezone);
        let words = if calendar {
            "Check calendar"
        } else {
            "Connect and check"
        };
        answer(ui, words, known, || {
            Connect::Check(Box::new(Action::ConnectService {
                service: self.service,
                profile: self.profile.clone(),
                folder: PathBuf::from(form.folder),
                recurring: self.recurring,
            }))
        })
    }

    /// Returns whether an agent is chosen.
    fn choose(&mut self, ui: &mut egui::Ui, workers: &[&AgentProfile]) -> bool {
        let names: Vec<_> = workers.iter().map(|worker| account_name(worker)).collect();
        let place = |key: &str| workers.iter().position(|w| w.schedule_key() == key);
        let mut chosen = place(&self.profile);
        let mut choices: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(index, name)| (Some(index), name.as_str()))
            .collect();
        if chosen.is_none() {
            choices.insert(0, (None, "Choose a profile"));
        }
        let select = Select {
            label: "Profile",
            choices: &choices,
        };
        if select.show(ui, DESKTOP, &mut chosen)
            && let Some(worker) = chosen.and_then(|index| workers.get(index))
        {
            self.profile = worker.schedule_key();
        }
        chosen.is_some()
    }

    fn repeat(&mut self, ui: &mut egui::Ui, timezone: &str) {
        let able = AgentProfile::supports_recurring_checks(&self.profile);
        if !able {
            self.recurring = false;
        }
        if !able && !self.profile.is_empty() {
            Words::Note.show(
                ui,
                DESKTOP,
                "One-time check. Automatic checks need a Codex profile with verified allowance.",
            );
            return;
        }
        let title = if self.service == Service::Calendar {
            "Check every 30 minutes after setup"
        } else {
            "Check at 9:00 on weekdays after setup"
        };
        let detail = format!("{timezone} · Uses the profile’s configured model and billing");
        let toggle = Toggle {
            title,
            detail: &detail,
            on: self.recurring,
        };
        if toggle.show(ui, DESKTOP, able) {
            self.recurring = !self.recurring;
        }
    }
}

fn answer(
    ui: &mut egui::Ui,
    words: &str,
    enabled: bool,
    confirm: impl FnOnce() -> Connect,
) -> Option<Connect> {
    actions(ui, DESKTOP, |ui| {
        let main = button(ui, DESKTOP, words, ButtonStyle::Primary, enabled);
        let cancel = button(ui, DESKTOP, "Cancel", ButtonStyle::Secondary, true);
        if main.clicked() {
            Some(confirm())
        } else {
            cancel.clicked().then_some(Connect::Cancel)
        }
    })
}
