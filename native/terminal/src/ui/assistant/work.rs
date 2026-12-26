//! Agent work in Geni: what its computer found and did, one session with its
//! open questions, and the review that stands before every change. The window
//! and the phone draw the same pages from what the host sends. What waits and
//! what happened are lists of the app, which read them from here.
use super::Density;
use crate::ui::page;
use egui::Ui;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use togle_session::{
    geni_work::{
        Decision, Detail, Insight, InsightKind, Overview, Place, Request, Response, Review,
        Setting, Show, Wish,
    },
    goals::{GoalTarget, SessionUpdate},
};

mod answer;
mod links;
mod location;
mod pages;
mod review;
#[cfg(test)]
mod tests;
pub(super) use answer::Below;
pub use answer::{Pick, link};
pub use links::destination;
use review::Form;

/// An open page is read again after this long.
const PAGE: Duration = Duration::from_secs(4);
/// Paired computers still answer, or carry a change out.
const SOON: Duration = Duration::from_millis(600);
const PAGES: usize = 12;
const INTERRUPTED: &str = "Connection interrupted. Check the session before you try again.";
const UNKNOWN: &str = "Togle on that computer gave an unknown answer. Update it and try again.";

/// Where a press on one of these pages leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Go {
    /// The agent itself, on the computer that runs it.
    Session(GoalTarget),
    Show(Show),
}

enum Page {
    /// One alert, by its name.
    Insight(String),
    Sessions {
        search: String,
    },
    Session {
        target: GoalTarget,
        detail: Option<Box<Detail>>,
    },
    /// The host still prepares this review.
    Wish(Wish),
    Review(Box<Form>),
}

struct Open {
    /// A late answer belongs to the page that asked for it.
    id: u64,
    page: Page,
    problem: Option<String>,
    read: Option<Instant>,
}

/// What someone wants from the page that is on top.
#[derive(Clone)]
enum Press {
    Go(Go),
    /// Reads a session without opening it.
    Read(GoalTarget),
    Wish(Wish),
    /// Prepares the open review from the latest state.
    Again(Wish),
    Apply(Decision),
    /// Takes another option of the open review.
    Choose {
        pick: usize,
        option: usize,
    },
    /// Leaves a session of the open review out, or takes it in again.
    Skip(usize),
    Dismiss(String),
    Back,
}

/// Pages on top of each other. Back closes the upper one.
#[derive(Default)]
pub struct Work {
    available: bool,
    pages: Vec<Open>,
    /// The review that someone approved below an answer. It has no page.
    approved: Option<Open>,
    /// Why that did not work.
    refused: Option<String>,
    opened: u64,
    overview: Option<Box<Overview>>,
    overview_at: Option<Instant>,
    /// Where the activity before the overview goes on. Absent until someone
    /// asked for it, and empty inside after its last part.
    next: Option<Option<String>>,
    problem: Option<String>,
    sessions: Option<Vec<SessionUpdate>>,
    sessions_at: Option<Instant>,
    /// Paired computers still answer.
    partial: bool,
    missing: Vec<String>,
    queued: VecDeque<(u64, Request)>,
    loading: Option<(u64, Request)>,
    /// Another computer carries the request out. It is asked with this ticket.
    checking: Option<String>,
    in_flight_check: Option<String>,
    asked: Option<Instant>,
    told: Option<String>,
    settled: Vec<String>,
    set: Option<Setting>,
    opening: Option<location::Opening>,
    location: Option<super::SessionLocation>,
}

/// What the pages read. All of it comes from the host.
struct Data<'a> {
    name: &'a str,
    host: &'a str,
    overview: Option<&'a Overview>,
    problem: Option<&'a str>,
    sessions: Option<&'a [SessionUpdate]>,
    missing: &'a [String],
}

impl Work {
    pub fn configure(&mut self, available: bool) {
        if self.available != available {
            *self = Self {
                available,
                ..Self::default()
            };
        }
    }

