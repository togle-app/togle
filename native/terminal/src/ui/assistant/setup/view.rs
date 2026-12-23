//! The pages that set up one background check: the choice of a computer and
//! a profile, the review of that choice, and the guide for a new VPS.
use super::{Candidate, Change, Density, Host, Instant, Panel, Pick, Report, Service, State, Ui};
use crate::{
    theme::{palette, semibold},
    ui::{
        page::{
            self, ButtonStyle, Card, Field, Item, Page, SmallStyle, Tip, Words, button, segments,
            small_button,
        },
        paragraph,
    },
};
use egui::{Color32, Label, RichText};
use togle_session::service_agents::cadence;

/// What a press on these pages asks for.
enum Step {
    Pick(Pick),
    Review(Pick, String, Change),
    ShowAll,
    ChooseAgain,
    Service(Service),
    Refresh,
    Guide,
}

const fn role(host: &Host) -> &'static str {
    if host.server { "VPS" } else { "Computer" }
}

/// A device without an id is the one in the person's hands.
fn place(host: &Host) -> &str {
    if host.id.is_empty() {
        "this computer"
    } else {
        &host.name
    }
}

fn tinted(ui: &mut Ui, text: &str, color: Color32) {
    paragraph(ui, text, semibold(12.), color, 17.);
}

fn example(ui: &mut Ui, density: Density, label: &str, text: String, enabled: bool) {
    ui.add(Label::new(RichText::new(&text).monospace()).wrap());
    if small_button(ui, density, label, SmallStyle::Plain, enabled).clicked() {
        ui.ctx().copy_text(text);
    }
}

fn guide(ui: &mut Ui, density: Density, hosts: &[Host], alias: &mut String) {
    let servers: Vec<_> = hosts
        .iter()
        .filter(|host| host.server)
        .map(|host| host.name.as_str())
        .collect();
    if !servers.is_empty() {
        let known = format!("VPS in this group · {}", servers.join(", "));
        Words::Note.show(ui, density, known);
    }
    let title = |ui: &mut Ui, text: &str| {
        Words::Title.show(ui, density, text);
    };
    let body = |ui: &mut Ui, text: &str| {
        Words::Body.show(ui, density, text);
    };
    let note = |ui: &mut Ui, text: &str| {
        Words::Note.show(ui, density, text);
    };
    title(ui, "1. Install the worker");
    body(
        ui,
        match density {
            Density::Touch => {
                "Continue on your managing computer. This guide stays on your phone. It won’t open a window or start an installation on another device."
            }
            Density::Desktop => {
                "Use the managing computer and a Linux VPS you already trust over SSH."
            }
        },
    );
    note(
        ui,
        "Use the SSH alias from that computer. This field stays on this device. Keep passwords, keys and invitations out of Geni.",
    );
    Field::line("SSH alias", "my-vps", 128).show(ui, density, alias);
    let valid = togle_session::server_setup::valid_alias(alias);
    if !alias.is_empty() && !valid {
        Words::Problem.show(ui, density, "Enter one SSH alias, for example my-vps.");
    }
    let host = if valid { alias.as_str() } else { "my-vps" };
    body(
        ui,
        "Start the Dev stack in the Togle project. It installs the worker and keeps the server connected.",
    );
    let command = format!("npm run dev:live -- {host}");
    example(ui, density, "Copy Dev command", command, valid);
    title(ui, "2. Join your group");
    body(
        ui,
        "On the managing desktop that just opened, ask Geni to set up the VPS. Check the SSH destination, sign in through the private form, and approve only the expected server.",
    );
    note(
        ui,
        "If you only want to start the server watcher, use this command instead. Keep it running.",
    );
    let command = format!("npm run dev:watch -- {host}");
    example(ui, density, "Copy watcher command", command, valid);
    note(
        ui,
        "For manual pairing, open Devices in Settings and use the host CLI. Use device-code, device-verify and device-join. Pass the sign-in code and invitation through standard input.",
    );
    let command = format!("npm run dev:cli -- --host {host} devices");
    example(ui, density, "Copy device list command", command, valid);
    title(ui, "3. Choose what to share");
    body(
        ui,
        "On the managing desktop, open Share a VPS project. Choose a phone or this computer, check the project and select the views and controls it needs. Review the changes and apply them on the named VPS.",
    );
    note(
        ui,
        "Background checks use a signed-in CLI profile on the VPS. Agent setup and Ask Geni have separate permissions.",
    );
    note(
        ui,
        "To use the VPS for Geni, choose your phone and open Ask Geni on this VPS. Check the connection and allow the phone. Then choose the VPS in Ask Geni on your phone.",
    );
    title(ui, "4. Review the first check");
    body(
        ui,
        "Ask Geni to set up email or a calendar. Check the VPS, profile and time zone. Recurring checks start after the first successful account check.",
    );
}

