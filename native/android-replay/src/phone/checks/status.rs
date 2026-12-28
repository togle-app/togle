//! "Check status" on a phone: when the sources of the Inbox or the calendar
//! were checked, and what this phone may do with their checks. It stands over
//! the page that someone opens it from. The computer of a source reviews
//! every change before it makes it.
use super::{Asked, Asker, Check, Checks, Source, problem};
use eframe::egui::{Context, Id};
use std::time::Instant;
use togle_native_terminal::{
    lend,
    pages::{
        accounts::Area,
        inbox::Here,
        jobs::{PlanKey, checks::AWAY},
        status::{
            self as page, Body, CHANGED, Control, Details, ELSEWHERE, EXPIRED, READING, REVIEW,
            Status, StatusAction,
        },
    },
    theme::palette,
    ui::assistant::setup::{Query, Suggestion},
    view,
};
use togle_session::{
    InboxAccess, Service,
    group_reports::Page,
    service_agents::{Candidate, Change, Response, State},
};

pub(super) const DENIED: &str = "This phone may not change these checks anymore.";
/// The computer keeps the numbers of its allowance from this phone.
const UNSEEN: &str = "The assigned agent is busy, or its Codex allowance is low or not known.";

/// What else this phone knows about the sources.
pub(in crate::phone) struct Known<'a> {
    /// Whether it reads only summaries of a computer.
    pub summary: &'a dyn Fn(&str) -> bool,
    /// The agent that answers about a source here.
    pub agent: &'a dyn Fn(&Check<'_>) -> Option<InboxAccess>,
}

/// Where someone goes on from the sheet.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::phone) enum Next {
    Geni(Suggestion),
    /// The computer of an agent and the agent.
    Agent(String, InboxAccess),
}

/// The sheet while it is open.
pub(super) struct Sheet {
    page: Page,
    /// One source, or all of them.
    chosen: Option<PlanKey>,
    review: Option<Review>,
}

/// What someone decides on for the chosen source.
pub(super) struct Review {
    key: PlanKey,
    source: Source,
    /// Why nobody can act before the computer is asked again.
    stale: Option<String>,
    /// A change waits for its answer.
    sent: bool,
}

impl Review {
    fn new(source: &Check<'_>) -> Self {
        Self {
            key: source.key(),
            source: Source::new(source),
            stale: None,
            sent: false,
        }
    }

    /// The agent that has this very schedule.
    fn offer(&self) -> Option<&Candidate> {
        let job = self.source.job?;
        let (report, _) = self.source.report.as_ref()?;
        report.choices.iter().find(|one| one.is_for(job))
    }

    fn due(&self, now: Instant) -> bool {
        let runs = self.offer().is_some_and(|one| one.state == State::Checking);
        !self.sent && self.stale.is_none() && self.source.due(now, runs)
    }

    /// Keeps the answer to a question. True when the list is older than it.
    pub fn answered(&mut self, response: Response, now: Instant) -> bool {
        let seen = |review: &Self| review.offer().map(|one| (one.state, one.name.clone()));
        let before = seen(self);
        self.source.answered(response, now);
        let after = seen(self);
        let state = after.as_ref().map(|(state, _)| *state);
        let ran = matches!(before, Some((State::Checking, _)));
        // A check that starts or ends changes nothing about the schedule.
        let same = before == after || ran || state == Some(State::Checking);
        if before.is_some() && !self.source.refused && !same {
            self.stale = Some(CHANGED.to_owned());
        }
        ran && state != Some(State::Checking) || self.source.outran(state)
    }

    /// Keeps what became of a change.
    pub fn changed(&mut self, response: Response) {
        self.sent = false;
        self.source.forget();
        match response {
            Response::Accepted(_) => {}
            Response::Denied => self.source.refused = true,
            _ => self.stale = Some(problem(&response, &self.source.host, DENIED)),
        }
    }

    /// The request for "Check once" or for the other button. Its computer
    /// compares it with what someone saw here.
    fn confirm(&mut self, once: bool, now: Instant) -> Option<Query> {
        if self.sent || self.stale.is_some() || self.source.away {
            return None;
        }
        let (report, at) = self.source.report.as_ref()?;
        if now.saturating_duration_since(*at) >= REVIEW {
            return None;
        }
        let offer = self.offer()?;
        let change = if once {
            Change::CheckOnce
        } else {
            offer.offers()
        };
        let request = report.confirm(&offer.offer, change)?;
        self.sent = true;
        Some(Query {
            host: self.source.host.clone(),
            request,
        })
    }

