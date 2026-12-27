//! Decisions and Activity on the phone: what waits and what runs, from what its
//! computers told it. Opening a row leads to its page and answers nothing.
use super::{
    super::{Phone, ProjectPage, navigation::Tab, task_list::Review},
    Board,
    listen::Listening,
    waiting::LetterKey,
};
use eframe::egui::Context;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};
use togle_native_terminal::{
    pages::{
        accounts::{account, trouble},
        computers::Place,
        geni::{Earlier, NoticeRow, Overview, OverviewAction, overview},
        inbox::Here,
        jobs::checks::late,
        today::{
            attention::{Ears, Entry, Press},
            heard::Wants,
            notices::{Marks, Notice, Work, besides, overlap, running, wants_brief},
        },
    },
    ui::{Symbol, group::EventKey},
    view::State,
};
use togle_session::{
    JobState, Service,
    geni_work::{Insight, InsightKind, Place as GeniPlace, Show},
    group_reports::{Page, Report},
    planner::agenda::Clock,
};

const AWAY: &str =
    "This computer is unavailable. Reopen Geni after checking its connection and access.";
/// How often the number beside Decisions is worked out again.
const EVERY: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct Shown {
    /// The list that shows: Activity, or else Decisions.
    open: Option<bool>,
    /// Activity lists all that Geni's computer did and not only the latest.
    all: bool,
    /// The decisions that were on this screen. Computers keep their own.
    marks: Marks,
    counted: Option<Instant>,
}

/// Where a press on a row leads.
#[derive(Clone)]
enum Goes {
    Press(Press<Review, LetterKey>),
    Schedules,
    Page(ProjectPage),
    Meeting(EventKey),
    /// What the agents used.
    Usage,
    /// A finding of Geni's computer whose details have a page there.
    Finding(String),
    /// Something that this phone reaches only through Geni's computer.
    Geni(Show),
    /// The row says all that there is.
    Stays,
}

/// How many things that Geni's computer did are listed at first.
const LATEST: usize = 8;

struct Lists {
    decisions: Vec<Notice<Goes>>,
    activity: Vec<Notice<Goes>>,
    /// The findings that Geni's computer already counts as seen.
    read: HashSet<String>,
    earlier: Option<Earlier>,
}

/// The press of a request that leads to it.
fn leads(entry: &Entry<Review, LetterKey>) -> Option<Press<Review, LetterKey>> {
    let own = entry.presses.iter().find(|press| {
        matches!(
            press,
            Press::Task(_) | Press::Letter(_) | Press::Accounts(_) | Press::Devices
        )
    });
    let agent = || {
        let mut presses = entry.presses.iter();
        presses.find(|press| matches!(press, Press::Agent(_)))
    };
    own.or_else(agent)
        .cloned()
        .or_else(|| entry.place.clone().map(Press::Agent))
}

fn found(id: &str) -> String {
    format!("found:{id}")
}

/// The finding that a row is about.
fn finding(key: &str) -> Option<&str> {
    key.strip_prefix("found:")
}

fn shows_usage(insight: &Insight) -> bool {
    matches!(
        insight.show,
        Some(Show::Open {
            place: GeniPlace::Usage,
            ..
        })
    )
}

/// The row of something that Geni's computer found. `own` is the agent on that
/// computer that it is about.
fn suggested(insight: &Insight, own: Option<Place>) -> Notice<Goes> {
    let details = insight.wish.is_some() || !insight.sources.is_empty();
    let (goes, action) = match (own, &insight.show) {
        _ if shows_usage(insight) => (Goes::Usage, "Usage"),
        // The page of an agent has its answers.
        (Some(place), _) if insight.sources.len() == 1 => {
            (Goes::Press(Press::Agent(place)), "Review")
        }
        (_, Some(show)) if !details => (Goes::Geni(show.clone()), "Open"),
        _ => (Goes::Finding(insight.id.clone()), "Review"),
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
fn when(clock: &Clock, at: i64) -> String {
    clock
        .local(at)
        .map_or_else(String::new, |at| at.format("%a %-I:%M %p").to_string())
}

fn state(state: JobState) -> &'static str {
    match state {
        JobState::Starting => "Starting",
        JobState::Working => "Working",
        JobState::Finished => "Finished",
        JobState::Failed => "Failed",
        JobState::Interrupted => "Interrupted",
        JobState::Skipped => "Skipped",
    }
}

fn joined<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let parts = parts.into_iter().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(" · ")
}