/// One profile on one computer, before its first check or a change.
struct Review<'a> {
    density: Density,
    host: &'a Host,
    report: &'a Report,
    worker: &'a Candidate,
    geni: Option<&'a Host>,
}

impl Review<'_> {
    fn show(&self, ui: &mut Ui) -> Option<Change> {
        let (density, worker) = (self.density, self.worker);
        self.destination(ui);
        Words::Title.show(ui, density, &worker.name);
        if let Some(left) = worker.remaining {
            let left = format!("{left}% subscription allowance left");
            Words::Note.show(ui, density, left);
        }
        let service = self.report.service;
        let when = format!("{} · {}", cadence(service), self.report.timezone);
        Words::Body.show(ui, density, when);
        self.state(ui);
        if matches!(worker.state, State::Checking | State::ManagedElsewhere) {
            return None;
        }
        if !matches!(worker.state, State::Scheduled | State::Paused) {
            Words::Body.show(ui, density, match service {
                Service::Github => "The first check looks for pull requests awaiting your review and failed checks. Use a read-only GitHub connection.",
                Service::Calendar => "The first check reads upcoming dates from the primary calendar. Live audio and meeting participation stay off.",
                _ => "The first check looks for requests and deadlines. It doesn’t send messages or mark mail read.",
            });
            Words::Note.show(ui, density, "Uses the profile’s existing MCP connection and allowance. Recurring checks start only after a successful account check.");
        }
        if !worker.ready && worker.state != State::Scheduled {
            let wait = if self.report.reading {
                "Checking allowance…"
            } else {
                "This profile needs a current subscription reading and an idle agent."
            };
            Words::Note.show(ui, density, wait);
        }
        let id = (&self.host.id, &worker.offer);
        ui.push_id(id, |ui| self.actions(ui)).inner
    }

    fn destination(&self, ui: &mut Ui) {
        let (density, host) = (self.density, self.host);
        Card::Plain.show(ui, density, |ui| {
            let new = self.worker.state == State::Available;
            if new && host.server && self.worker.ready {
                let accent = palette(ui.visuals()).accent;
                tinted(ui, "Recommended · VPS", accent);
            }
            let name = place(host);
            Words::Title.show(ui, density, format!("Run on {name}"));
            let folder = format!("{} · {}", role(host), self.report.folder);
            Words::Note.show(ui, density, folder);
            if let Some(geni) = self.geni.filter(|geni| geni.id != host.id) {
                let split = format!(
                    "Only the check runs on {name}. Geni stays on {}.",
                    place(geni)
                );
                Words::Note.show(ui, density, split);
            }
        });
    }

    fn state(&self, ui: &mut Ui) {
        let density = self.density;
        let (tip, text) = match self.worker.state {
            State::Available => return,
            State::Checking => (Tip::Note, "Checking the service account…"),
            State::ManagedElsewhere => (
                Tip::Note,
                "Already connected. Manage this check from its original device.",
            ),
            State::Scheduled => {
                let good = palette(ui.visuals()).ok;
                tinted(ui, "Recurring checks are on", good);
                return;
            }
            State::Paused => (Tip::Note, "Recurring checks are off"),
            State::Reauthorize => (
                Tip::Warning,
                "Access changed. Checks remain off until you verify the original account again on this host.",
            ),
            State::NeedsAccess => (
                Tip::Warning,
                "Recurring checks are off. Check this profile’s service sign-in on the host before trying again.",
            ),
        };
        tip.show(ui, density, text);
    }

    fn actions(&self, ui: &mut Ui) -> Option<Change> {
        let (density, worker) = (self.density, self.worker);
        let mut chosen = None;
        if let Some(primary) = worker.primary() {
            let label = match primary {
                Change::Schedule if worker.state == State::Reauthorize => {
                    "Verify again and schedule"
                }
                Change::Schedule => "Check now and schedule",
                Change::Pause => "Pause checks",
                Change::Resume => "Resume checks",
                Change::CheckOnce => "Check now",
            };
            if button(ui, density, label, ButtonStyle::Primary, true).clicked() {
                chosen = Some(primary);
            }
        }
        if worker.allows(Change::CheckOnce) {
            let label = if worker.state == State::Available {
                "Check once"
            } else {
                "Check now"
            };
            if button(ui, density, label, ButtonStyle::Secondary, true).clicked() {
                chosen = Some(Change::CheckOnce);
            }
        }
        chosen
    }
}

