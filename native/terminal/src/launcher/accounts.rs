//! "Manage Inbox", "Manage Calendar" and the account picker in Ask Geni: what
//! the agents' reports say about each account, and what the window does for
//! the panel.
use super::{Launcher, Page, refresh::Pending};
use crate::{
    geni::{Destination, Thing},
    services::{AgentDialog, Reader, ServiceDestination, Standing},
};
use chrono::{DateTime, NaiveDate, Timelike, Utc};
use chrono_tz::Tz;
use eframe::egui;
use std::time::Instant;
use togle_native_terminal::{
    areas::{Want, World, past::Part},
    pages::{
        accounts::{
            Area, account,
            reply::{Event, Results},
            scope::{Access, Reader as AccountReader, Source, Sources},
        },
        recover::Step,
        route::Issue,
    },
};
use togle_session::{Action, InboxCommand, InboxTarget, Reply, Service};

/// The parts of an agent's earlier messages that are on their way.
pub(super) struct PastRead {
    agent: String,
    parts: Vec<Part>,
    since: Instant,
    read: Pending,
}

impl Launcher {
    /// Opens Ask Geni on everything in the area, and closes it when it already
    /// shows that.
    #[allow(dead_code)]
    pub(super) fn manage(&mut self, ctx: &egui::Context, area: Area) {
        if self.manages(area) {
            self.geni.close();
        } else {
            self.geni.open_area(area);
        }
        ctx.request_repaint();
    }

    /// Ask Geni shows the coordinator of this area, so its button is marked.
    pub(super) fn manages(&self, area: Area) -> bool {
        self.geni.open && self.geni.areas.manages(area)
    }

    /// Shows in Ask Geni the agents of the area's accounts, to talk to one of
    /// them.
    pub(super) fn pick_account(&mut self, ctx: &egui::Context, area: Area) {
        self.geni.open_picker(area);
        ctx.request_repaint();
    }

    fn area_of_page(&self) -> Option<Area> {
        match self.page {
            Page::Inbox => Some(Area::Inbox),
            Page::Meetings => Some(Area::Calendar),
            _ => None,
        }
    }

    /// Before the panel is drawn: the page beside it, and the reports of the
    /// accounts while the panel shows them.
    pub(super) fn feed_areas(&mut self, ctx: &egui::Context) {
        let page = self.area_of_page();
        if let Ok(home) = togle_native_host::dev_home() {
            self.geni.areas.keep_in(home);
        }
        self.geni.areas.page(page);
        if !self.geni.open || !self.geni.areas.holds() {
            return;
        }
        self.inbox.refresh_letters(ctx, &mut self.client);
        self.meetings.refresh_calendar(ctx, &mut self.client);
        let mut world = self.account_world();
        world.page = page;
        self.geni.areas.world = world;
    }

