//! The pages that set up one background check: the choice of a computer and
//! a profile, the review of that choice, and the guide for a new VPS.
use super::{
    Candidate, Change, Density, Host, Instant, Panel, Pick, Report, Service, State, Ui, offers_cli,
};
use crate::{
    pages::{
        limits::Limits,
        settings::{Act, Block, Button, Line, Mark, Part, Row, Seg, show_parts},
    },
    ui::{Symbol, asked::code, host_symbol, next_key, page::Page},
    view::{self, *},
};
use std::hash::Hash;
use togle_session::{Provider, github::source, service_agents::cadence};

/// What a press on these pages asks for.
#[derive(Clone)]
enum Step {
    Pick(Pick),
    Review(Pick, String, Change),
    ShowAll,
    ChooseAgain,
    Service(Service),
    Refresh,
    Guide,
    /// Copies the command of the installer.
    Copy,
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

/// Shows parts that nobody can press.
fn say(ui: &mut Ui, parts: Vec<Part<'_, ()>>) {
    if parts.is_empty() {
        return;
    }
    let key = next_key(ui);
    show_parts(ui, key, parts);
}

/// `key` tells these buttons from the others on the page.
fn buttons<K: Clone>(ui: &mut Ui, key: impl Hash, buttons: Vec<Button<K>>) -> Option<K> {
    let row = Part::Line(Line::Buttons(buttons));
    show_parts(ui, key, vec![row]).into_iter().next()
}

fn title<'a>(words: impl Into<String>, below: &str) -> Part<'a, ()> {
    Part::Title(words.into(), below.to_owned())
}

fn note<'a>(words: impl Into<String>) -> Part<'a, ()> {
    Part::Line(Line::Small(words.into()))
}

fn warning<'a>(words: impl Into<String>) -> Part<'a, ()> {
    Part::Line(Line::Warning(words.into()))
}

/// Something that goes on now.
fn working<'a>(ui: &Ui, words: &str) -> Part<'a, ()> {
    let p = view::colors(ui);
    let mark = state_mark(p, view::State::Working, 17., 0.);
    let line = row().gap(9.).px(13.5).line(1.5).ink(p.body).kid(mark);
    Part::Own(line.kid_if(!words.is_empty(), || text(words).min_w(0.)))
}

/// The installer of the background host, for a server without a desktop.
const INSTALL: &str = "curl -fsSL https://togle.app/beta/install.sh | sh -s -- --headless";

/// How a server joins the group. A phone never installs anything. A desktop
/// that starts Togle Dev shows its private form instead of this page.
fn guide(ui: &mut Ui, density: Density, hosts: &[Host]) -> Option<Step> {
    let servers: Vec<_> = hosts
        .iter()
        .filter(|host| host.server)
        .map(|host| host.name.as_str())
        .collect();
    if !servers.is_empty() {
        let known = format!("VPS in this group · {}", servers.join(", "));
        say(ui, vec![note(known)]);
    }
    let copies = match density {
        Density::Touch => {
            say(
                ui,
                vec![
                    title(
                        "Set it up on your computer",
                        "Open Togle on the managing computer and ask Geni there: “Help me set up Togle on my VPS”. Geni asks for the SSH name, installs Togle on the server and adds it to your group.",
                    ),
                    note("Your phone shows the VPS as soon as it joins."),
                ],
            );
            None
        }
        Density::Desktop => install(ui),
    };
    say(
        ui,
        vec![
            title(
                "Choose what to share",
                "On the managing computer, choose which views and controls your phone and that computer get for a project on the VPS. Every change is confirmed there.",
            ),
            note(
                "Background checks use a signed-in CLI profile on the VPS. Agent setup and Ask Geni have separate permissions.",
            ),
            title(
                "Start the first check",
                "Ask Geni to set up email or a calendar. Check the VPS, profile and time zone. Recurring checks start after the first successful account check.",
            ),
        ],
    );
    copies
}

fn install(ui: &mut Ui) -> Option<Step> {
    say(
        ui,
        vec![title(
            "Install Togle on the server",
            "Sign in to your Linux server as the user who will run the agents, and run this command. It checks the signed release and starts Togle in the background.",
        )],
    );
    let command = code(view::colors(ui), INSTALL).mb(12.);
    let copy = Button::new(Look::Outline, "Copy command", Step::Copy).symbol(Symbol::Copy);
    let block = Block::default()
        .line(Line::Own(command))
        .line(Line::Buttons(vec![copy]));
    let pressed = show_parts(ui, "install", vec![block.into()]);
    say(
        ui,
        vec![
            title(
                "Add it to your group",
                "The installer asks for the email of your Togle account and the code sent to it. Then open Devices & access in Settings here, create an invitation and paste it in the server’s terminal. Approve the server on this computer.",
            ),
            note("Keep the code, the invitation, passwords and keys out of Geni."),
        ],
    );
    pressed.into_iter().next()
}

/// One profile on one computer, before its first check or a change.
struct Review<'a> {
    host: &'a Host,
    report: &'a Report,
    worker: &'a Candidate,
    geni: Option<&'a Host>,
}

