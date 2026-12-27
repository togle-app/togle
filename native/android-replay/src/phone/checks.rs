//! The checks of background agents on Scheduled. Their computers share how
//! they stand together with the Inbox and the calendar. The computer of the
//! open page also says whether this phone may end them, and it decides again
//! when someone confirms that.
use std::time::{Duration, Instant};
use togle_native_terminal::{
    pages::{
        inbox::Here,
        jobs::{
            Change, Plan, PlanKey, check_times,
            checks::Paired,
            review::{CHANGED, Reviewed},
        },
        tasks::PlanPress,
    },
    ui::{
        assistant::setup::{Host, Query},
        group::Feed,
    },
};
use togle_session::{
    group_reports::{Page, Report as Shared},
    service_agents::{self, Candidate, Report, Request, Response, State},
};

pub(super) mod status;
#[cfg(test)]
mod tests;

/// One source of a computer and how its checks stand.
pub(super) type Check<'a> = Paired<'a>;

/// How often the computer of the open page says what this phone may do.
pub(super) const READ: Duration = Duration::from_secs(15);
/// A check that runs ends soon, and a lost question is asked again soon.
const SOON: Duration = Duration::from_secs(4);
/// A computer says within this time that checks ended here.
const LAGS: Duration = Duration::from_secs(30);

const DENIED: &str = "Removal access changed. Review the current schedule.";
const BUSY: &str = "Wait for the current check to finish.";

/// The sources that computers read for the Inbox or for the calendar. The
/// ones of a computer that stopped answering come last.
pub(super) fn of<'a>(feed: &'a Feed, server: impl Fn(&str) -> bool) -> Vec<Check<'a>> {
    let mut found = Vec::new();
    for (host, report) in feed.last() {
        let rows = |source: &str| match report {
            Shared::Inbox(list) => list.items.iter().filter(|row| row.source == source).count(),
            Shared::Meetings(list) => list.items.iter().filter(|row| row.source == source).count(),
        };
        found.extend(report.checks().iter().map(|check| Check {
            device: host.id,
            computer: host.name,
            server: server(host.id),
            away: false,
            check,
            rows: rows(&check.source),
        }));
    }
    for (host, checks) in feed.away() {
        found.extend(checks.iter().map(|check| Check {
            device: host.id,
            computer: host.name,
            server: server(host.id),
            away: true,
            check,
            rows: 0,
        }));
    }
    found
}

/// What the task page shows of the checks in this frame.
#[derive(Default)]
pub(super) struct Listed {
    pub plans: Vec<Plan>,
    pub page: Option<Shown>,
}

/// What the page of one source has beside its schedule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Shown {
    pub key: PlanKey,
    pub warning: Option<String>,
    pub review: bool,
    pub waits: bool,
}

impl Listed {
    pub fn plan(&self, key: &PlanKey) -> Option<&Plan> {
        self.plans.iter().find(|plan| plan.key == *key)
    }
}

/// What someone hears after a computer answered.
#[derive(Default)]
pub(super) struct Told {
    /// The report that has to come again.
    pub reads: Option<(Page, String)>,
    /// Words for someone who left the page.
    pub words: Option<String>,
}

#[derive(Default)]
pub(super) struct Checks {
    open: Option<Open>,
    /// Someone confirmed it, and the connection was busy.
    queued: Option<Asked>,
    /// The request on its way. Its answer comes here and not to Geni.
    pub(super) flight: Option<Asked>,
    /// What this phone ended, until its computer says so too.
    ended: Vec<(PlanKey, Instant)>,
    /// "Check status" while it is open.
    sheet: Option<status::Sheet>,
}

/// What wants to know something or has it changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asker {
    /// The page of a source on Scheduled.
    Page,
    /// "Check status".
    Sheet,
}

/// A request of the page or of the sheet, about one source.
#[derive(Clone)]
pub(super) struct Asked {
    by: Asker,
    key: PlanKey,
    query: Query,
}