    /// What the panel asked the window to do.
    pub(super) fn serve_areas(&mut self, ctx: &egui::Context) {
        self.read_past(ctx);
        for want in std::mem::take(&mut self.geni.areas.wants) {
            ctx.request_repaint();
            match want {
                Want::OpenLetter(id) => {
                    if let Some(key) = self.inbox.letter_key(&id) {
                        self.follow(ctx, Destination::Thing(Thing::Letter(key)));
                    } else {
                        self.follow(ctx, Destination::Inbox);
                    }
                }
                Want::OpenEvent(id) => {
                    let calendars = self.meetings.calendars();
                    match self.preparation.event_named(&calendars, &id) {
                        Some(key) => self.follow(ctx, Destination::Thing(Thing::Event(key))),
                        None => self.follow(ctx, Destination::Meetings),
                    }
                }
                Want::AskLetter(id, words) => {
                    if let Some(key) = self.inbox.letter_key(&id) {
                        self.geni.ask_about(Thing::Letter(key), &words);
                    }
                }
                Want::AskEvent(id, words) => {
                    let calendars = self.meetings.calendars();
                    if let Some(key) = self.preparation.event_named(&calendars, &id) {
                        self.geni.ask_about(Thing::Event(key), &words);
                    } else {
                        self.follow(ctx, Destination::Meetings);
                    }
                }
                Want::Plan(day, at, minutes, account) => {
                    let workers = self.setup.background_profiles();
                    let scope = account.as_deref();
                    self.preparation.plan_at(
                        &mut self.meetings,
                        &workers,
                        (day, at, minutes),
                        scope,
                    );
                }
                Want::Checks(Area::Inbox, account) => self.inbox.open_status(false, account),
                Want::Checks(Area::Calendar, account) => self.meetings.open_status(true, account),
                Want::Check {
                    service,
                    account,
                    job,
                    host,
                } => {
                    self.open_source(ctx, service, account, job, Some(&host));
                    match Area::of(service) {
                        Area::Inbox => self.inbox.status_alone(),
                        Area::Calendar => self.meetings.status_alone(),
                    }
                }
                Want::Connection(Service::Calendar, job) => self.meetings.open_calendar_agent(job),
                Want::Connection(_, job) => self.inbox.open_agent(job),
                Want::Earlier(agent, parts) => {
                    self.past = Some(PastRead {
                        agent,
                        parts,
                        since: Instant::now(),
                        read: Pending::default(),
                    });
                }
                Want::ConnectedTools => self.follow(ctx, Destination::Accounts),
                Want::Messages => self.follow(ctx, Destination::Inbox),
                Want::Meetings => self.follow(ctx, Destination::Meetings),
                Want::Live => self.geni.open_live(),
                Want::Recover(step, service, failure) => {
                    let panel = match service.is_inbox() {
                        true => &mut self.inbox,
                        false => &mut self.meetings,
                    };
                    panel.recover(&mut self.client, step, failure);
                    if step == Step::Details {
                        panel.status_alone();
                    }
                }
                // The panel did these.
                // This computer talks with its own agents in the panel.
                Want::Close | Want::Sessions | Want::Settings | Want::Beside => {}
                Want::OpenAgent(..) => {}
            }
        }
    }

    /// Reads what an agent said before beside the drawing.
    fn read_past(&mut self, ctx: &egui::Context) {
        let Some(past) = &mut self.past else {
            return;
        };
        let jobs = self.inbox.schedules().map(|known| known.jobs.as_slice());
        let asks = || {
            let parts = past.parts.iter();
            let asks = parts.map(|(job, before)| {
                // Without this version, the host says that the job changed.
                let jobs = jobs.unwrap_or_default();
                let version = jobs.iter().find(|known| known.id == *job);
                Action::Inbox {
                    target: InboxTarget {
                        job: *job,
                        version: version.map_or(0, |known| known.version),
                        update: None,
                    },
                    command: match before.clone() {
                        Some(before) => InboxCommand::Earlier { before },
                        None => InboxCommand::Read,
                    },
                }
            });
            asks.collect()
        };
        let Some(replies) = past.read.poll_all(ctx, &self.client, past.since, asks) else {
            return;
        };
        let parts = past.parts.iter().zip(replies).map(|((job, _), reply)| {
            let view = match reply {
                Reply::InboxDiscussion(view) => Some(view),
                _ => None,
            };
            (*job, view)
        });
        self.geni.areas.past.take(&past.agent, parts);
        self.past = None;
        ctx.request_repaint();
    }

    /// Whether the page in view draws the dialogs of this area itself.
    fn draws(&self, area: Area) -> bool {
        let page = match area {
            Area::Inbox => Page::Inbox,
            Area::Calendar => Page::Meetings,
        };
        !self.covered() && self.in_view() == page
    }

