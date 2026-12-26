//! The pages of the phone, and what the computers of the group share for them.
//! Each computer is read on its own. What it said last stays, so that a page
//! is there at once and also while its computer gets the next question.
use super::{DeviceTasks, Operation, Phone, Update, checks, inbox, task_list};
use anyhow::Result;
use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_reach::DeviceReader;
use togle_native_terminal::areas::shared::Shared;
use togle_native_terminal::pages::{accounts::Area, settings::Section};
use togle_native_terminal::ui::{
    Symbol,
    group::{Calendar, Feed, InboxList, Origin},
};
use togle_native_terminal::view::{colors, icon, row, show_flow, text};
use togle_session::group_reports::{Page, ProjectCalendar, Report};

/// How often each computer is asked for the page in front.
const FRONT: Duration = Duration::from_secs(5);
/// Today and Devices show a little of everything.
const OVERVIEW: Duration = Duration::from_secs(16);
/// The other pages stay current, so that they are there with the tap.
const BEHIND: Duration = Duration::from_secs(20);

/// What the computers of the group share for a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sharing {
    /// The first of them hasn't answered yet.
    Checking,
    Nothing,
    Some,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProjectPage {
    Today,
    Tasks,
    Inbox,
    Meetings,
    Devices,
}

impl ProjectPage {
    /// What the log of the app calls it.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Tasks => "Tasks",
            Self::Inbox => "Inbox",
            Self::Meetings => "Meetings",
            Self::Devices => "Devices",
        }
    }

    /// What a page that stands over it calls it.
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Meetings => "Calendar",
            page => page.name(),
        }
    }

    fn shared(self) -> Option<Page> {
        match self {
            Self::Inbox => Some(Page::Inbox),
            Self::Meetings => Some(Page::Meetings),
            Self::Today | Self::Tasks | Self::Devices => None,
        }
    }
}

/// The calendar in a report.
fn meetings<'a>(
    (host, report): (Origin<'a>, &'a Report),
) -> Option<(Origin<'a>, &'a ProjectCalendar)> {
    match report {
        Report::Meetings(list) => Some((host, list)),
        Report::Inbox(_) => None,
    }
}

/// The Inbox and the calendar of every computer in the group.
pub(super) struct Services {
    inbox: Feed,
    calendar: Feed,
    /// The computer that the running request asks, and for which page.
    pub(super) request: Option<(String, Page)>,
    /// Someone came back to the app, and no computer answered since then.
    returning: bool,
}

impl Default for Services {
    fn default() -> Self {
        let feed = |page| {
            let mut feed = Feed::default();
            feed.open(page, &[]);
            feed
        };
        Self {
            inbox: feed(Page::Inbox),
            calendar: feed(Page::Meetings),
            request: None,
            returning: false,
        }
    }
}

impl Services {
    pub(super) fn feed(&self, page: Page) -> &Feed {
        match page {
            Page::Inbox => &self.inbox,
            Page::Meetings => &self.calendar,
        }
    }

    fn feed_mut(&mut self, page: Page) -> &mut Feed {
        match page {
            Page::Inbox => &mut self.inbox,
            Page::Meetings => &mut self.calendar,
        }
    }

    /// `same` says that this phone still belongs to the same account and
    /// group. Otherwise nothing that a computer said stays.
    pub(super) fn configure(&mut self, devices: &[(String, String)], same: bool) {
        for page in [Page::Inbox, Page::Meetings] {
            self.feed_mut(page).reconcile(page, devices, |_| same);
        }
        self.ask_again();
    }

    /// The app was away. Every computer says once more what it shares.
    pub(super) fn ask_again(&mut self) {
        self.inbox.ask_again();
        self.calendar.ask_again();
        self.request = None;
    }

    pub(super) fn returns(&mut self) {
        self.ask_again();
        self.returning = true;
    }

    /// Every list of sessions also says whether its computer still shares its
    /// Inbox and its calendar.
    pub(super) fn follow(&mut self, host: &str, report: &DeviceTasks, now: Instant) {
        for (page, shared) in [
            (Page::Inbox, report.project_inbox),
            (Page::Meetings, report.project_calendar),
        ] {
            let feed = self.feed_mut(page);
            if !shared {
                feed.received(host, None, false, now);
            } else if feed.lacks(host) {
                feed.refresh(Some(host));
            }
        }
    }