/// What the computer of a source says about its checks to this phone.
struct Source {
    host: Host,
    service: togle_session::Service,
    /// The schedule on its computer. None from a host that lets no other
    /// device change it.
    job: Option<u64>,
    active: bool,
    away: bool,
    asked: Option<Instant>,
    /// What the computer offers this phone, and since when.
    report: Option<(Report, Instant)>,
    /// This phone may not set up checks there.
    refused: bool,
    /// How many questions in a row had no answer.
    lost: u8,
}

/// The page that is open.
struct Open {
    key: PlanKey,
    source: Source,
    removal: Option<Removal>,
}

struct Removal {
    reviewed: Reviewed,
    request: Request,
    /// Someone confirmed it.
    sent: bool,
    /// Why the computer did not do it.
    problem: Option<String>,
}

impl Source {
    fn new(source: &Check<'_>) -> Self {
        Self {
            host: Host {
                id: source.device.to_owned(),
                name: source.computer.to_owned(),
                server: source.server,
                scope: String::new(),
            },
            service: source.check.service,
            job: source.check.job,
            active: source.check.enabled,
            away: source.away,
            asked: None,
            report: None,
            refused: false,
            lost: 0,
        }
    }

    fn page(&self) -> Page {
        service_agents::page(self.service)
    }

    /// Nobody knows yet what this phone may do.
    fn waits(&self) -> bool {
        let answered = self.report.is_some() || self.refused;
        self.job.is_some() && !self.away && !answered && self.lost < 2
    }

    /// `runs` says that a check of it runs now.
    fn due(&self, now: Instant, runs: bool) -> bool {
        let every = if runs || self.lost == 1 { SOON } else { READ };
        let asked = self.asked;
        self.job.is_some()
            && !self.away
            && asked.is_none_or(|at| now.saturating_duration_since(at) >= every)
    }

    fn question(&mut self, now: Instant) -> Query {
        self.asked = Some(now);
        Query {
            host: self.host.clone(),
            request: Request::review(self.service),
        }
    }

    /// Keeps the answer to a question.
    fn answered(&mut self, response: Response, now: Instant) {
        self.refused = matches!(response, Response::Denied);
        match response {
            Response::Options(report) => {
                self.report = Some((report, now));
                self.lost = 0;
            }
            Response::Denied => (self.report, self.lost) = (None, 0),
            // What it said before stays until it answers again.
            _ => self.lost = self.lost.saturating_add(1),
        }
    }

    /// What the computer offered before counts no more.
    fn forget(&mut self) {
        (self.asked, self.report, self.lost) = (None, None, 0);
    }

    /// The report behind the page is older than this state of the schedule.
    fn outran(&self, state: Option<State>) -> bool {
        match state {
            Some(State::Scheduled) => !self.active,
            Some(State::Paused) => self.active,
            _ => false,
        }
    }
}

/// Why a change did not happen, in words. Nobody knows it for sure after a
/// lost answer.
fn problem(response: &Response, host: &Host, denied: &str) -> String {
    match response {
        Response::Changed => CHANGED.to_owned(),
        Response::Denied => denied.to_owned(),
        _ => format!(
            "Couldn’t confirm the change on {}. Check its current status before trying again.",
            host.name
        ),
    }
}

impl Open {
    fn new(source: &Check<'_>, key: PlanKey) -> Self {
        Self {
            key,
            source: Source::new(source),
            removal: None,
        }
    }

    /// The offer of the computer to end this very schedule.
    fn offer(&self) -> Option<&Candidate> {
        let job = self.source.job?;
        let (report, _) = self.source.report.as_ref()?;
        let mut choices = report.choices.iter();
        choices.find(|one| one.checks == Some(job))
    }

    /// Nobody knows yet what this phone may do.
    fn waits(&self) -> bool {
        self.source.waits()
    }

    fn due(&self, now: Instant) -> bool {
        let runs = self.offer().is_some_and(|one| one.state == State::Checking);
        self.source.due(now, runs)
    }

