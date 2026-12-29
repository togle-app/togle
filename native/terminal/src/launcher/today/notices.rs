//! Decisions and Activity: gathers what waits and what runs from everything
//! that this window knows, and shows both lists in one dialog.
use super::super::{Launcher, Page, computers::Computer, computers::Place};
use super::{Entry, Press};
use crate::{
    meetings::UpcomingKey,
    services::{Reader, Standing},
};
use chrono::DateTime;
use chrono_tz::Tz;
use eframe::egui;
use std::collections::HashSet;
use togle_native_terminal::{
    pages::{
        geni::{Earlier, NoticeRow, Overview, OverviewAction, overview},
        today::{
            attention::Ears,
            heard::Wants,
            notices::{Notice, Work, besides, checked, opens, overlap, running, scheduled},
        },
    },
    ui::Symbol,
    view::{self, State},
};
use togle_session::{
    Service,
    collab::Receipt,
    geni_work::{Insight, InsightKind, Place as GeniPlace, Show},
    goals::GoalTarget,
};

/// Where a press on a row leads.
#[derive(Clone)]
pub(super) enum Goes {
    Press(Press),
    /// A schedule of this computer.
    Job(u64),
    /// Check status of one source.
    Source {
        service: Service,
        account: String,
        job: Option<u64>,
        device: Option<String>,
    },
    Show(Show),
    /// The session with a message that waits for a person.
    Partners(u64),
    /// A meeting that still has no brief.
    Meeting(UpcomingKey),
    /// A finding of the host whose details its own page has.
    Finding(String),
    /// The row says all that there is.
    Stays,
}

/// How many things that the host did are listed at first.
const LATEST: usize = 8;

pub(super) struct Lists {
    decisions: Vec<Notice<Goes>>,
    activity: Vec<Notice<Goes>>,
    /// The findings that the host already counts as seen.
    read: HashSet<String>,
    earlier: Option<Earlier>,
}

/// Where the agent of a finding runs.
fn place_of(target: &GoalTarget) -> Place {
    match &target.host {
        None => Place::Local(target.session),
        Some(device) => Place::paired(device, target.session),
    }
}

fn found(id: &str) -> String {
    format!("found:{id}")
}

/// The finding that a row is about.
fn finding(key: &str) -> Option<&str> {
    key.strip_prefix("found:")
}

/// The row of something that the host found.
fn suggested(insight: &Insight) -> Notice<Goes> {
    let usage = matches!(
        insight.show,
        Some(Show::Open {
            place: GeniPlace::Usage,
            ..
        })
    );
    let source = insight.sources.first().map(|source| Show::Session {
        target: source.target.clone(),
    });
    // A low allowance leads to the usage, also when Geni can offer to
    // move the work.
    let offers = insight.wish.is_some() && !usage;
    let goes = match (offers, insight.show.clone().or(source)) {
        (false, Some(show)) => Goes::Show(show),
        _ => Goes::Finding(insight.id.clone()),
    };
    let action = match &insight.show {
        _ if usage => "Usage",
        Some(_) if insight.wish.is_none() => "Open",
        _ => "Review",
    };
    let symbol = match insight.kind {
        InsightKind::Capacity => Symbol::Usage,
        InsightKind::Meeting => Symbol::Calendar2,
        InsightKind::Schedule => Symbol::Clock,
        InsightKind::Failure | InsightKind::Blocked => Symbol::Alert,
        InsightKind::Duplicate | InsightKind::Overlap => Symbol::Info,
        InsightKind::Result => Symbol::CheckCircle,
        InsightKind::Waiting | InsightKind::Question => Symbol::Tasks,
        InsightKind::Suggestion => Symbol::Sparkle,
    };
    Notice {
        key: found(&insight.id),
        symbol,
        title: insight.title.clone(),
        detail: insight.detail.clone(),
        action,
        goes,
    }
}

/// "Tue 9:15 AM"
fn clock_words(zone: Tz, at: i64) -> String {
    let at = DateTime::from_timestamp(at, 0).unwrap_or_default();
    at.with_timezone(&zone).format("%a %-I:%M %p").to_string()
}

/// "Wednesday, September 10 · 9:30 AM"
fn day_words(zone: Tz, at: i64) -> String {
    let at = DateTime::from_timestamp(at, 0).unwrap_or_default();
    at.with_timezone(&zone)
        .format("%A, %B %-d · %-I:%M %p")
        .to_string()
}

impl Launcher {
    /// An agent waits for a permission, which only its terminal can give.
    fn asks_permission(&self, place: &Place) -> bool {
        let heard = self.today.listener.heard(place);
        let wants = heard.and_then(|heard| heard.ask.as_ref());
        if wants.is_some_and(|ask| matches!(ask.wants, Wants::Decision | Wants::Refusal)) {
            return true;
        }
        match place {
            Place::Local(session) => self.geni.waits_for_permission(*session),
            _ => false,
        }
    }