    /// The checks and the connection of a source, over any page. Ask Geni
    /// opens them, and Scheduled does.
    pub(super) fn show_source_dialogs(&mut self, ctx: &egui::Context) {
        let workers = self.setup.known_profiles();
        let mut next = None;
        if !self.draws(Area::Inbox) {
            let client = &mut self.client;
            next = self.inbox.show_status(ctx, client, &workers).or(next);
        }
        if !self.draws(Area::Calendar) {
            let client = &mut self.client;
            next = self.meetings.show_status(ctx, client, &workers).or(next);
            let calendar = &mut self.meetings;
            next = calendar
                .show_calendar_settings(ctx, client, &workers, &self.folder)
                .or(next);
        }
        // The settings have the same dialog in their list of tools.
        let computers = self.computers_can_read();
        if self.page != Page::AiConnection {
            let client = &mut self.client;
            match self.inbox.agent_dialog(ctx, client, &workers, computers) {
                AgentDialog::Open | AgentDialog::Closed => {}
                AgentDialog::Talk(area) => next = Some(ServiceDestination::PickAccount(area)),
                AgentDialog::Go(to) => next = Some(to),
            }
        }
        self.follow_service(ctx, next);
    }

    fn account_world(&mut self) -> World {
        let (zone, today) = self.account_zone();
        let now = Utc::now().with_timezone(&zone);
        let offline = self.inbox.unanswered();
        let jobs = self.inbox.source_jobs();
        let known = self.setup.background_profiles();
        let workers: Vec<(String, String)> = known
            .iter()
            .map(|profile| (profile.schedule_key(), profile.name.clone()))
            .collect();
        // Each panel keeps the retries of its own buttons.
        let mut recover = self.inbox.recoveries();
        recover.retain(|one| one.service.is_inbox());
        let calendars = self.meetings.recoveries().into_iter();
        recover.extend(calendars.filter(|one| !one.service.is_inbox()));
        let mut sources = Vec::new();
        let mut checks = self.inbox.checks(false);
        checks.extend(self.meetings.checks(true));
        for reader in self.inbox.own_readers().unwrap_or_default() {
            let Some(job) = jobs.iter().find(|job| Some(job.job) == reader.job) else {
                continue;
            };
            let worker = workers.iter().find(|(key, _)| *key == job.profile);
            let gone = !workers.is_empty() && worker.is_none();
            // A check that failed leaves the earlier results, which are old
            // now. An expired sign-in or a changed identity rules them out.
            let access = self.inbox.access_of(job.job);
            let failed = access.or_else(|| trouble_of(&reader));
            let old = failed.as_ref().is_some_and(|issue| !signs_in(issue)) && job.reported;
            let issue = if job.changed {
                Some(Issue::Identity)
            } else if gone {
                Some(Issue::Missing)
            } else {
                failed.filter(|_| !old)
            };
            let stale = old && issue.is_none();
            sources.push(Source {
                account: reader.account.clone(),
                service: reader.service,
                reader: AccountReader {
                    host: String::new(),
                    host_name: reader.host.clone(),
                    provider: reader.agent,
                    profile: job.profile.clone(),
                    label: worker.map_or_else(String::new, |(_, name)| name.clone()),
                    folder: job.folder.clone(),
                },
                // A new connection has a new number.
                version: job.job.to_string(),
                access: Access::Full,
                online: !offline,
                stale,
                issue,
            });
        }
        let mut paired = self.inbox.paired_readers();
        paired.extend(self.meetings.paired_readers());
        for reader in paired {
            let device = reader.device.clone().unwrap_or_default();
            let known = sources.iter().any(|source: &Source| {
                source.reader.host == device
                    && source.account == reader.account
                    && source.service == reader.service
            });
            if known {
                continue;
            }
            sources.push(Source {
                account: reader.account.clone(),
                service: reader.service,
                reader: AccountReader {
                    host: device,
                    host_name: reader.host.clone(),
                    provider: None,
                    profile: String::new(),
                    label: String::new(),
                    folder: String::new(),
                },
                version: reader.service.label().to_owned(),
                access: Access::Summary,
                online: reader.standing != Standing::Away,
                issue: trouble_of(&reader),
                stale: false,
            });
        }
        let results = Results {
            messages: self.inbox.account_messages(),
            events: self.account_events(zone, today),
            partial: self.partial_accounts(),
            today,
            now: now.hour() * 60 + now.minute(),
        };
        let filter = match self.page {
            Page::Inbox => self.inbox.inbox_filter(),
            _ => (None, None),
        };
        let city = zone.name().rsplit('/').next().unwrap_or_default();
        World {
            shared_only: false,
            page: None,
            filter,
            sources: Sources {
                sources,
                grant: String::new(),
                temporary: false,
            },
            results,
            checks,
            city: city.replace('_', " "),
            computer: self.inbox.here(),
            past: self.client.supports_inbox_discussion().then_some(zone),
            recover,
        }
    }