    /// Adds to the schedule what only its computer knows.
    fn describe(&self, plan: &mut Plan) {
        let Some(checks) = &mut plan.checks else {
            return;
        };
        if let Some((report, _)) = &self.source.report {
            checks.when = format!("{} · {}", check_times(checks.service), report.timezone);
        }
        match self.offer() {
            Some(offer) => {
                let report = self.source.report.as_ref();
                let (report, _) = report.expect("the offer is part of it");
                let worker = [&*checks.computer, &*report.folder, &*offer.name];
                checks.worker = worker.join(" · ");
                let ready = offer.allows(service_agents::Change::Remove);
                checks.fixed = (!ready).then(|| BUSY.into());
            }
            None if self.waits() => checks.fixed = None,
            None => {}
        }
    }

    fn shown(&self, plan: &Plan) -> Shown {
        let removal = self.removal.as_ref();
        let sent = removal.is_some_and(|removal| removal.sent);
        // Its right can end, or a check can start, while someone reads.
        let fixed = plan.checks.as_ref().and_then(|one| one.fixed.as_deref());
        let fixed = fixed.map(|why| if why == BUSY { BUSY } else { DENIED });
        Shown {
            key: self.key.clone(),
            warning: match removal {
                Some(_) if sent => None,
                Some(removal) => {
                    let problem = removal.problem.clone();
                    let problem = problem.or_else(|| removal.reviewed.issue(plan));
                    problem.or_else(|| fixed.map(str::to_owned))
                }
                None => plan.access.clone(),
            },
            review: removal.is_some(),
            waits: self.waits() || sent,
        }
    }
}