    pub fn available(&self) -> bool {
        self.available
    }

    pub fn shown(&self) -> bool {
        !self.pages.is_empty()
    }

    /// Opens the review of a change that an answer offered.
    pub fn review(&mut self, review: Review) {
        self.start(Page::Review(Box::new(Form::new(review, false))));
    }

    /// Whether an answer can show the whole review, so a yes there is enough.
    /// Any other one needs its page.
    pub fn plain(review: &Review) -> bool {
        review.words.is_none()
            && review.picks.is_empty()
            && review.sessions.is_empty()
            && review.keep.is_none()
            && review.quote.is_none()
            && review.said.is_none()
            && review.caution.is_none()
            && review.notes.is_empty()
            && !review.danger
    }

    /// Carries out a plain review after a yes below its answer.
    pub fn approve(&mut self, review: Review) {
        if !self.available || self.writing() || !Self::plain(&review) {
            return;
        }
        let mut form = Form::new(review, false);
        let decision = Decision::default();
        let Some(ticket) = form.apply(&decision) else {
            return;
        };
        self.opened += 1;
        self.refused = None;
        self.approved = Some(Open {
            id: self.opened,
            page: Page::Review(Box::new(form)),
            problem: None,
            read: None,
        });
        self.queued
            .push_back((self.opened, Request::Apply { ticket, decision }));
    }

    /// Someone said no to a review below its answer.
    pub fn decline(&mut self, ticket: String) {
        if self.available {
            self.queued.push_back((0, Request::Discard { ticket }));
        }
    }

    /// The review that is on its way after a yes below its answer.
    pub fn approving(&self) -> Option<&str> {
        match &self.approved.as_ref()?.page {
            Page::Review(form) => form.applying(),
            _ => None,
        }
    }

    /// Why a change that was approved below its answer did not happen.
    pub fn take_refused(&mut self) -> Option<String> {
        self.refused.take()
    }

    /// Asks the host to prepare a review.
    pub fn wish(&mut self, wish: Wish) {
        if !self.available || self.writing() {
            return;
        }
        self.start(Page::Wish(wish.clone()));
        self.queued
            .push_back((self.opened, Request::Prepare { wish }));
    }

    pub fn session(&mut self, target: GoalTarget) {
        self.start(Page::Session {
            target,
            detail: None,
        });
    }

    /// What a row about an alert opens. One agent opens itself.
    pub fn insight(&mut self, id: &str) -> Option<Go> {
        let overview = self.overview.as_deref()?;
        let insight = overview.insights.iter().find(|insight| insight.id == id)?;
        if let [session] = insight.sources.as_slice()
            && waits(insight.kind)
        {
            return Some(Go::Session(session.target.clone()));
        }
        match pages::act(insight) {
            Some(Press::Go(go)) => return Some(go),
            Some(Press::Wish(wish)) => self.wish(wish),
            _ => self.finding(id),
        }
        None
    }

    /// Opens everything about an alert, with all that someone can do about it.
    pub fn finding(&mut self, id: &str) {
        self.start(Page::Insight(id.to_owned()));
    }

    /// Forgets an alert. Its computer doesn't name it again.
    pub fn dismiss(&mut self, insight: String) {
        if !self.available {
            return;
        }
        if let Some(overview) = &mut self.overview {
            overview.insights.retain(|row| row.id != insight);
        }
        self.queued.push_back((0, Request::Dismiss { insight }));
    }

    /// Reads the activity before the entries that are known.
    pub fn earlier(&mut self) {
        if self.available && !self.reads_earlier() {
            let before = self.next.clone().flatten().unwrap_or_default();
            self.queued.push_back((0, Request::Activity { before }));
        }
    }

    pub fn reads_earlier(&self) -> bool {
        let earlier = |(_, request): &(u64, Request)| matches!(request, Request::Activity { .. });
        self.loading.iter().chain(&self.queued).any(earlier)
    }