impl Phone {
    /// The agents that work or wait, with where each one is.
    fn at_work(&self, board: &Board) -> (Vec<Work>, Vec<Place>) {
        let listening = Listening::new(&self.today.listener, &self.agents, &self.outbox);
        let mut works = Vec::new();
        let mut places = Vec::new();
        for computer in &board.computers {
            for agent in &computer.agents {
                let put_away = agent.state == State::Waiting && !agent.asks();
                if !agent.active() || put_away {
                    continue;
                }
                let folder = match &agent.place {
                    Place::Paired { device, key } => {
                        let row = self.agents.session(device, key);
                        row.map(|row| row.folder.clone())
                            .filter(|folder| !folder.is_empty())
                    }
                    Place::Local(_) => None,
                };
                let heard = listening.heard(&agent.place);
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

    fn requests_as_notices(&self, board: &Board, works: &[Work], places: &[Place]) -> Lists {
        let listening = Listening::new(&self.today.listener, &self.agents, &self.outbox);
        let mut decisions = Vec::new();
        for entry in board.entries.iter().filter(|entry| !entry.carded) {
            let place = entry.place.as_ref();
            // Only the terminal of the agent can take a permission.
            let command = entry.waits
                && place
                    .and_then(|place| listening.heard(place))
                    .and_then(|heard| heard.ask.as_ref())
                    .is_some_and(|ask| matches!(ask.wants, Wants::Decision | Wants::Refusal));
            let goes = match (command, place) {
                (true, Some(place)) => Some(Press::Agent(place.clone())),
                _ => leads(entry),
            };
            let Some(goes) = goes else { continue };
            let (symbol, action) = match &goes {
                _ if command => (Symbol::Terminal, "Review command"),
                Press::Letter(_) => (Symbol::Inbox, "Open"),
                Press::Accounts(_) | Press::Devices => (Symbol::Plug, "Check"),
                _ if entry.waits => (Symbol::Tasks, "Answer"),
                _ => (Symbol::Tasks, "Review"),
            };
            let at = place.and_then(|place| places.iter().position(|one| one == place));
            let more = at.and_then(|at| besides(works, at, command));
            let detail = entry.request.detail.as_str();
            decisions.push(Notice {
                key: format!("{}:{action}", entry.request.key),
                symbol,
                title: entry.request.title.clone(),
                detail: joined([detail, more.as_deref().unwrap_or_default()]),
                action,
                goes: Goes::Press(goes),
            });
        }
        Lists {
            decisions,
            activity: Vec::new(),
            read: HashSet::new(),
            earlier: None,
        }
    }

    /// The findings of Geni's computer, as far as this phone read them.
    fn findings(&self, lists: &mut Lists, clock: &Clock) {
        let (host, insights, overview) = self.geni.findings();
        let Some(host) = host else { return };
        let place = |session: u64| Place::Paired {
            device: host.into(),
            key: session.to_string(),
        };
        let listed: Vec<Place> = lists
            .decisions
            .iter()
            .filter_map(|row| match &row.goes {
                Goes::Press(Press::Agent(place)) => Some(place.clone()),
                _ => None,
            })
            .collect();
        for insight in insights {
            let own = insight.sources.first().and_then(|source| {
                let target = &source.target;
                target.host.is_none().then(|| place(target.session))
            });
            let about = matches!(
                insight.kind,
                InsightKind::Waiting | InsightKind::Question | InsightKind::Result
            );
            // A request that is listed above already says this.
            if about && own.as_ref().is_some_and(|own| listed.contains(own)) {
                continue;
            }
            let row = suggested(insight, own);
            if !insight.unread {
                lists.read.insert(row.key.clone());
            }
            lists.decisions.push(row);
            // Its row leads to the usage. The offer to move work has a row
            // of its own, which decides nothing yet.
            if insight.wish.is_some() && shows_usage(insight) {
                lists.activity.push(Notice {
                    key: format!("offer:{}", insight.id),
                    symbol: Symbol::Sparkle,
                    title: insight.action.clone(),
                    detail: insight.title.clone(),
                    action: "Review",
                    goes: Goes::Finding(insight.id.clone()),
                });
            }
        }
        // Preparing for a meeting has a row below, from the calendars here.
        let mut later = self.geni.suggestions();
        later.retain(|insight| insight.kind != InsightKind::Meeting);
        let later = later.into_iter().map(|insight| suggested(insight, None));
        lists.activity.extend(later);

        let Some(overview) = overview else { return };
        for run in &overview.runs {
            let goes = match &run.session {
                Some(at) if at.host.is_none() => Goes::Press(Press::Agent(place(at.session))),
                Some(at) => Goes::Geni(Show::Session { target: at.clone() }),
                None => Goes::Schedules,
            };
            lists.activity.push(Notice {
                key: format!("run:{}", run.title),
                symbol: Symbol::Tasks,
                title: run.title.clone(),
                detail: run.detail.clone(),
                action: "Open",
                goes,
            });
        }
        let most = if self.today.notices.all {
            usize::MAX
        } else {
            LATEST
        };
        for done in overview.activity.iter().take(most) {
            let goes = match (&done.session, &done.show) {
                (Some(at), _) if at.host.is_none() => Goes::Press(Press::Agent(place(at.session))),
                (Some(at), _) => Goes::Geni(Show::Session { target: at.clone() }),
                (None, Some(show)) => Goes::Geni(show.clone()),
                (None, None) => Goes::Stays,
            };
            let action = match &goes {
                Goes::Stays => "",
                _ => "Open",
            };
            let did = i64::try_from(done.at / 1000).unwrap_or_default();
            lists.activity.push(Notice {
                key: format!("did:{}", done.at),
                symbol: Symbol::History,
                title: done.label.clone(),
                detail: joined([done.detail.as_str(), &when(clock, did)]),
                action,
                goes,
            });
        }
        if overview.earlier || overview.activity.len() > most {
            lists.earlier = Some(Earlier {
                after: lists.activity.len().saturating_sub(1),
                reading: self.geni.reads_earlier_activity(),
            });
        }
    }

    /// Schedules, checks of accounts and meetings that could use a brief.
    fn background(&self, lists: &mut Lists, clock: &Clock) {
        for report in self.task_feeds.known() {
            for (at, job) in report.tasks.scheduled.iter().enumerate() {
                let timing = match &job.details {
                    Some(details) if job.enabled => {
                        togle_native_terminal::ui::schedule::timing(details.repeat, &details.time)
                    }
                    _ if job.enabled => String::new(),
                    _ => "Paused".into(),
                };
                let id = job.details.as_ref().map(|details| details.target.id);
                let key = id.map_or_else(|| at.to_string(), |id| id.to_string());
                let latest = job.details.as_ref().and_then(|one| one.history.first());
                let last = latest.map(|run| (state(run.state), when(clock, run.at)));
                // A missed run needs a decision only while it is the latest.
                if let (Some(run), Some((_, ran))) = (latest, &last)
                    && run.state == JobState::Skipped
                {
                    lists.decisions.push(Notice {
                        key: format!("run:{}:{key}:{}", report.device, run.at),
                        symbol: Symbol::Clock,
                        title: job.title.clone(),
                        detail: joined([report.name, "Skipped", ran]),
                        action: "History",
                        goes: Goes::Schedules,
                    });
                }
                let (now, ran) = last.unwrap_or_default();
                lists.activity.push(Notice {
                    key: format!("schedule:{}:{key}", report.device),
                    symbol: Symbol::Clock,
                    title: job.title.clone(),
                    detail: joined([report.name, &timing, now, &ran]),
                    action: "Open",
                    goes: Goes::Schedules,
                });
            }
        }
        for page in [Page::Inbox, Page::Meetings] {
            let feed = self.services.feed(page);
            let live = feed.last().flat_map(|(host, report)| {
                let checks = report.checks().iter();
                checks.map(move |check| (host, check, false))
            });
            let away = feed.away().flat_map(|(host, checks)| {
                let checks = checks.iter();
                checks.map(move |check| (host, check, true))
            });
            for (host, check, offline) in live.chain(away) {
                if !check.enabled {
                    continue;
                }
                let next = match check.state {
                    _ if offline => "Offline",
                    _ if trouble(check, host.name).is_some() => "Check failed",
                    Some(JobState::Starting | JobState::Working) => "Checking",
                    _ if late(check, Here::now().now) => "Check overdue",
                    _ => "Ready",
                };
                let service = check.service;
                let name = account(&check.source, Some(service));
                let title = format!("{name} {}", service.label());
                let goes = match service {
                    Service::Calendar => Goes::Page(ProjectPage::Meetings),
                    _ => Goes::Page(ProjectPage::Inbox),
                };
                lists.activity.push(Notice {
                    key: format!("source:{}:{title}", host.id),
                    symbol: Symbol::Clock,
                    title,
                    detail: joined([host.name, next]),
                    action: "Open",
                    goes,
                });
            }
        }
        // Preparing is optional, so these never count as decisions.
        let mut offered = HashSet::new();
        for (host, report) in self.services.feed(Page::Meetings).last() {
            let Report::Meetings(list) = report else {
                continue;
            };
            for event in &list.items {
                let open = event
                    .prepare
                    .as_ref()
                    .is_some_and(|prepare| !prepare.ready_for_review && !prepare.working);
                let unprepared = open && event.preparation.is_none();
                let Some(start) = event
                    .start
                    .filter(|at| wants_brief(*at, clock.now, unprepared))
                else {
                    continue;
                };
                // Two computers can read the same calendar.
                if !offered.insert((start, event.title.clone())) {
                    continue;
                }
                let day = clock.local(start).map_or_else(String::new, |at| {
                    at.format("%A, %B %-d · %-I:%M %p").to_string()
                });
                lists.activity.push(Notice {
                    key: format!("event:{}:{start}", event.title),
                    symbol: Symbol::Calendar,
                    title: event.title.clone(),
                    detail: joined([day.as_str(), "Prepare a brief"]),
                    action: "Open",
                    goes: Goes::Meeting(EventKey::for_event(host.id, event)),
                });
            }
        }
    }

    fn notice_lists(&mut self) -> Lists {
        let board = self.board();
        let (works, places) = self.at_work(&board);
        let mut lists = self.requests_as_notices(&board, &works, &places);
        for (at, work) in works.iter().enumerate().filter(|(_, work)| work.working) {
            let place = &places[at];
            let open = Goes::Press(Press::Agent(place.clone()));
            if let Some(conflict) = overlap(&works, at) {
                let parts = [&work.computer, &work.account, &conflict];
                lists.decisions.push(Notice {
                    key: format!("overlap:{}", place.name()),
                    symbol: Symbol::Info,
                    title: work.title.clone(),
                    detail: joined(parts.map(String::as_str)),
                    action: "Compare",
                    goes: open.clone(),
                });
            }
            lists.activity.push(Notice {
                key: format!("working:{}", place.name()),
                symbol: Symbol::Tasks,
                title: work.title.clone(),
                detail: running(work),
                action: "Open",
                goes: open,
            });
        }
        self.findings(&mut lists, &board.clock);
        self.background(&mut lists, &board.clock);
        lists
    }

    fn seen_notice(&self, lists: &Lists, key: &str) -> bool {
        self.today.notices.marks.seen(key) || lists.read.contains(key)
    }

    /// Someone saw decisions that waited when they were last counted. One that
    /// is answered on another page is new again when its agent asks once more.
    pub(in crate::phone) fn saw_decisions(&self) -> bool {
        self.today.notices.marks.any()
    }

    /// Tells the links above Geni's box how many decisions wait.
    pub(in crate::phone) fn count_decisions(&mut self) {
        let counted = self.today.notices.counted;
        if counted.is_some_and(|at| at.elapsed() < EVERY) {
            return;
        }
        let lists = self.notice_lists();
        self.today.notices.marks.mark(&lists.decisions, &[]);
        let new = lists
            .decisions
            .iter()
            .any(|row| !self.seen_notice(&lists, &row.key));
        self.geni.set_decisions(lists.decisions.len(), new);
        self.today.notices.counted = Some(Instant::now());
    }

    /// The list of decisions shows, and not the one of what happened.
    pub(in crate::phone) fn shows_decisions(&self) -> bool {
        self.today.notices.open == Some(false)
    }

    /// Opens Decisions, or Activity.
    pub(in crate::phone) fn open_overview(&mut self, ctx: &Context, activity: bool) {
        self.today.notices.open = Some(activity);
        self.today.notices.all = false;
        ctx.request_repaint();
    }

    pub(in crate::phone) fn show_overview(&mut self, ctx: &Context) {
        let Some(activity) = self.today.notices.open else {
            return;
        };
        let lists = self.notice_lists();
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
                new: !activity && !self.seen_notice(&lists, &row.key),
                dismiss: finding(&row.key).is_some(),
            })
            .collect();
        let unseen = lists.decisions.iter();
        let unseen = unseen
            .filter(|row| !self.seen_notice(&lists, &row.key))
            .count();
        let host = self.geni.live_host().map_or_else(
            || "Your computers".to_owned(),
            |host| self.agents.host(host).name.to_owned(),
        );
        let missing: &[String] = self
            .geni
            .findings()
            .2
            .map_or(&[], |known| known.missing.as_slice());
        let page = Overview {
            host: &host,
            away: self.geni.away(&self.agents).map(|_| AWAY),
            activity,
            unseen,
            rows: &shown,
            missing,
            earlier: lists.earlier.filter(|_| activity),
        };
        let (seen, on_screen) = overview(ctx, true, page);
        if !activity && !on_screen.is_empty() {
            let ids = on_screen
                .iter()
                .filter_map(|&at| finding(&lists.decisions.get(at)?.key).map(str::to_owned));
            self.geni.saw_findings(ids.collect());
            self.today.notices.marks.mark(&lists.decisions, &on_screen);
            self.today.notices.counted = None;
        }
        for action in seen.actions {
            ctx.request_repaint();
            match action {
                OverviewAction::Close => self.today.notices.open = None,
                OverviewAction::Show { activity } => self.today.notices.open = Some(activity),
                OverviewAction::Dismiss(at) => {
                    if let Some(id) = rows.get(at).and_then(|row| finding(&row.key)) {
                        self.geni.dismiss_finding(id.to_owned());
                        self.today.notices.counted = None;
                    }
                }
                OverviewAction::Earlier => {
                    let known = self.geni.findings().2;
                    let known = known.map_or(0, |known| known.activity.len());
                    // The first press shows what this phone has already.
                    if self.today.notices.all || known <= LATEST {
                        self.geni.read_earlier_activity();
                    }
                    self.today.notices.all = true;
                }
                OverviewAction::Open(at) => {
                    if let Some(goes) = rows.get(at).map(|row| row.goes.clone()) {
                        self.today.notices.open = None;
                        self.follow_notice(ctx, goes);
                    }
                }
            }
        }
    }

    /// Opening a row changes nothing about the thing that it is about.
    fn follow_notice(&mut self, ctx: &Context, goes: Goes) {
        match &goes {
            Goes::Stays => return,
            // These have their page in Geni.
            Goes::Finding(id) => return self.geni.open_finding(id),
            Goes::Geni(show) => return self.geni.follow(show.clone()),
            _ => {}
        }
        // Leaves Geni the way a tab does.
        self.select_tab(ctx, Tab::Project(ProjectPage::Today));
        match goes {
            Goes::Press(press) => self.press_request(ctx, press),
            Goes::Schedules => self.view_schedules(ctx),
            Goes::Usage => self.open_usage(),
            Goes::Page(page) => self.select_tab(ctx, Tab::Project(page)),
            Goes::Meeting(key) => {
                self.select_tab(ctx, Tab::Project(ProjectPage::Meetings));
                self.meetings.open(key);
            }
            Goes::Finding(_) | Goes::Geni(_) | Goes::Stays => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_native_terminal::pages::today::{Mark, Request};

    fn entry(presses: Vec<Press<Review, LetterKey>>) -> Entry<Review, LetterKey> {
        Entry {
            request: Request {
                key: "k".into(),
                mark: Mark::Plug,
                title: "Review the welcome screen".into(),
                detail: String::new(),
                check: None,
                text: String::new(),
                problem: None,
                proof: None,
                buttons: Vec::new(),
            },
            presses,
            place: Some(Place::Paired {
                device: "pc".into(),
                key: "12".into(),
            }),
            waits: true,
            carded: false,
        }
    }

    #[test]
    fn a_row_leads_to_its_task_before_its_agent() {
        let agent = Press::Agent(Place::Paired {
            device: "pc".into(),
            key: "12".into(),
        });
        let task = Press::Task(Review::Shared("pc".into(), 4));
        let found = leads(&entry(vec![agent.clone(), task]));
        assert!(matches!(found, Some(Press::Task(_))));
        assert!(matches!(leads(&entry(vec![agent])), Some(Press::Agent(_))));
        // A request with answers only still opens its agent.
        assert!(matches!(leads(&entry(Vec::new())), Some(Press::Agent(_))));
    }
}