impl Checks {
    /// Follows what the computers share, and says what the task page shows of
    /// it. `selected` is the source whose page is open.
    pub(super) fn follow(&mut self, found: &[Check<'_>], selected: Option<&PlanKey>) -> Listed {
        let here = Here::now();
        self.ended.retain(|(key, at)| {
            let listed = |one: &Check<'_>| one.key() == *key && one.plan(here).is_some();
            at.elapsed() < LAGS && found.iter().any(listed)
        });
        let ended = |key: &PlanKey| self.ended.iter().any(|(one, _)| one == key);
        let plans = found.iter().filter_map(|one| one.plan(here));
        let mut plans: Vec<_> = plans.filter(|plan| !ended(&plan.key)).collect();
        let source = selected.and_then(|key| found.iter().find(|one| one.key() == *key));
        let page = source.zip(selected).and_then(|(source, key)| {
            let plan = plans.iter_mut().find(|plan| plan.key == *key)?;
            if self.open.as_ref().is_none_or(|open| open.key != *key) {
                self.open = Some(Open::new(source, key.clone()));
            }
            let open = self.open.as_mut()?;
            let known = &mut open.source;
            (known.active, known.away) = (source.check.enabled, source.away);
            open.describe(plan);
            Some(open.shown(plan))
        });
        if page.is_none() {
            self.open = None;
        }
        Listed { plans, page }
    }

    /// The page of a source is open that this report describes.
    pub(super) fn shows(&self, page: Page) -> bool {
        let open = self.open.as_ref();
        open.is_some_and(|open| open.source.page() == page)
    }

    /// Does what someone pressed on the page of a source.
    pub(super) fn press(&mut self, press: PlanPress, plan: &Plan) {
        let Some(open) = self.open.as_mut().filter(|open| open.key == plan.key) else {
            return;
        };
        match press {
            PlanPress::CheckStatus => {
                let page = open.source.page();
                self.sheet = Some(status::Sheet::new(page, Some(plan.key.clone())));
            }
            PlanPress::Remove => {
                let request = open.offer().map(|one| one.offer.clone());
                let request = request.zip(open.source.report.as_ref());
                let request = request.and_then(|(offer, (report, at))| {
                    let request = report.confirm(&offer, service_agents::Change::Remove)?;
                    Some((request, *at))
                });
                open.removal = request.map(|(request, at)| Removal {
                    reviewed: Reviewed {
                        plan: plan.clone(),
                        change: Change::Remove,
                        at,
                    },
                    request,
                    sent: false,
                    problem: None,
                });
            }
            PlanPress::Cancel => {
                open.removal.take_if(|removal| !removal.sent);
            }
            PlanPress::Confirm => {
                let shown = open.shown(plan);
                if shown.warning.is_some() || shown.waits {
                    return;
                }
                if let Some(removal) = &mut open.removal {
                    removal.sent = true;
                    self.queued = Some(Asked {
                        by: Asker::Page,
                        key: open.key.clone(),
                        query: Query {
                            host: open.source.host.clone(),
                            request: removal.request.clone(),
                        },
                    });
                }
            }
            _ => {}
        }
    }

    /// The next request, as soon as nothing else is on its way. The question
    /// comes again while the page is in front. A change goes out once.
    pub(super) fn next(&mut self, now: Instant, front: bool) -> Option<Query> {
        if self.flight.is_some() {
            return None;
        }
        let queued = self.queued.take();
        self.flight = queued.or_else(|| self.question(now, front));
        self.flight.as_ref().map(|asked| asked.query.clone())
    }

    fn question(&mut self, now: Instant, front: bool) -> Option<Asked> {
        if !front {
            return None;
        }
        // The sheet stands over the page, often on the same source.
        if let Some(sheet) = &mut self.sheet {
            let (key, query) = sheet.question(now)?;
            let by = Asker::Sheet;
            return Some(Asked { by, key, query });
        }
        let open = self.open.as_mut().filter(|open| open.due(now))?;
        Some(Asked {
            by: Asker::Page,
            key: open.key.clone(),
            query: open.source.question(now),
        })
    }

    /// The running request is one of this page.
    pub(super) fn flies(&self) -> bool {
        self.flight.is_some()
    }

    /// The computer did not answer. Nobody knows whether it did the change.
    pub(super) fn failed(&mut self, now: Instant) -> Told {
        self.received(Response::Unavailable, now)
    }

    pub(super) fn received(&mut self, response: Response, now: Instant) -> Told {
        let Some(Asked { by, key, query }) = self.flight.take() else {
            return Told::default();
        };
        let response = if query.request.accepts(&response) {
            response
        } else {
            Response::Unavailable
        };
        let writes = query.request.confirm.is_some();
        let page = service_agents::page(query.request.service);
        let reads = Some((page, query.host.id.clone()));
        if by == Asker::Sheet {
            let sheet = self.sheet.as_mut();
            let review = sheet.and_then(|sheet| sheet.review_of(&key));
            return match review {
                Some(review) if writes => {
                    review.changed(response);
                    Told { reads, words: None }
                }
                Some(review) => Told {
                    reads: review.answered(response, now).then_some(reads).flatten(),
                    words: None,
                },
                None if writes => Told {
                    reads,
                    words: match response {
                        Response::Accepted(_) => None,
                        _ => Some(problem(&response, &query.host, status::DENIED)),
                    },
                },
                None => Told::default(),
            };
        }
        let open = self.open.as_mut().filter(|open| open.key == key);
        if !writes {
            let Some(open) = open else {
                return Told::default();
            };
            open.source.answered(response, now);
            let state = open.offer().map(|one| one.state);
            return Told {
                reads: reads.filter(|_| open.source.outran(state)),
                words: None,
            };
        }
        if matches!(response, Response::Accepted(_)) {
            self.ended.push((key, now));
            return Told { reads, words: None };
        }
        let problem = problem(&response, &query.host, DENIED);
        let removal = open.and_then(|open| {
            open.source.forget();
            open.removal.as_mut()
        });
        let words = match removal {
            Some(removal) => {
                removal.sent = false;
                removal.problem = Some(problem);
                None
            }
            None => Some(problem),
        };
        Told { reads, words }
    }
}