impl Review<'_> {
    fn show(&self, ui: &mut Ui) -> Option<Change> {
        let worker = self.worker;
        let mut parts = self.about(ui);
        parts.extend(self.state(ui));
        if matches!(worker.state, State::Checking | State::ManagedElsewhere) {
            say(ui, parts);
            return None;
        }
        if !matches!(worker.state, State::Scheduled | State::Paused) {
            parts.extend(self.first_check());
        }
        if !worker.ready && worker.state != State::Scheduled {
            parts.push(note(if self.report.reading {
                "Checking allowance…"
            } else {
                "This profile needs a current subscription reading and an idle agent."
            }));
        }
        say(ui, parts);
        let id = (&self.host.id, &worker.offer);
        ui.push_id(id, |ui| self.actions(ui)).inner
    }

    /// Where the check runs, as whom and when.
    fn about(&self, ui: &Ui) -> Vec<Part<'static, ()>> {
        let (host, worker) = (self.host, self.worker);
        let name = place(host);
        let mut parts: Vec<Part<'static, ()>> = Vec::new();
        let new = worker.state == State::Available;
        if new && host.server && worker.ready && !offers_cli(self.report) {
            let accent = view::colors(ui).accent;
            let best = text("Recommended · VPS").font(12., 610).ink(accent);
            parts.push(Part::Own(best));
        }
        let folder = format!("{} · {}", role(host), self.report.folder);
        let left = match worker.remaining {
            Some(left) => format!("{left}% subscription allowance left"),
            None if worker.ready => "Usage private".to_owned(),
            None => String::new(),
        };
        let when = format!(
            "{} · {}",
            cadence(self.report.service),
            self.report.timezone
        );
        let row = |symbol, title: String| Row::new(title).mark(Mark::Symbol(symbol));
        let mut block: Block<'static, ()> = Block::default()
            .line(row(host_symbol(host.server), format!("Run on {name}")).note(folder))
            .line(row(Symbol::Bot, worker.profile().to_owned()).note(left));
        if let Some(repository) = &worker.github {
            block = block.line(row(Symbol::Github, source(name, repository)));
        }
        parts.push(block.line(row(Symbol::Clock, when)).into());
        if let Some(geni) = self.geni.filter(|geni| geni.id != host.id) {
            let split = format!(
                "Only the check runs on {name}. Geni stays on {}.",
                place(geni)
            );
            parts.push(Part::Note(Symbol::Info, split));
        }
        parts
    }

    /// What the first check does and what it uses.
    fn first_check(&self) -> Vec<Part<'static, ()>> {
        let worker = self.worker;
        let does = match self.report.service {
            Service::Github => {
                "The first check looks for pull requests awaiting your review and failed checks."
            }
            Service::Calendar => {
                "The first check reads upcoming dates from the primary calendar. Live audio and meeting participation stay off."
            }
            _ => {
                "The first check looks for requests and deadlines. It doesn’t send messages or mark mail read."
            }
        };
        let uses = if worker.github.is_some() {
            "Uses the profile’s allowance and the sign-in of GitHub CLI there."
        } else {
            "Uses the profile’s existing MCP connection and allowance."
        };
        let uses = format!("{uses} Recurring checks start only after a successful account check.");
        let mut parts = vec![Part::About(does.to_owned()), note(uses)];
        parts.extend(self.limits());
        let cli = self.report.cli.filter(|_| worker.github.is_none());
        parts.extend(cli.and_then(|cli| cli.words(place(self.host))).map(note));
        parts
    }

    /// What the agent gets in a check, before anybody starts one.
    fn limits(&self) -> Vec<Part<'static, ()>> {
        let limits = if self.worker.github.is_some() {
            Limits::through_github()
        } else if self.report.tools.is_some() {
            Limits::of(Provider::Codex, [self.report.service], true)
        } else {
            Limits {
                words: format!(
                    "Togle on {} is older and doesn’t limit the agent. In a check it can use every tool of its profile. Update Togle there first.",
                    place(self.host)
                ),
                held: false,
                tools: Vec::new(),
            }
        };
        if !limits.held {
            return vec![warning(limits.words)];
        }
        let mut parts = vec![Part::About(limits.words)];
        // The computer of the check names what it lets through.
        if let Some(tools) = self
            .report
            .tools
            .as_ref()
            .filter(|_| self.worker.github.is_none())
        {
            let service = self.report.service.label();
            parts.push(note(format!("{service} tools: {}", tools.join(", "))));
        }
        parts
    }

    fn state(&self, ui: &Ui) -> Option<Part<'static, ()>> {
        let quiet = |words: &str| Part::Note(Symbol::Info, words.to_owned());
        Some(match self.worker.state {
            State::Available => return None,
            State::Checking => working(ui, "Checking the service account…"),
            State::ManagedElsewhere => {
                quiet("Already connected. Manage this check from its original device.")
            }
            State::Scheduled => {
                let good = row().gap(8.).px(13.5).line(1.5).weight(580);
                let words = text("Recurring checks are on").min_w(0.);
                Part::Own(
                    good.ink(view::colors(ui).ok)
                        .kids([icon(Symbol::Check, 16.), words]),
                )
            }
            State::Paused => quiet("Recurring checks are off"),
            State::Reauthorize => warning(
                "Access changed. Checks remain off until you verify the original account again on that computer.",
            ),
            State::NeedsAccess => warning(
                "Recurring checks are off. Check this profile’s sign-in on the computer before trying again.",
            ),
        })
    }

    fn actions(&self, ui: &mut Ui) -> Option<Change> {
        let worker = self.worker;
        let mut ways = Vec::new();
        if let Some(primary) = worker.primary() {
            let label = match primary {
                Change::Schedule if worker.state == State::Reauthorize => {
                    "Verify again and schedule"
                }
                Change::Schedule => "Check now and schedule",
                Change::Pause => "Pause checks",
                Change::Resume => "Resume checks",
                Change::Remove => "Remove agent",
                Change::CheckOnce => "Check now",
            };
            ways.push(Button::new(Look::Primary, label, primary));
        }
        if worker.allows(Change::CheckOnce) {
            let label = if worker.state == State::Available {
                "Check once"
            } else {
                "Check now"
            };
            ways.push(Button::new(Look::Outline, label, Change::CheckOnce));
        }
        if ways.is_empty() {
            return None;
        }
        buttons(ui, "actions", ways)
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
            Some(Step::Copy) => ui.ctx().copy_text(INSTALL.to_owned()),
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
        let named = match self.service {
            _ if self.guide => "Set up a VPS".to_owned(),
            _ if several => "Background agents".to_owned(),
            Some(service) => format!("{} agent", service.label()),
            None => String::new(),
        };
        ui.spacing_mut().item_spacing.y = 17.;
        let heading = h2(view::colors(ui), named);
        say(ui, vec![Part::Own(heading)]);
        if self.guide {
            return guide(ui, density, &self.hosts);
        }
        let mut step = None;
        if several && let Some(current) = self.service {
            say(ui, vec![note("Review each service separately.")]);
            let options = self.plan.iter().map(|item| {
                let name = item.label().to_owned();
                (name, None, Step::Service(*item))
            });
            let services = Seg {
                label: "Service".to_owned(),
                chosen: self
                    .plan
                    .iter()
                    .position(|item| *item == current)
                    .unwrap_or_default(),
                options: options.collect(),
            };
            let free = !self.writing() && !self.waiting();
            let pressed = ui.add_enabled_ui(free, |ui| {
                show_parts(ui, "services", vec![Part::Seg(services)])
            });
            let other =
                |step: &Step| !matches!(step, Step::Service(service) if *service == current);
            step = pressed.inner.into_iter().find(other);
        }
        if let Some(status) = self.status.as_deref().or_else(|| self.confirmation(now)) {
            say(ui, vec![title(status, "")]);
        }
        if self.writing() {
            let words = "Waiting for the computer to confirm…";
            let line = working(ui, words);
            say(ui, vec![line]);
            return None;
        }
        let chosen = match &self.selection {
            Some(pick) => self.reviewing(ui, now, geni, pick),
            None => self.choose(ui, now, geni),
        };
        let free = !self.waiting();
        let more = |label: &str, next: Step| Button::new(Look::Text, label, next).when(free);
        let more = vec![
            more("Refresh hosts", Step::Refresh),
            more("VPS setup guide", Step::Guide),
        ];
        step = buttons(ui, "more", more).or(step);
        chosen.or(step)
    }

    fn reviewing(&self, ui: &mut Ui, now: Instant, geni: &str, pick: &Pick) -> Option<Step> {
        let mut step = None;
        if let Some((host, report, worker)) = self.option(pick, now) {
            let review = Review {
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
            let line = working(ui, "");
            say(ui, vec![line]);
        } else {
            let gone = "This profile or its permission changed. Choose a current connection.";
            say(ui, vec![warning(gone)]);
        }
        let other = "Choose another computer or profile";
        let other = Button::new(Look::Text, other, Step::ChooseAgain);
        buttons(ui, "other", vec![other]).or(step)
    }

    fn choose(&self, ui: &mut Ui, now: Instant, geni: &str) -> Option<Step> {
        let mut step = None;
        if let Some(name) = &self.preferred
            && !self.all_hosts
        {
            let mut parts = vec![note(format!("Requested computer · {}", name.label()))];
            let missing = !self
                .hosts
                .iter()
                .any(|host| self.requested_host(host, geni));
            if missing {
                parts.push(warning(
                    "No paired device matches that request. Check the name in Devices.",
                ));
            }
            say(ui, parts);
            let all = Button::new(Look::Text, "Show all devices", Step::ShowAll);
            let all = buttons(ui, "all-devices", vec![all]);
            if all.is_some() || missing {
                return all;
            }
        }
        let checking = self.checking_hosts(geni);
        if checking {
            say(ui, vec![note("Checking available hosts…")]);
        }
        let mut found = false;
        for host in &self.hosts {
            let Some(source) = self.sources.get(&host.id) else {
                continue;
            };
            if !self.requested_host(host, geni) {
                continue;
            }
            let block = match source.current(now) {
                Some(report) => {
                    found |= !report.choices.is_empty();
                    profiles(ui, host, report)
                }
                None => {
                    let wait = source.failure.unwrap_or("Checking access…");
                    Block::new(&host.name).line(Line::Small(wait.to_owned()))
                }
            };
            let pressed = ui.push_id(&host.id, |ui| {
                show_parts(ui, "profiles", vec![block.into()])
            });
            step = pressed.inner.into_iter().next().or(step);
        }
        if !found && !checking {
            self.nothing_shared(ui);
        }
        step
    }

    /// No computer shares a profile that can run this check.
    fn nothing_shared(&self, ui: &mut Ui) {
        let (page, checks) = match self.service {
            Some(Service::Calendar) => ("Calendar", "calendar"),
            Some(Service::Github) => ("Inbox", "GitHub"),
            _ => ("Inbox", "Email, Slack and Jira"),
        };
        let share = format!(
            "On the computer, open Settings → Devices & access. Turn on Share {page} and Set up {checks} checks for this device."
        );
        let server =
            "For a VPS, open its setup on the managing computer and choose Share a VPS project.";
        say(ui, vec![Part::Note(Symbol::Info, share), note(server)]);
    }
}