    fn account_zone(&self) -> (Tz, NaiveDate) {
        let zone = self.inbox.schedules().map(|jobs| jobs.timezone.parse());
        let zone = zone.and_then(Result::ok).unwrap_or(chrono_tz::UTC);
        (zone, Utc::now().with_timezone(&zone).date_naive())
    }

    /// The events of every calendar that this computer shows. Their names are
    /// the ones that the Calendar gives them.
    fn account_events(&mut self, zone: Tz, today: NaiveDate) -> Vec<Event> {
        let calendars = self.meetings.calendars();
        let mut events = Vec::new();
        let mut add = |id: String, account: String, title: &str, start: i64, end: i64| {
            let Some(at) = DateTime::from_timestamp(start, 0) else {
                return;
            };
            let at = at.with_timezone(&zone);
            let Ok(day) = u32::try_from((at.date_naive() - today).num_days()) else {
                return;
            };
            events.push(Event {
                id,
                account,
                day,
                at: at.hour() * 60 + at.minute(),
                minutes: u32::try_from((end - start).max(0) / 60).unwrap_or(0),
                title: title.to_owned(),
            });
        };
        for calendar in &calendars.agents {
            if calendar.hidden {
                continue;
            }
            let name = account(&calendar.label, Some(Service::Calendar));
            for event in calendar.events {
                let id = format!("agent/{}/{}", calendar.job, event.remote);
                add(id, name.clone(), &event.title, event.start, event.end);
            }
        }
        for event in calendars.events {
            if calendars.hides_direct(event.keeper) {
                continue;
            }
            let id = format!("event/{:?}/{}", event.keeper, event.id);
            let end = event.start + i64::from(event.minutes) * 60;
            let name = event.keeper.label().to_owned();
            add(id, name, &event.title, event.start, end);
        }
        for row in &calendars.shared {
            let (Some(start), Some(minutes)) = (row.start, row.minutes) else {
                continue;
            };
            if calendars.hides_shared(row) {
                continue;
            }
            let name = account(&row.label, Some(Service::Calendar));
            // It has no name that stays here, so it opens the Calendar.
            let id = format!("shared/{}/{start}", row.title);
            add(id, name, &row.title, start, start + minutes * 60);
        }
        events
    }

    fn partial_accounts(&mut self) -> Vec<String> {
        let partial = self.meetings.partial_calendars();
        let calendars = self.meetings.calendars();
        calendars
            .agents
            .iter()
            .filter(|calendar| partial.contains(&calendar.job))
            .map(|calendar| account(&calendar.label, Some(Service::Calendar)))
            .collect()
    }
}

/// The trouble asks for someone to sign in again.
fn signs_in(issue: &Issue) -> bool {
    match issue {
        Issue::Missing | Issue::Expired => true,
        Issue::Said(words) => words.starts_with("Sign in"),
        _ => false,
    }
}

/// What a reader says is wrong, in its first sentence.
fn trouble_of(reader: &Reader) -> Option<Issue> {
    match &reader.standing {
        Standing::Trouble(words) => {
            let first = words.split_inclusive(". ").next().unwrap_or(words);
            Some(Issue::Said(first.trim().to_owned()))
        }
        _ => None,
    }
}