const fn status(worker: &Candidate, server: bool) -> &'static str {
    match worker.state {
        State::Checking => "Check in progress",
        State::ManagedElsewhere => "Managed on another device",
        State::Scheduled => "Scheduled",
        State::Paused => "Paused",
        State::NeedsAccess => "Check sign-in",
        State::Reauthorize => "Verify access again",
        State::Available if !worker.ready => "Unavailable",
        State::Available if server => "Recommended · VPS",
        State::Available => "Available",
    }
}

impl Panel {
    pub(super) fn render(&mut self, ui: &mut Ui, density: Density, now: Instant, geni: &str) {
        let busy = self.writing();
        let view = (self.service.map(Service::key), self.guide, self.choosing);
        let page = Page {
            density,
            id: ui.id().with(("service-setup", view)),
            back: if self.guide && self.service.is_some() {
                "Back to setup"
            } else {
                "Back to Geni"
            },
            locked: busy,
            busy,
        };
        let (back, step) = page.show(ui, |ui| self.contents(ui, density, now, geni));
        if back {
            self.go_back();
            return;
        }
        match step {
            Some(Step::Pick(pick)) => {
                self.selection = Some(pick);
                self.status = None;
                self.choosing = false;
                self.completed = None;
            }
            Some(Step::Review(pick, offer, change)) => {
                self.review(pick, &offer, change, now);
            }
            Some(Step::ShowAll) => self.show_all(),
            Some(Step::ChooseAgain) => {
                self.selection = None;
                self.completed = None;
                self.show_all();
                self.status = None;
            }
            Some(Step::Service(service)) => self.choose_service(service),
            Some(Step::Refresh) => self.refresh(),
            Some(Step::Guide) => self.guide = true,
            None => {}
        }
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        density: Density,
        now: Instant,
        geni: &str,
    ) -> Option<Step> {
        let several = self.plan.len() > 1;
        let title = match self.service {
            _ if self.guide => "Set up a VPS".to_owned(),
            _ if several => "Background agents".to_owned(),
            Some(service) => format!("{} agent", service.label()),
            None => String::new(),
        };
        page::heading(ui, density, &title, None);
        if self.guide {
            guide(ui, density, &self.hosts, &mut self.alias);
            return None;
        }
        let mut step = None;
        if several && let Some(current) = self.service {
            Words::Note.show(ui, density, "Review each service separately.");
            let choices: Vec<_> = self.plan.iter().map(|item| (*item, item.label())).collect();
            let mut service = current;
            let free = !self.writing() && !self.waiting();
            let bar = ui.add_enabled_ui(free, |ui| segments(ui, density, &choices, &mut service));
            if bar.inner {
                step = Some(Step::Service(service));
            }
        }
        if let Some(status) = self.status.as_deref().or_else(|| self.confirmation(now)) {
            Words::Title.show(ui, density, status);
        }
        if self.writing() {
            Words::Note.show(ui, density, "Waiting for the host to confirm…");
            return None;
        }
        let chosen = match &self.selection {
            Some(pick) => self.reviewing(ui, density, now, geni, pick),
            None => self.choose(ui, density, now, geni),
        };
        let free = !self.waiting();
        page::actions(ui, density, |ui| {
            for (label, next) in [
                ("Refresh hosts", Step::Refresh),
                ("VPS setup guide", Step::Guide),
            ] {
                if small_button(ui, density, label, SmallStyle::Quiet, free).clicked() {
                    step = Some(next);
                }
            }
        });
        chosen.or(step)
    }