/// What one computer offers.
fn profiles(ui: &Ui, host: &Host, report: &Report) -> Block<'static, Step> {
    let about = format!("{} · {} · {}", role(host), report.folder, report.timezone);
    let mut card = Block::new(&host.name).line(Line::Small(about));
    if report.reading {
        card = card.line(Line::Small("Checking allowance…".to_owned()));
    }
    if report.choices.is_empty() {
        let connect = "Connect a Codex profile on that computer.";
        return card.line(Line::Small(connect.to_owned()));
    }
    let p = view::colors(ui);
    let several = offers_cli(report);
    let rows = report.choices.iter().enumerate().map(|(index, worker)| {
        let mut about = status(worker, host.server && !several).to_owned();
        let mut said = worker.profile().to_owned();
        if let Some(repository) = &worker.github {
            about = format!("{} · {about}", source(place(host), repository));
            said = format!("{said}, GitHub CLI, {repository}");
        } else if several {
            about = format!("MCP connection of this profile · {about}");
            said = format!("{said}, MCP connection");
        }
        let words = block().grow().text_align(egui::Align::Min).kids([
            strong(p, worker.profile()).px(13.5).line(1.3),
            small(p, about).mt(4.),
        ]);
        let row = press(p)
            .wide()
            .gap(10.)
            .pad((11., 8.))
            .mt(if index == 0 { 8. } else { 0. })
            .when(index > 0, |el| el.border_t(1., p.line))
            .kids([words, icon(Symbol::Right, 14.)])
            .label(said)
            .id(("profile", &worker.key));
        Line::Own(row.on(Act::Press(Step::Pick(Pick {
            id: host.id.clone(),
            worker: worker.key.clone(),
        }))))
    });
    let cli = report.cli.and_then(|cli| cli.words(place(host)));
    card.lines(rows).lines(cli.map(Line::Small))
}