    fn start(&mut self, page: Page) {
        if !self.available || self.writing() {
            return;
        }
        self.close();
        self.push(page);
    }

    fn push(&mut self, page: Page) -> u64 {
        self.cancel_opening();
        if self.pages.len() >= PAGES {
            let expired = self.pages.remove(0);
            self.leave(expired);
        }
        self.opened += 1;
        self.pages.push(Open {
            id: self.opened,
            page,
            problem: None,
            read: None,
        });
        self.opened
    }

    /// A change is on its way. Its page stays until it is known what
    /// happened.
    pub fn writing(&self) -> bool {
        let writes = |(_, request): &(u64, Request)| matches!(request, Request::Apply { .. });
        self.loading.as_ref().is_some_and(writes) || self.queued.iter().any(writes)
    }

    pub fn reload_reason(&self) -> Option<&'static str> {
        let edited = |open: &Open| matches!(&open.page, Page::Review(form) if form.dirty());
        if self.writing() {
            Some("Wait for the change to finish")
        } else if self.pages.iter().any(edited) {
            Some("Finish or close the review that you edited")
        } else {
            None
        }
    }

    pub fn back(&mut self) {
        if self.writing() {
            return;
        }
        self.cancel_opening();
        if let Some(open) = self.pages.pop() {
            self.leave(open);
        }
        if let Some(open) = self.pages.last_mut() {
            open.read = None;
        }
    }

    fn leave(&mut self, open: Open) {
        // Work prepared for a page that was closed before the request
        // left the client must not start on a later visit.
        self.queued.retain(|(id, _)| *id != open.id);
        if let Page::Review(form) = open.page
            && let Some(ticket) = form.leftover()
        {
            self.queued.push_back((0, Request::Discard { ticket }));
        }
    }

    pub fn close(&mut self) {
        while self.shown() && !self.writing() {
            self.back();
        }
    }

    /// A confirmation can be queued behind a read. Leaving the page must
    /// cancel that tap, while a change already sent still needs its receipt.
    pub fn leave_foreground(&mut self) {
        self.cancel_opening();
        if let Some(index) = self
            .queued
            .iter()
            .position(|(_, request)| matches!(request, Request::Apply { .. }))
            && let Some((page, _)) = self.queued.remove(index)
        {
            self.refuse(page, "Change not sent. Review it again.".into(), true);
        }
    }

    /// The part of Togle that the upper page belongs to. Without one it is
    /// about agents.
    pub fn place(&self) -> Option<Place> {
        match &self.pages.last()?.page {
            Page::Review(form) => form.place(),
            Page::Wish(Wish::CloseTodo { .. }) => Some(Place::Todo),
            _ => None,
        }
    }

    pub fn overview(&self) -> Option<&Overview> {
        self.overview.as_deref()
    }

    /// The alerts that wait for someone. The badge counts the unread ones.
    /// `covered` names agents that have a row of their own.
    pub fn notices(&self, covered: impl Fn(&GoalTarget) -> bool) -> Vec<&Insight> {
        let insights = self.overview.iter().flat_map(|overview| &overview.insights);
        insights
            .filter(|insight| {
                let own = matches!(insight.sources.as_slice(), [row] if covered(&row.target));
                insight.notable() && !(own && waits(insight.kind))
            })
            .collect()
    }

    /// The alerts that can wait. They stand beside what happened and count
    /// nowhere.
    pub fn suggestions(&self) -> impl Iterator<Item = &Insight> {
        let insights = self.overview.iter().flat_map(|overview| &overview.insights);
        insights.filter(|insight| !insight.notable())
    }

    /// These alerts were on the screen.
    pub fn read(&mut self, ids: Vec<String>) {
        let Some(overview) = &mut self.overview else {
            return;
        };
        let mut new = false;
        for insight in &mut overview.insights {
            if insight.unread && ids.contains(&insight.id) {
                insight.unread = false;
                new = true;
            }
        }
        if new {
            self.queued.push_back((0, Request::Read { insights: ids }));
        }
    }

    /// The next request. The overview is read again when it is older than
    /// `age`.
    pub fn take_request(&mut self, age: Duration) -> Option<Request> {
        if !self.available {
            return None;
        }
        if self.loading.is_some() {
            if !old(self.asked, SOON) {
                return None;
            }
            let ticket = self.checking.take()?;
            self.in_flight_check = Some(ticket.clone());
            self.asked = Some(Instant::now());
            return Some(Request::Check { ticket });
        }
        let (page, request) = self.queued.pop_front().or_else(|| self.due(age))?;
        self.asked = Some(Instant::now());
        self.in_flight_check = None;
        self.loading = Some((page, request.clone()));
        Some(request)
    }

    /// Continue polling a submitted write, but don't start any new reads
    /// or apply an old tap when a page is hidden.
    pub fn pending(&self) -> bool {
        self.loading.is_some() || !self.queued.is_empty()
    }

    pub fn ready_to_send(&self) -> bool {
        self.loading.is_none() && !self.queued.is_empty()
    }

    /// A paired reply is useful only to the request that sent it.
    pub fn expects(&self, request: &Request) -> bool {
        self.loading.as_ref().is_some_and(|(_, active)| {
            self.checking.is_none()
                && match request {
                    Request::Check { ticket } => self.in_flight_check.as_ref() == Some(ticket),
                    _ => self.in_flight_check.is_none() && request == active,
                }
        })
    }

    /// Something that was read too long ago.
    fn due(&self, age: Duration) -> Option<(u64, Request)> {
        if let Some(open) = self.pages.last() {
            let wait = if self.partial { SOON } else { PAGE };
            match &open.page {
                Page::Review(_) | Page::Wish(_) => return None,
                Page::Sessions { .. } if old(self.sessions_at, wait) => {
                    return Some((open.id, Request::Sessions));
                }
                Page::Session { target, .. } if old(open.read, PAGE) => {
                    let target = target.clone();
                    return Some((open.id, Request::Session { target }));
                }
                _ => {}
            }
        }
        let checking = self.overview().is_some_and(|overview| overview.checking);
        let wait = if checking { SOON.min(age) } else { age };
        old(self.overview_at, wait).then_some((0, Request::Overview))
    }

    pub fn receive(&mut self, response: Response) {
        let Some((page, request)) = self.loading.take() else {
            return;
        };
        if let Response::Checking { ticket } = response {
            if !valid_ticket(&ticket) {
                self.loading = Some((page, request));
                self.failed(UNKNOWN.into());
                return;
            }
            self.checking = Some(ticket);
            self.loading = Some((page, request));
            return;
        }
        self.checking = None;
        let now = Some(Instant::now());
        match (request, response) {
            (Request::Read { .. } | Request::Discard { .. }, _) => {}
            (Request::Activity { .. }, Response::Activity { entries, next }) => {
                self.next = Some(next);
                if let Some(overview) = &mut self.overview {
                    pages::join(&mut overview.activity, entries);
                    overview.earlier = matches!(self.next, Some(Some(_)));
                }
            }
            (Request::Overview | Request::Dismiss { .. }, Response::Overview { mut overview }) => {
                if let (Some(next), Some(last)) = (self.next.take(), self.overview.take()) {
                    pages::join(&mut overview.activity, last.activity);
                    overview.earlier = next.is_some();
                    self.next = Some(next);
                }
                self.overview = Some(overview);
                self.overview_at = now;
                self.problem = None;
            }
            (
                Request::Sessions,
                Response::Sessions {
                    rows,
                    checking,
                    missing,
                },
            ) => {
                self.sessions = Some(rows);
                self.sessions_at = now;
                self.partial = checking;
                self.missing = missing;
                if let Some(open) = self.page(page) {
                    open.problem = None;
                }
            }
            (Request::Session { target }, Response::Session { detail })
                if target.same(&detail.session.target) =>
            {
                if let Some(open) = self.page(page) {
                    open.read = now;
                    open.problem = None;
                    open.page = Page::Session {
                        target: detail.session.target.clone(),
                        detail: Some(detail),
                    };
                }
            }
            (Request::Prepare { .. }, Response::Review { review }) => {
                self.put_review(page, *review);
            }
            // A part of it is done. The rest needs another look.
            (Request::Apply { ticket, .. }, Response::Review { review }) => {
                self.settled.push(ticket);
                self.put_review(page, *review);
            }
            (Request::Apply { ticket, .. }, Response::Done { text, setting, .. }) => {
                self.settled.push(ticket);
                if let Some(setting) = &setting
                    && !self.page(page).is_some_and(
                        |open| matches!(&open.page, Page::Review(form) if form.approved(setting)),
                    )
                {
                    self.refuse(page, UNKNOWN.into(), false);
                    return;
                }
                self.told = Some(text).filter(|text| !text.is_empty());
                self.set = setting;
                self.overview_at = None;
                self.sessions_at = None;
                self.pages.clear();
                self.approved = None;
            }
            (Request::Apply { ticket, .. }, Response::Changed { text, kept }) => {
                if !kept {
                    self.settled.push(ticket);
                }
                self.refuse(page, text, kept);
            }
            (request, Response::Changed { text, .. }) => {
                self.loading = Some((page, request));
                self.failed(text);
            }
            (request, _) => {
                self.loading = Some((page, request));
                self.failed(UNKNOWN.into());
            }
        }
    }

    /// Nobody knows whether the last request arrived.
    pub fn failed(&mut self, problem: String) {
        let Some((page, request)) = self.loading.take() else {
            return;
        };
        self.checking = None;
        let now = Some(Instant::now());
        match request {
            Request::Apply { ticket, .. } => {
                self.settled.push(ticket);
                return self.refuse(page, problem, false);
            }
            Request::Read { .. } | Request::Discard { .. } => return,
            Request::Overview | Request::Dismiss { .. } => {
                self.overview = None;
                self.overview_at = now;
                self.problem = Some(problem.clone());
            }
            Request::Sessions => {
                self.sessions = None;
                self.missing.clear();
                self.partial = false;
                self.sessions_at = now;
            }
            _ => {}
        }
        if let Some(open) = self.page(page) {
            open.read = now;
            if let Page::Session { detail, .. } = &mut open.page {
                *detail = None;
            }
            open.problem = Some(problem);
        }
    }

    /// The host started again, or the connection to it broke.
    pub fn interrupt(&mut self) {
        self.cancel_opening();
        if matches!(self.loading, Some((_, Request::Apply { .. }))) {
            self.failed(INTERRUPTED.into());
        }
        self.loading = None;
        self.checking = None;
        self.queued.clear();
        self.overview = None;
        self.sessions = None;
        self.set = None;
        self.overview_at = None;
        self.sessions_at = None;
        for open in self.pages.iter_mut().chain(&mut self.approved) {
            open.read = None;
            match &mut open.page {
                Page::Review(form) => form.refuse(INTERRUPTED.into(), false),
                Page::Wish(_) => open.problem = Some(INTERRUPTED.into()),
                Page::Session { detail, .. } => *detail = None,
                _ => {}
            }
        }
    }

    /// What a finished change did, for the line above the composer.
    pub fn take_told(&mut self) -> Option<String> {
        self.told.take()
    }

    /// The tickets of reviews that were used.
    pub fn take_settled(&mut self) -> Vec<String> {
        std::mem::take(&mut self.settled)
    }

    /// A setting of the window that a person just allowed.
    pub fn take_setting(&mut self) -> Option<Setting> {
        self.set.take()
    }

    fn page(&mut self, id: u64) -> Option<&mut Open> {
        let mut open = self.pages.iter_mut().chain(&mut self.approved);
        open.find(|open| open.id == id)
    }

    fn put_review(&mut self, page: u64, review: Review) {
        let form = Form::new(review, true);
        // What is left of a change needs a look at its page.
        let rest = self.approved.take_if(|open| open.id == page);
        self.pages.extend(rest);
        match self.page(page) {
            Some(open) => {
                open.problem = None;
                open.page = Page::Review(Box::new(form));
            }
            None => {
                if let Some(ticket) = form.leftover() {
                    self.queued.push_back((0, Request::Discard { ticket }));
                }
            }
        }
    }

    fn refuse(&mut self, page: u64, problem: String, kept: bool) {
        if self.approved.take_if(|open| open.id == page).is_some() {
            self.refused = Some(problem);
        } else if let Some(Open {
            page: Page::Review(form),
            ..
        }) = self.page(page)
        {
            form.refuse(problem, kept);
        }
    }

    /// The review on top.
    fn form(&mut self) -> Option<&mut Form> {
        match &mut self.pages.last_mut()?.page {
            Page::Review(form) => Some(form),
            _ => None,
        }
    }

    fn press(&mut self, press: Press) -> Option<Go> {
        if self.writing() {
            return None;
        }
        match press {
            Press::Go(go) => return Some(go),
            Press::Read(target) => {
                self.push(Page::Session {
                    target,
                    detail: None,
                });
            }
            Press::Wish(wish) => {
                let page = self.push(Page::Wish(wish.clone()));
                self.queued.push_back((page, Request::Prepare { wish }));
            }
            Press::Again(wish) => {
                let open = self.pages.last_mut()?;
                open.page = Page::Wish(wish.clone());
                open.problem = None;
                self.queued.push_back((open.id, Request::Prepare { wish }));
            }
            Press::Apply(decision) => {
                let open = self.pages.last_mut()?;
                let Page::Review(form) = &mut open.page else {
                    return None;
                };
                let ticket = form.apply(&decision)?;
                self.queued
                    .push_back((open.id, Request::Apply { ticket, decision }));
            }
            Press::Choose { pick, option } => self.form()?.choose(pick, option),
            Press::Skip(at) => self.form()?.skip(at),
            Press::Dismiss(insight) => {
                self.back();
                self.dismiss(insight);
            }
            Press::Back => self.back(),
        }
        None
    }

    /// The upper page. `name` is the assistant and `host` the computer that
    /// runs it.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        (name, host): (&str, &str),
    ) -> Option<Go> {
        let locked = self.writing();
        let first = self.pages.len() == 1;
        let data = Data {
            name,
            host,
            overview: self.overview.as_deref(),
            problem: self.problem.as_deref(),
            sessions: self.sessions.as_deref(),
            missing: &self.missing,
        };
        let open = self.pages.last_mut()?;
        let frame = page::Page {
            density,
            id: ui.id().with(("geni-work", open.id)),
            back: if first { "Back to Ask Geni" } else { "Back" },
            locked,
            busy: locked || self.opening.is_some() || open.reading(&data),
        };
        let mut seen = Vec::new();
        let (back, press) = frame.show(ui, |ui| {
            ui.push_id(open.id, |ui| open.show(ui, &data, !locked, &mut seen))
                .inner
        });
        if back {
            self.back();
            return None;
        }
        let go = press.and_then(|press| self.press(press));
        if !seen.is_empty() {
            self.read(seen);
        }
        go
    }
}

fn valid_ticket(ticket: &str) -> bool {
    ticket.len() == 32 && ticket.bytes().all(|c| c.is_ascii_hexdigit())
}

fn old(at: Option<Instant>, age: Duration) -> bool {
    at.is_none_or(|at| at.elapsed() >= age)
}

/// One agent waits for a person.
fn waits(kind: InsightKind) -> bool {
    matches!(
        kind,
        InsightKind::Waiting | InsightKind::Blocked | InsightKind::Question
    )
}