    /// The computer does not answer.
    pub(super) fn lost(&mut self, host: &str, now: Instant) {
        self.inbox.failed(host, now);
        self.calendar.failed(host, now);
    }

    #[cfg(test)]
    pub(super) fn receive(&mut self, host: &str, page: Page, report: Option<Report>) {
        let now = Instant::now();
        self.feed_mut(page).received(host, report, false, now);
    }

    /// Reads it again as soon as nothing else runs.
    pub(super) fn refresh(&mut self, page: Page, host: Option<&str>) {
        self.feed_mut(page).refresh(host);
    }

    pub(super) fn failed(&mut self, page: Page, host: &str) {
        self.feed_mut(page).failed(host, Instant::now());
    }
}

/// A computer doesn't answer now. What it said before stays below this.
fn unavailable(ui: &mut egui::Ui, name: &str) {
    let p = colors(ui);
    let note = row()
        .gap(7.)
        .pad((8., 17.))
        .px(12.)
        .ink(p.muted)
        .fill(p.list)
        .border_b(1., p.line)
        .kids([
            icon(Symbol::Offline, 14.),
            text(format!("Couldn’t refresh {name}. Checking again…")).grow(),
        ]);
    show_flow::<()>(ui, note);
}

impl Phone {
    /// Opens one of the pages with what this phone knows already.
    pub(super) fn open_page(&mut self, page: ProjectPage) {
        self.new_session = None;
        self.checks.close_status();
        self.project = Some(page);
        match page {
            // They change while someone works, so they are read again.
            ProjectPage::Today | ProjectPage::Tasks | ProjectPage::Devices => {
                self.task_feeds.refresh();
            }
            ProjectPage::Inbox => self.services.refresh(Page::Inbox, None),
            ProjectPage::Meetings => self.services.refresh(Page::Meetings, None),
        }
    }

    /// A list of sessions arrived. It also says what its computer shares.
    pub(super) fn sessions_received(&mut self, host: &str, report: DeviceTasks) {
        let now = Instant::now();
        self.agents.receive(host, &report);
        self.services.follow(host, &report, now);
        let open = self.contact.of().filter(|(device, _)| *device == host);
        let open = open.map(|(_, task)| task);
        self.outbox.listed(host, &report.tasks, open);
        if self.active.as_deref() == Some(host) {
            self.apply_sessions(report);
        }
    }

    pub(super) fn project_result(
        &mut self,
        host: &str,
        page: Page,
        tasks: DeviceTasks,
        report: Option<Report>,
    ) {
        let can_prepare = tasks.agent_setup;
        self.sessions_received(host, tasks);
        if report.is_some() {
            log::info!("Paired project {} loaded", shown(page).name());
        }
        self.services
            .feed_mut(page)
            .received(host, report, can_prepare, Instant::now());
    }