    fn control(&self, now: Instant) -> Control {
        let (source, computer) = (&self.source, &self.source.host.name);
        let there = || Control::Reason(format!("Manage this check on {computer}."));
        if source.away {
            return Control::Reason(AWAY.into());
        }
        if source.job.is_none() {
            return there();
        }
        if self.sent {
            return Control::Waiting(format!("Waiting for {computer} to confirm…"));
        }
        if source.refused {
            return Control::Reason(format!(
                "This phone can read reports. Allow background check setup on {computer} to manage checks."
            ));
        }
        if let Some(words) = &self.stale {
            return Control::Stale(words.clone());
        }
        let Some((report, at)) = &source.report else {
            return if source.waits() {
                Control::Waiting(READING.into())
            } else {
                there()
            };
        };
        if now.saturating_duration_since(*at) >= REVIEW {
            return Control::Stale(EXPIRED.into());
        }
        let Some(offer) = self.offer() else {
            return there();
        };
        if offer.state == State::ManagedElsewhere {
            return Control::Reason(ELSEWHERE.into());
        }
        // The facts above name a repository that it reads.
        let profile = offer.profile();
        let tool = match profile.split_once(" · Codex") {
            Some((name, rest)) => format!("Codex · {name}{rest}"),
            None => profile.to_owned(),
        };
        let mut checks = page::Checks::offered(source.service, report, offer, tool, computer);
        let hidden = offer.remaining.is_none() && !report.reading;
        if hidden && offer.state != State::Checking {
            checks.problem = checks.problem.map(|_| UNSEEN.to_owned());
        }
        Control::Checks(Box::new(checks))
    }
}

impl Known<'_> {
    /// Nobody can open the agent of a computer that is away.
    fn agent_of(&self, source: &Check<'_>) -> Option<InboxAccess> {
        (!source.away).then(|| (self.agent)(source)).flatten()
    }
}

impl Sheet {
    pub fn new(page: Page, chosen: Option<PlanKey>) -> Self {
        Self {
            page,
            chosen,
            review: None,
        }
    }

    /// The question about the chosen source, when it is due.
    pub fn question(&mut self, now: Instant) -> Option<(PlanKey, Query)> {
        let review = self.review.as_mut().filter(|review| review.due(now))?;
        Some((review.key.clone(), review.source.question(now)))
    }

    /// The review of this source, while someone looks at it.
    pub fn review_of(&mut self, key: &PlanKey) -> Option<&mut Review> {
        self.review.as_mut().filter(|review| review.key == *key)
    }

    /// Follows what the computers share about the chosen source.
    fn follow(&mut self, source: Option<&Check<'_>>) {
        let Some(source) = source else {
            self.review = None;
            return;
        };
        let review = self.review.take().filter(|one| one.key == source.key());
        let mut review = review.unwrap_or_else(|| Review::new(source));
        let known = &mut review.source;
        (known.active, known.away) = (source.check.enabled, source.away);
        self.review = Some(review);
    }

    fn content(&self, sources: &[Check<'_>], known: &Known<'_>, now: Instant) -> Status {
        let here = Here::now();
        let chosen = self.chosen.as_ref();
        let source = chosen.and_then(|key| sources.iter().find(|one| one.key() == *key));
        let body = match source.zip(self.review.as_ref()) {
            Some((source, review)) => {
                let stands = source.standing(here);
                let agent = known.agent_of(source).map(|_| {
                    let area = Area::of(source.check.service).name();
                    format!("Open {} {area} agent", stands.account)
                });
                Body::Source(Box::new(Details {
                    source: stands.source(),
                    facts: stands.facts(),
                    warning: stands.warning(),
                    summary_only: source.check.service != Service::Calendar
                        && (known.summary)(source.device),
                    control: review.control(now),
                    agent,
                    geni: !source.away && !review.source.refused,
                    // Its profile and folder stay on the computer.
                    failed: None,
                    terminal: None,
                }))
            }
            None if chosen.is_some() => {
                Body::Nothing("This source is unavailable to this device.".into())
            }
            None if sources.is_empty() => {
                Body::Nothing("No connected sources are available here.".into())
            }
            None => {
                let rows = sources.iter().map(|one| one.standing(here).source());
                Body::List(rows.collect())
            }
        };
        Status {
            area: match self.page {
                Page::Inbox => "Inbox",
                Page::Meetings => "Calendar",
            },
            back: chosen.is_some(),
            body,
            tools: false,
            foot: page::foot(
                match source {
                    Some(source) => source.check.held,
                    None => sources.iter().all(|one| one.check.held),
                },
                here.zone_name(),
            ),
        }
    }
}

impl Checks {
    /// Opens the sheet on all sources of the Inbox or the calendar.
    pub(in crate::phone) fn open_status(&mut self, page: Page) {
        self.sheet = Some(Sheet::new(page, None));
    }

