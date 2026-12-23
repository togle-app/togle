//! Agent work in Geni: what needs a decision, what happened, one session with
//! its open questions, and the review that stands before every change. The
//! window and the phone draw the same pages from what the host sends.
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
mod pages;
mod review;
#[cfg(test)]
mod tests;
pub(super) use answer::Below;
pub use answer::{Pick, answering};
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
    /// The window changes its own setting.
    Set(Setting),
}

enum Page {
    Decisions,
    Activity,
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
enum Press {
    Go(Go),
    Open(Page),
    Wish(Wish),
    /// Prepares the open review from the latest state.
    Again(Wish),
    Apply(Decision),
    Dismiss(String),
    Back,
}

/// Pages on top of each other. Back closes the upper one.
#[derive(Default)]
pub struct Work {
    available: bool,
    pages: Vec<Open>,
    opened: u64,
    overview: Option<Box<Overview>>,
    overview_at: Option<Instant>,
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
    asked: Option<Instant>,
    told: Option<String>,
    settled: Vec<String>,
    set: Option<Setting>,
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

    /// Opens a page that belongs here. Returns false for any other place.
    pub fn open(&mut self, place: Place) -> bool {
        let page = match place {
            _ if !self.available => return false,
            Place::Decisions => Page::Decisions,
            Place::Activity => Page::Activity,
            Place::Sessions => Page::Sessions {
                search: String::new(),
            },
            _ => return false,
        };
        self.start(page);
        true
    }

    /// Opens the review of a change that an answer offered.
    pub fn review(&mut self, review: Review) {
        self.start(Page::Review(Box::new(Form::new(review, false))));
    }

    /// Asks the host to prepare a review.
    pub fn wish(&mut self, wish: Wish) {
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
            Press::Go(go) => return Some(go),
            Press::Wish(wish) => self.wish(wish),
            _ => self.start(Page::Insight(id.to_owned())),
        }
        None
    }

    fn start(&mut self, page: Page) {
        self.close();
        self.push(page);
    }

    fn push(&mut self, page: Page) -> u64 {
        if self.pages.len() >= PAGES {
            self.pages.remove(0);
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
        if let Some(open) = self.pages.pop()
            && let Page::Review(form) = open.page
            && let Some(ticket) = form.leftover()
        {
            self.queued.push_back((0, Request::Discard { ticket }));
        }
        if let Some(open) = self.pages.last_mut() {
            open.read = None;
        }
    }

    pub fn close(&mut self) {
        while self.shown() && !self.writing() {
            self.back();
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

    /// The alerts below the conversation. The badge counts the unread ones.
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
            self.asked = Some(Instant::now());
            return Some(Request::Check { ticket });
        }
        let (page, request) = self.queued.pop_front().or_else(|| self.due(age))?;
        self.asked = Some(Instant::now());
        self.loading = Some((page, request.clone()));
        Some(request)
    }

    /// Something that was read too long ago.
    fn due(&self, age: Duration) -> Option<(u64, Request)> {
        if let Some(open) = self.pages.last() {
            let wait = if self.partial { SOON } else { PAGE };
            match &open.page {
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
            self.checking = Some(ticket);
            self.loading = Some((page, request));
            return;
        }
        self.checking = None;
        let now = Some(Instant::now());
        match (request, response) {
            (Request::Read { .. } | Request::Discard { .. }, _) => {}
            (_, Response::Overview { overview }) => {
                self.overview = Some(overview);
                self.overview_at = now;
                self.problem = None;
            }
            (
                _,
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
            (_, Response::Session { detail }) => {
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
                self.told = Some(text).filter(|text| !text.is_empty());
                self.set = setting;
                self.overview_at = None;
                self.pages.clear();
            }
            (Request::Apply { .. }, Response::Changed { text, kept }) => {
                self.refuse(page, text, kept);
            }
            (_, Response::Changed { text, .. }) => {
                if let Some(open) = self.page(page) {
                    open.read = now;
                    open.problem = Some(text);
                }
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
            Request::Apply { .. } => return self.refuse(page, problem, false),
            Request::Read { .. } | Request::Discard { .. } => return,
            Request::Overview | Request::Dismiss { .. } => {
                self.overview_at = now;
                self.problem = Some(problem.clone());
            }
            Request::Sessions => self.sessions_at = now,
            _ => {}
        }
        if let Some(open) = self.page(page) {
            open.read = now;
            open.problem = Some(problem);
        }
    }

    /// The host started again, or the connection to it broke.
    pub fn interrupt(&mut self) {
        if matches!(self.loading, Some((_, Request::Apply { .. }))) {
            self.failed(INTERRUPTED.into());
        }
        self.loading = None;
        self.checking = None;
        self.queued.clear();
        self.overview_at = None;
        self.sessions_at = None;
        for open in &mut self.pages {
            open.read = None;
            if let Page::Wish(wish) = &open.page {
                let wish = wish.clone();
                self.queued.push_back((open.id, Request::Prepare { wish }));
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
        self.pages.iter_mut().find(|open| open.id == id)
    }

    fn put_review(&mut self, page: u64, review: Review) {
        let form = Form::new(review, true);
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
        if let Some(Open {
            page: Page::Review(form),
            ..
        }) = self.page(page)
        {
            form.refuse(problem, kept);
        }
    }

    fn press(&mut self, press: Press) -> Option<Go> {
        match press {
            Press::Go(go) => return Some(go),
            Press::Open(page) => {
                self.push(page);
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
                let ticket = form.apply();
                self.queued
                    .push_back((open.id, Request::Apply { ticket, decision }));
            }
            Press::Dismiss(insight) => {
                if let Some(overview) = &mut self.overview {
                    overview.insights.retain(|row| row.id != insight);
                }
                if matches!(self.pages.last(), Some(open) if matches!(open.page, Page::Insight(_)))
                {
                    self.back();
                }
                self.queued.push_back((0, Request::Dismiss { insight }));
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
            busy: locked || open.reading(&data),
        };
        let (back, press) = frame.show(ui, |ui| open.show(ui, density, &data, !locked));
        if back {
            self.back();
            return None;
        }
        self.press(press?)
    }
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