    /// The agents that work or wait, with where each one is.
    fn at_work(&self, computers: &[Computer]) -> (Vec<Work>, Vec<Place>) {
        let mut works = Vec::new();
        let mut places = Vec::new();
        for computer in computers {
            for agent in &computer.agents {
                let put_away = agent.state == State::Waiting && !agent.asks();
                if !agent.active() || put_away {
                    continue;
                }
                let folder = match &agent.place {
                    Place::Local(id) => {
                        let session = self.sessions.iter().find(|one| one.id == *id);
                        session.map(|one| one.folder.display().to_string())
                    }
                    _ => None,
                };
                let heard = self.today.listener.heard(&agent.place);
                works.push(Work {
                    title: agent.title.clone(),
                    computer: computer.name.clone(),
                    account: agent.account.clone().unwrap_or_default(),
                    folder,
                    question: heard
                        .map(|heard| heard.text.clone())
                        .filter(|text| !text.is_empty()),
                    working: agent.state != State::Waiting,
                    left: agent.state == State::Watching,
                    offline: !computer.online,
                });
                places.push(agent.place.clone());
            }
        }
        (works, places)
    }

    fn readers(&self) -> Vec<Reader> {
        let mut readers = self.inbox.own_readers().unwrap_or_default();
        readers.extend(self.inbox.paired_readers());
        readers.extend(self.meetings.paired_readers());
        readers
    }