    fn reviewing(
        &self,
        ui: &mut Ui,
        density: Density,
        now: Instant,
        geni: &str,
        pick: &Pick,
    ) -> Option<Step> {
        let mut step = None;
        if let Some((host, report, worker)) = self.option(pick, now) {
            let review = Review {
                density,
                host,
                report,
                worker,
                geni: self.hosts.iter().find(|host| host.id == geni),
            };
            step = review
                .show(ui)
                .map(|change| Step::Review(pick.clone(), worker.offer.clone(), change));
        } else if self.waiting()
            || self
                .sources
                .get(&pick.id)
                .is_some_and(|source| source.at.is_none())
        {
            ui.spinner();
        } else {
            let gone = "This profile or its permission changed. Choose a current connection.";
            Tip::Warning.show(ui, density, gone);
        }
        let other = "Choose another host or profile";
        if button(ui, density, other, ButtonStyle::Link, true).clicked() {
            step = Some(Step::ChooseAgain);
        }
        step
    }

    fn choose(&self, ui: &mut Ui, density: Density, now: Instant, geni: &str) -> Option<Step> {
        let mut step = None;
        if let Some(name) = &self.preferred
            && !self.all_hosts
        {
            let asked = format!("Requested host · {}", name.label());
            Words::Note.show(ui, density, asked);
            let missing = !self
                .hosts
                .iter()
                .any(|host| self.requested_host(host, geni));
            if missing {
                let unknown = "No paired device matches that request. Check the name in Devices.";
                Tip::Warning.show(ui, density, unknown);
            }
            if button(ui, density, "Show all devices", ButtonStyle::Link, true).clicked() {
                return Some(Step::ShowAll);
            }
            if missing {
                return None;
            }
        }
        let checking = self.checking_hosts(geni);
        if checking {
            Words::Note.show(ui, density, "Checking available hosts…");
        }
        let mut found = false;
        for host in &self.hosts {
            let Some(source) = self.sources.get(&host.id) else {
                continue;
            };
            if !self.requested_host(host, geni) {
                continue;
            }
            let pressed = ui.push_id(&host.id, |ui| {
                page::section(ui, density, &host.name, None);
                let Some(report) = source.current(now) else {
                    let wait = source.failure.unwrap_or("Checking access…");
                    Words::Note.show(ui, density, wait);
                    return None;
                };
                found |= !report.choices.is_empty();
                profiles(ui, density, host, report)
            });
            step = pressed.inner.or(step);
        }
        if !found && !checking {
            self.nothing_shared(ui, density);
        }
        step
    }

    /// No computer shares a profile that can run this check.
    fn nothing_shared(&self, ui: &mut Ui, density: Density) {
        let (page, checks, command) = match self.service {
            Some(Service::Calendar) => ("calendar", "calendar", "device-calendar-agents"),
            Some(Service::Github) => ("Inbox", "GitHub", "device-github-agents"),
            _ => ("Inbox", "Email, Slack and Jira", "device-inbox-agents"),
        };
        let share = format!(
            "On the host, open Devices in Settings. Share the project {page} and allow setup of {checks} checks."
        );
        Tip::Note.show(ui, density, share);
        let server = format!(
            "For a watched VPS, choose Share a VPS project on the managing desktop. The manual VPS command is {command} with your device ID and on."
        );
        Words::Note.show(ui, density, server);
    }
}

fn profiles(ui: &mut Ui, density: Density, host: &Host, report: &Report) -> Option<Step> {
    let about = format!("{} · {} · {}", role(host), report.folder, report.timezone);
    Words::Small.show(ui, density, about);
    if report.reading {
        Words::Note.show(ui, density, "Checking allowance…");
    }
    if report.choices.is_empty() {
        Words::Note.show(ui, density, "Connect a Codex profile on this host.");
        return None;
    }
    let mut step = None;
    Card::Rows.show(ui, density, |ui| {
        for (index, worker) in report.choices.iter().enumerate() {
            let about = status(worker, host.server);
            let row = Item::new(&worker.name, about).divided(index > 0);
            let response = ui.push_id(&worker.key, |ui| row.show(ui, density, true));
            if response.inner.clicked() {
                step = Some(Step::Pick(Pick {
                    id: host.id.clone(),
                    worker: worker.key.clone(),
                }));
            }
        }
    });
    step
}