    pub(super) fn show_project(&mut self, ui: &mut egui::Ui) {
        let Some(page) = self.project else { return };
        let Some(source) = page.shared() else { return };
        let now = Instant::now();
        if self.show_invitation_to_meet(ui.ctx(), now) {
            return;
        }
        if source == Page::Inbox {
            self.show_task_from_message(ui.ctx());
            if self.project != Some(page) {
                return;
            }
        }
        self.show_check_status(ui.ctx());
        // The Inbox also reads the calendars, for what a letter asks for.
        let Services {
            inbox: letters,
            calendar: agenda,
            ..
        } = &mut self.services;
        let (feed, agenda) = match source {
            Page::Inbox => (letters, Some(&*agenda)),
            Page::Meetings => (agenda, None),
        };
        let fresh = feed.available(now);
        let shared = match feed.last().next() {
            Some(_) => Sharing::Some,
            None if feed.checking() => Sharing::Checking,
            None => Sharing::Nothing,
        };
        // What a computer said a while ago is there to read. Only a current
        // report lets someone act on it.
        let ready = self.pending.is_none() && fresh;
        let mut request_setup = None;
        let offer_setup = !feed.checking() && self.geni.available();
        if let Some(label) = feed.unavailable(now).next() {
            unavailable(ui, label);
        }
        if shared != Sharing::Some {
            self.inbox.close();
            self.meetings.clear_selection();
        }
        if source == Page::Inbox {
            let lists = feed.last().filter_map(|(host, report)| match report {
                Report::Inbox(list) => Some((host, list)),
                Report::Meetings(_) => None,
            });
            let lists: Vec<_> = lists.collect();
            let checks = checks::of(feed, |device| self.agents.is_server(device));
            let checks: Vec<_> = checks.into_iter().filter(|one| !one.away).collect();
            let report = InboxList::collect(lists);
            // What a letter asks for gets its times from the calendars.
            let calendars = agenda.into_iter().flat_map(Feed::last);
            // A computer can share its calendars and let nobody change them.
            let withheld = |host: &str| {
                let locked = |(origin, report): (Origin<'_>, &Report)| {
                    let own = matches!(report, Report::Meetings(one) if one.planner.is_none());
                    own && origin.id == host
                };
                agenda.is_some_and(|feed| feed.withheld(host) || feed.last().any(locked))
            };
            let calendar = Calendar::collect(calendars.filter_map(meetings));
            let planner = &self.meetings;
            let feeds = &self.task_feeds;
            let name = self.geni.name().to_owned();
            let agent = self.inbox.agent().and_then(|(host, access)| {
                let account = self.account.clone().unwrap_or_default();
                Shared::read(feed, agenda?, account).agent(host, access)
            });
            let around = inbox::Around {
                ready,
                shared,
                offer_setup,
                offer: &|(host, computer), request| {
                    let card = planner.offer(&calendar, host, request);
                    card.or_else(|| withheld(host).then(|| super::meetings::withheld(computer)))
                },
                plans: !calendar.planners.is_empty(),
                has_task: &|host, id| {
                    let mut known = feeds.known().filter(|report| report.device == host);
                    known.any(|report| report.tasks.tasks.iter().any(|task| task.id == id))
                },
                name: &name,
                agent: agent.as_ref(),
            };
            let effect = inbox::show(&mut self.inbox, ui, &report, &checks, &around);
            if self.inbox.changed() {
                self.drafts_changed = Some(Instant::now());
            }
            match effect {
                Some(inbox::Effect::Meeting {
                    host,
                    subject,
                    request,
                    action,
                }) => {
                    if self
                        .meetings
                        .letter(&calendar, &host, &subject, &request, action)
                    {
                        self.follow_meeting(ui.ctx(), super::meetings::Effect::Calendar);
                    }
                    ui.ctx().request_repaint();
                }
                Some(inbox::Effect::FindTime(subject)) => {
                    self.meetings.write_about(&calendar, &subject);
                    ui.ctx().request_repaint();
                }
                Some(inbox::Effect::MakeTask(origin)) => self.make_task(ui.ctx(), *origin),
                Some(inbox::Effect::OpenTask(host, task)) => {
                    self.open_task(ui.ctx(), task_list::Review::Shared(host, task));
                }
                Some(inbox::Effect::Connections) => {
                    self.settings.open(Section::Tools);
                    self.account_open = true;
                }
                Some(inbox::Effect::Setup(suggestion)) => request_setup = Some(suggestion),
                Some(inbox::Effect::Ask(words)) => {
                    self.select_tab(ui.ctx(), super::navigation::Tab::Geni);
                    self.geni.ask(words);
                }
                Some(inbox::Effect::Status) => self.checks.open_status(Page::Inbox),
                Some(inbox::Effect::Geni) => {
                    self.select_tab(ui.ctx(), super::navigation::Tab::Geni);
                }
                Some(inbox::Effect::Manage) => {
                    self.manage_area(ui.ctx(), Area::Inbox);
                    return;
                }
                Some(inbox::Effect::Agents(manage)) => {
                    self.pick_inbox_agent(ui.ctx(), manage);
                    return;
                }
                Some(inbox::Effect::Controls(ticket, manage)) => {
                    self.pick_inbox_agent(ui.ctx(), manage);
                    self.accounts.show_controls(ticket);
                    return;
                }
                Some(inbox::Effect::Sessions) => {
                    self.select_tab(ui.ctx(), super::navigation::Tab::Geni);
                    self.browse_geni(ui.ctx());
                }
                Some(inbox::Effect::Settings) => self.open_geni_settings(false),
                Some(inbox::Effect::Message(host, request)) => {
                    let background = self.inbox.is_quiet(&host, &request);
                    self.run(Operation::Inbox(host, request));
                    self.refresh_in_background = background && self.pending.is_some();
                    return;
                }
                None => {}
            }
        } else {
            let calendar = Calendar::collect(feed.last().filter_map(meetings));
            let effect = self
                .meetings
                .show(ui, &calendar, ready, shared, offer_setup);
            match effect {
                Some(super::meetings::Effect::Setup(suggestion)) => {
                    request_setup = Some(suggestion)
                }
                Some(super::meetings::Effect::Prepare(host, meeting)) => {
                    log::info!("Paired meeting preparation requested");
                    self.run(Operation::PrepareMeeting(host, meeting));
                    return;
                }
                Some(super::meetings::Effect::Status) => self.checks.open_status(Page::Meetings),
                Some(super::meetings::Effect::Ask(words)) => self.ask_calendar(ui.ctx(), words),
                Some(super::meetings::Effect::Geni) => {
                    self.select_tab(ui.ctx(), super::navigation::Tab::Geni);
                }
                Some(super::meetings::Effect::Manage) => {
                    self.manage_area(ui.ctx(), Area::Calendar);
                    return;
                }
                Some(effect) => self.follow_meeting(ui.ctx(), effect),
                None => {}
            }
        }
        if let Some(suggestion) = request_setup {
            self.select_tab(ui.ctx(), super::navigation::Tab::Geni);
            self.geni.suggest_service(suggestion);
            ui.ctx().request_repaint();
        }
    }