    fn notices(&self, computers: &[Computer], entries: &[Entry], zone: Tz) -> Lists {
        let (works, places) = self.at_work(computers);
        let own = computers.first().map(|computer| computer.name.clone());
        let own = own.unwrap_or_default();
        let mut decisions = Vec::new();
        let mut activity = Vec::new();
        let mut read = HashSet::new();

        for entry in entries {
            let place = entry.place.as_ref();
            let command = entry.waits && place.is_some_and(|place| self.asks_permission(place));
            let found = opens(&entry.presses, place, entry.waits, command);
            let Some((symbol, action, goes)) = found else {
                continue;
            };
            let at = place.and_then(|place| places.iter().position(|one| one == place));
            let more = at.and_then(|at| besides(&works, at, command));
            let mut detail = entry.request.detail.clone();
            if let Some(more) = more {
                detail = format!("{detail} · {more}");
            }
            decisions.push(Notice {
                key: format!("{}:{action}", entry.request.key),
                symbol,
                title: entry.request.title.clone(),
                detail,
                action,
                goes: Goes::Press(goes),
            });
        }

        // Keep idle mail visible even when the receiving terminal is closed.
        // Opening the history does not acknowledge or retry anything.
        for (session, count) in self.partners.pending_mail() {
            if places.iter().zip(&works).any(|(place, work)| {
                matches!(place, Place::Local(id) if *id == session) && work.working
            }) {
                continue;
            }
            let Some(row) = self.sessions.iter().find(|row| row.id == session) else {
                continue;
            };
            let title = self.agents.title(row);
            decisions.push(Notice {
                key: format!("agent-mail:{session}"),
                symbol: Symbol::Send,
                title: format!("{title} has pending agent mail ({count})"),
                detail: "An idle agent will not wake automatically. Ask it to check messages and confirm receipt.".into(),
                action: "Review",
                goes: Goes::Partners(session),
            });
        }

        for (session, letter) in self.partners.held() {
            let Receipt::Held { why } = letter.receipt else {
                continue;
            };
            decisions.push(Notice {
                key: format!("letter:{}", letter.id),
                symbol: Symbol::Send,
                title: format!("{} → {}", letter.from.title, letter.to.title),
                detail: why.for_person().into(),
                action: "Review",
                goes: Goes::Partners(session),
            });
        }

        for (at, work) in works.iter().enumerate().filter(|(_, work)| work.working) {
            let place = &places[at];
            let open = Goes::Press(Press::Agent(place.clone()));
            if let Some(conflict) = overlap(&works, at) {
                let parts = [&work.computer, &work.account, &conflict];
                let parts = parts.into_iter().filter(|part| !part.is_empty());
                decisions.push(Notice {
                    key: format!("overlap:{}", place.name()),
                    symbol: Symbol::Info,
                    title: work.title.clone(),
                    detail: parts.cloned().collect::<Vec<_>>().join(" · "),
                    action: "Compare",
                    goes: open.clone(),
                });
            }
            activity.push(Notice {
                key: format!("working:{}", place.name()),
                symbol: Symbol::Tasks,
                title: work.title.clone(),
                detail: running(work),
                action: "Open",
                goes: open,
            });
        }

        for insight in self.geni.work_notices() {
            // A request that is listed above already says this.
            let one = match insight.sources.as_slice() {
                [source] => Some(place_of(&source.target)),
                _ => None,
            };
            let about = matches!(
                insight.kind,
                InsightKind::Waiting | InsightKind::Question | InsightKind::Result
            );
            let listed = |place: &Place| {
                let mut places = entries.iter().filter_map(|entry| entry.place.as_ref());
                places.any(|one| one == place)
            };
            if about && one.as_ref().is_some_and(listed) {
                continue;
            }
            let row = suggested(insight);
            if !insight.unread {
                read.insert(row.key.clone());
            }
            decisions.push(row);
        }

        let schedules = self.inbox.schedules();
        for job in schedules.iter().flat_map(|report| &report.jobs) {
            // Checks of the Inbox and the Calendar have rows of their own.
            if job.schedule.service.is_some() {
                continue;
            }
            let clock = |at| clock_words(zone, at);
            let (missed, row) = scheduled(job, &own, clock, Goes::Job(job.id));
            decisions.extend(missed);
            activity.push(row);
        }

        for reader in self.readers() {
            let title = format!("{} {}", reader.account, reader.service.label());
            let failed = matches!(reader.standing, Standing::Trouble(_));
            let next = match reader.standing {
                Standing::Checking => "Checking",
                Standing::Ready => "Ready",
                Standing::Late => "Check overdue",
                Standing::Paused => "Paused",
                Standing::Away => "Offline",
                Standing::Trouble(_) => "Check failed",
            };
            let goes = Goes::Source {
                service: reader.service,
                account: reader.account.clone(),
                job: reader.job,
                device: reader.device.clone(),
            };
            let detail = format!("{} · {next}", reader.host);
            let (retry, row) = checked(&reader.host, title, detail, failed, goes);
            decisions.extend(retry);
            activity.push(row);
        }

        // Preparing for a meeting has a row below, from this window's calendars.
        let mut later = self.geni.work_suggestions();
        later.retain(|insight| insight.kind != InsightKind::Meeting);
        activity.extend(later.into_iter().map(suggested));

        let mut earlier = None;
        if let Some(host) = self.geni.host_overview() {
            for run in &host.runs {
                let goes = match &run.session {
                    Some(target) => Goes::Show(Show::Session {
                        target: target.clone(),
                    }),
                    None => Goes::Show(Show::open(GeniPlace::Calls)),
                };
                activity.push(Notice {
                    key: format!("run:{}", run.title),
                    symbol: Symbol::Tasks,
                    title: run.title.clone(),
                    detail: run.detail.clone(),
                    action: "Open",
                    goes,
                });
            }
            let most = if self.today.all_activity {
                usize::MAX
            } else {
                LATEST
            };
            for done in host.activity.iter().take(most) {
                let session = done.session.clone();
                let session = session.map(|target| Show::Session { target });
                let goes = match session.or_else(|| done.show.clone()) {
                    Some(show) => Goes::Show(show),
                    None => Goes::Stays,
                };
                let at = i64::try_from(done.at / 1000).unwrap_or_default();
                activity.push(Notice {
                    key: format!("did:{}", done.at),
                    symbol: Symbol::History,
                    title: done.label.clone(),
                    detail: format!("{} · {}", done.detail, clock_words(zone, at)),
                    action: match &goes {
                        Goes::Stays => "",
                        _ => "Open",
                    },
                    goes,
                });
            }
            if host.earlier || host.activity.len() > most {
                earlier = Some(Earlier {
                    after: activity.len().saturating_sub(1),
                    reading: self.geni.reads_earlier_activity(),
                });
            }
        }

        // Preparing is optional, so these never count as decisions.
        for (key, title, start) in self.around.briefs() {
            activity.push(Notice {
                key: format!("event:{title}:{start}"),
                symbol: Symbol::Calendar,
                title: title.clone(),
                detail: format!("{} · Prepare a brief", day_words(zone, *start)),
                action: "Open",
                goes: Goes::Meeting(key.clone()),
            });
        }

        Lists {
            decisions,
            activity,
            read,
            earlier,
        }
    }

    fn seen(&self, lists: &Lists, key: &str) -> bool {
        self.today.marks.seen(key) || lists.read.contains(key)
    }

    /// Tells the header of Geni how many decisions wait.
    pub(super) fn count_decisions(&mut self, computers: &[Computer], entries: &[Entry]) {
        let zone = self.meetings.calendars().clock.zone;
        let lists = self.notices(computers, entries, zone);
        // One that was answered is new again when the agent asks once more.
        self.today.marks.mark(&lists.decisions, &[]);
        let new = lists
            .decisions
            .iter()
            .any(|row| !self.seen(&lists, &row.key));
        self.geni.set_decisions(lists.decisions.len(), new);
    }