    pub(in crate::phone) fn close_status(&mut self) {
        self.sheet = None;
    }

    /// The sources that the open sheet is about.
    pub(in crate::phone) fn status(&self) -> Option<Page> {
        self.sheet.as_ref().map(|sheet| sheet.page)
    }

    /// Shows the sheet while it is open, and says where someone goes from it.
    pub(in crate::phone) fn show_status(
        &mut self,
        ctx: &Context,
        sources: &[Check<'_>],
        known: &Known<'_>,
    ) -> Option<Next> {
        let mut next = None;
        lend::open(
            self,
            |checks| &mut checks.sheet,
            |checks, sheet| {
                let (stays, goes) = checks.draw_status(ctx, sheet, sources, known);
                next = goes;
                stays
            },
        );
        next
    }

    /// Draws the sheet, and says whether it stays and where someone goes.
    fn draw_status(
        &mut self,
        ctx: &Context,
        sheet: &mut Sheet,
        sources: &[Check<'_>],
        known: &Known<'_>,
    ) -> (bool, Option<Next>) {
        let now = Instant::now();
        let chosen = sheet.chosen.as_ref();
        let source = chosen.and_then(|key| sources.iter().find(|one| one.key() == *key));
        sheet.follow(source);
        let content = sheet.content(sources, known, now);
        let width = ctx.content_rect().width();
        let p = palette(&ctx.style().visuals);
        let dialog = page::status(p, &content, width);
        let seen = view::dialog(ctx, Id::new("phone-status"), true, dialog);
        let mut next = None;
        let mut open = true;
        for action in seen.actions {
            ctx.request_repaint();
            match action {
                StatusAction::All => *sheet = Sheet::new(sheet.page, None),
                StatusAction::Source(at) => {
                    *sheet = Sheet::new(sheet.page, sources.get(at).map(Check::key));
                }
                StatusAction::Refresh => {
                    if let Some(review) = &mut sheet.review {
                        review.stale = None;
                        review.source.forget();
                    }
                }
                StatusAction::Once | StatusAction::Primary => {
                    self.confirm(sheet, action == StatusAction::Once, now);
                }
                StatusAction::Geni => {
                    next = source
                        .and_then(|one| Suggestion::manage(one.check.service, Some(one.computer)))
                        .map(Next::Geni);
                    open = false;
                }
                StatusAction::Agent => {
                    let agent = source.and_then(|one| known.agent_of(one).zip(Some(one.device)));
                    next = agent.map(|(access, host)| Next::Agent(host.to_owned(), access));
                    open = next.is_none();
                }
                StatusAction::Close => open = false,
                // Only a computer offers its own terminal.
                StatusAction::Tools | StatusAction::Terminal(_) => {}
            }
        }
        (open, next)
    }

    /// Sends the change that someone pressed, once.
    fn confirm(&mut self, sheet: &mut Sheet, once: bool, now: Instant) {
        let Some(review) = &mut sheet.review else {
            return;
        };
        if let Some(query) = review.confirm(once, now) {
            self.queued = Some(Asked {
                by: Asker::Sheet,
                key: review.key.clone(),
                query,
            });
        }
    }
}

#[cfg(test)]
impl Checks {
    /// What the open sheet offers for its source.
    pub(super) fn control(&mut self, sources: &[Check<'_>]) -> Control {
        let (summary, agent) = (|_: &str| false, |_: &Check<'_>| None);
        self.details(
            sources,
            &Known {
                summary: &summary,
                agent: &agent,
            },
        )
        .control
    }

    pub(super) fn details(&mut self, sources: &[Check<'_>], known: &Known<'_>) -> Details {
        let sheet = self.sheet.as_mut().expect("the sheet is open");
        let key = sheet.chosen.clone().expect("a source is chosen");
        sheet.follow(sources.iter().find(|one| one.key() == key));
        let Body::Source(details) = sheet.content(sources, known, Instant::now()).body else {
            panic!("the source is not there");
        };
        *details
    }

    /// Someone presses "Check once" or the other button.
    pub(super) fn press_status(&mut self, once: bool) {
        let mut sheet = self.sheet.take().expect("the sheet is open");
        self.confirm(&mut sheet, once, Instant::now());
        self.sheet = Some(sheet);
    }

    pub(super) fn refresh_status(&mut self) {
        let review = self.sheet.as_mut().and_then(|sheet| sheet.review.as_mut());
        let review = review.expect("a source is chosen");
        review.stale = None;
        review.source.forget();
    }

    /// The last question was long ago.
    pub(super) fn waited(&mut self) {
        let review = self.sheet.as_mut().and_then(|sheet| sheet.review.as_mut());
        review.expect("a source is chosen").source.asked = None;
    }
}