    /// The invitation that someone writes stands over the Inbox and the
    /// Calendar. True when what it asked for leads away from this frame.
    fn show_invitation_to_meet(&mut self, ctx: &egui::Context, now: Instant) -> bool {
        self.meetings.takes_back(ctx);
        let current = self.services.calendar.available(now);
        let ready = self.pending.is_none() && current;
        let lists = self.services.calendar.last().filter_map(meetings);
        let calendar = Calendar::collect(lists);
        let Some(effect) = self.meetings.dialog(ctx, &calendar, ready) else {
            return false;
        };
        self.follow_meeting(ctx, effect);
        ctx.request_repaint();
        true
    }

    /// Does what the calendar asked for.
    pub(super) fn follow_meeting(&mut self, ctx: &egui::Context, effect: super::meetings::Effect) {
        use super::meetings::Effect;
        match effect {
            Effect::Change(host, change) => {
                log::info!("Paired calendar change requested");
                self.run(Operation::ChangeMeeting(host, change));
            }
            Effect::Calendar => {
                let tab = super::navigation::Tab::Project(ProjectPage::Meetings);
                if self.project != Some(ProjectPage::Meetings) {
                    self.select_tab(ctx, tab);
                }
            }
            Effect::Source(host, request) => {
                let tab = super::navigation::Tab::Project(ProjectPage::Inbox);
                self.select_tab(ctx, tab);
                let lists = self
                    .services
                    .inbox
                    .last()
                    .filter_map(|(host, report)| match report {
                        Report::Inbox(list) => Some((host, list)),
                        Report::Meetings(_) => None,
                    });
                let report = InboxList::collect(lists);
                self.inbox.open_request(&report, &host, &request);
            }
            _ => {}
        }
        ctx.request_repaint();
    }

    /// Opens what someone chose on a page, once its computer says that it may
    /// open, and reads what the page shows.
    pub(super) fn read_on(&mut self, ctx: &egui::Context) {
        let ready = self.account.is_some() && self.active.is_some() && !self.replacing_group;
        if !ready || self.geni.open || self.terminal_visible {
            return;
        }
        let tasks = self.project == Some(ProjectPage::Tasks);
        // The list of sessions does this itself, and shows its own problems.
        if self.project.is_some() && self.agents.chose() {
            self.open_chosen(ctx);
            if !tasks && let Some(problem) = self.agents.take_problem() {
                self.error = Some(problem);
            }
        }
        let covered = self.terminal_visible || self.contact.is_open() && !tasks;
        if !covered && self.new_session.is_none() {
            self.read_ahead(ctx);
        }
    }