    /// Whether this decision counts as new. None when it does not wait.
    #[cfg(test)]
    pub(in crate::launcher) fn is_new_decision(&mut self, title: &str) -> Option<bool> {
        let computers = self.computers();
        let plans = self.plans(&computers);
        let entries = self.entries(&computers, &plans);
        let zone = self.meetings.calendars().clock.zone;
        let lists = self.notices(&computers, &entries, zone);
        let row = lists.decisions.iter().find(|row| row.title == title)?;
        Some(!self.seen(&lists, &row.key))
    }

    /// Opens Decisions, or Activity.
    pub(in crate::launcher) fn open_overview(&mut self, ctx: &egui::Context, activity: bool) {
        self.today.overview = Some(activity);
        self.today.all_activity = false;
        ctx.request_repaint();
    }

    pub(in crate::launcher) fn show_overview(&mut self, ctx: &egui::Context) {
        let Some(activity) = self.today.overview else {
            return;
        };
        let computers = self.computers();
        let plans = self.plans(&computers);
        let entries = self.entries(&computers, &plans);
        // Today reads them itself.
        if self.in_view() != Page::Today {
            self.hear(ctx, &entries, None);
        }
        let zone = self.meetings.calendars().clock.zone;
        let lists = self.notices(&computers, &entries, zone);
        let rows = if activity {
            &lists.activity
        } else {
            &lists.decisions
        };
        let shown: Vec<NoticeRow> = rows
            .iter()
            .map(|row| NoticeRow {
                symbol: row.symbol,
                title: row.title.clone(),
                detail: row.detail.clone(),
                action: row.action.into(),
                new: !activity && !self.seen(&lists, &row.key),
                dismiss: finding(&row.key).is_some(),
            })
            .collect();
        let unseen = lists.decisions.iter();
        let unseen = unseen.filter(|row| !self.seen(&lists, &row.key)).count();
        let host = computers.first().map(|computer| computer.name.as_str());
        let missing: &[String] = self
            .geni
            .host_overview()
            .map_or(&[], |host| host.missing.as_slice());
        let page = Overview {
            host: host.unwrap_or_default(),
            away: None,
            activity,
            unseen,
            rows: &shown,
            missing,
            earlier: lists.earlier.filter(|_| activity),
        };
        let (seen, on_screen) = overview(ctx, view::narrow(ctx), page);
        // A window that nobody can see keeps its rows new.
        let hidden = ctx.input(|input| input.viewport().minimized == Some(true));
        if !activity && !hidden {
            let findings = on_screen
                .iter()
                .filter_map(|&at| finding(&lists.decisions.get(at)?.key).map(str::to_owned));
            self.geni.saw_notices(findings.collect());
            self.today.marks.mark(&lists.decisions, &on_screen);
        }
        for action in seen.actions {
            match action {
                OverviewAction::Close => self.today.overview = None,
                OverviewAction::Show { activity } => self.today.overview = Some(activity),
                OverviewAction::Dismiss(at) => {
                    if let Some(id) = rows.get(at).and_then(|row| finding(&row.key)) {
                        self.geni.dismiss_finding(id.to_owned());
                    }
                }
                OverviewAction::Earlier => {
                    let host = self.geni.host_overview();
                    let known = host.map_or(0, |host| host.activity.len());
                    // The first press shows what this window has already.
                    if self.today.all_activity || known <= LATEST {
                        self.geni.read_earlier_activity();
                    }
                    self.today.all_activity = true;
                }
                OverviewAction::Open(at) => {
                    let goes = rows.get(at).map(|row| row.goes.clone());
                    if let Some(goes) = goes {
                        self.today.overview = None;
                        self.follow_notice(ctx, goes);
                    }
                }
            }
            ctx.request_repaint();
        }
    }

    /// Opening a row changes nothing about the thing that it is about.
    fn follow_notice(&mut self, ctx: &egui::Context, goes: Goes) {
        match goes {
            Goes::Press(press) => self.press_request(ctx, press),
            Goes::Partners(session) => self.open_partners(ctx, session),
            Goes::Job(job) => {
                self.page = Page::Tasks;
                self.tasks.reveal_schedule(job);
            }
            Goes::Source {
                service,
                account,
                job,
                device,
            } => {
                self.open_source(ctx, service, account, job, device.as_deref());
            }
            Goes::Meeting(key) => {
                self.turn_to(ctx, Page::Meetings);
                self.preparation.open_upcoming(ctx, &mut self.client, &key);
            }
            Goes::Show(show) => {
                if let Some(destination) = self.geni.follow_work(&mut self.client, show) {
                    self.follow(ctx, destination);
                }
            }
            Goes::Finding(id) => self.geni.open_finding(&id),
            Goes::Stays => {}
        }
    }
}