    /// Reads what is due while nothing else runs. The page in front comes
    /// first, and the others stay current behind it.
    fn read_ahead(&mut self, ctx: &egui::Context) {
        let checking = self.task_feeds.locating_hosts()
            || self.services.inbox.checking()
            || self.services.calendar.checking();
        ctx.request_repaint_after(Duration::from_millis(if checking { 250 } else { 500 }));
        // A press needs the connection as well, so a finger comes first.
        let touched = ctx.input(|input| input.pointer.any_down() || input.pointer.any_released());
        if self.pending.is_some() || self.resume_view.is_some() || touched {
            return;
        }
        let now = Instant::now();
        if self.send_letters(now) || self.ask_about_checks(now) {
            return;
        }
        if self.services.returning && !checking {
            self.services.returning = false;
            let name = self.project.map_or("Agents", ProjectPage::name);
            log::info!("Paired view checked after returning: {name}");
        }
        let front = self.project.and_then(ProjectPage::shared);
        if let Some(page) = front
            && self.read_shared(page, now)
        {
            return;
        }
        if self.read_tasks(ctx, now) {
            return;
        }
        let mut others = [Page::Inbox, Page::Meetings]
            .into_iter()
            .filter(|page| Some(*page) != front);
        others.any(|page| self.read_shared(page, now));
    }

    /// Takes the next reply to a letter to its computer. The Inbox does that
    /// itself while it is on the screen.
    fn send_letters(&mut self, now: Instant) -> bool {
        if !self.inbox.waits() {
            return false;
        }
        let report = self.services.inbox.inbox(now);
        let Some((host, request)) = self.inbox.next_reply(&report) else {
            return false;
        };
        self.run_quietly(Operation::Inbox(host, request));
        true
    }

    /// Asks one computer for its Inbox or its calendar. One that did not
    /// answer the last time gets asked for its sessions first.
    fn read_shared(&mut self, page: Page, now: Instant) -> bool {
        let every = match self.project {
            Some(open) if open.shared() == Some(page) => FRONT,
            Some(ProjectPage::Tasks) if self.checks.shows(page) => FRONT,
            Some(ProjectPage::Today | ProjectPage::Devices) => OVERVIEW,
            _ => BEHIND,
        };
        let agents = &self.agents;
        let shares = |host: &str| {
            let report = agents.last_report(host).filter(|_| !agents.is_silent(host));
            report.is_some_and(|report| match page {
                Page::Inbox => report.project_inbox,
                Page::Meetings => report.project_calendar,
            })
        };
        let feed = self.services.feed(page);
        let host = feed.next_after(now, every, self.active.as_deref(), shares);
        let Some(host) = host.map(str::to_owned) else {
            return false;
        };
        self.run_quietly(Operation::Project(host, page));
        true
    }

    /// Asks one computer for its tasks and its sessions.
    pub(super) fn read_tasks(&mut self, ctx: &egui::Context, now: Instant) -> bool {
        let tasks = self.project == Some(ProjectPage::Tasks);
        let personal = self.personal_tasks.as_ref();
        self.task_feeds
            .include_suggestions(tasks && task_list::suggested(ctx, personal));
        let every = match self.project {
            // Its form needs to know what the computer takes now.
            _ if task_list::from_message(ctx, personal) => super::task_feeds::REFRESH,
            Some(ProjectPage::Today | ProjectPage::Tasks | ProjectPage::Devices) => {
                super::task_feeds::REFRESH
            }
            _ => BEHIND,
        };
        let next = {
            let reviewing = task_list::scheduling(ctx, personal);
            self.task_feeds.next_for_review(
                &self.devices,
                self.active.as_deref(),
                now,
                every,
                |device, name, server, grant| tasks && reviewing(device, name, server, grant),
            )
        };
        let Some(operation) = next else {
            return false;
        };
        let reading = matches!(
            &operation,
            Operation::TaskFeed(..) | Operation::EarlierRuns(..)
        );
        if reading {
            self.run_quietly(operation);
        } else {
            self.run(operation);
        }
        if self.pending.is_none() {
            self.task_feeds.failed("Could not start the task request.");
        }
        true
    }
}

fn shown(page: Page) -> ProjectPage {
    match page {
        Page::Inbox => ProjectPage::Inbox,
        Page::Meetings => ProjectPage::Meetings,
    }
}

pub(super) fn read_project(reader: &mut DeviceReader, host: String, page: Page) -> Result<Update> {
    let tasks = reader.poll_tasks(Instant::now() + Duration::from_secs(5))?;
    let report = match page {
        Page::Inbox if tasks.project_inbox => Some(Report::Inbox(reader.inbox()?)),
        Page::Meetings if tasks.project_calendar => {
            Some(Report::Meetings(reader.project_calendar()?))
        }
        _ => None,
    };
    Ok(Update::Project(host, page, tasks, report))
}
