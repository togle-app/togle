use super::*;
use crate::phone::projects::Services;
use serde_json::json;
use std::panic::{AssertUnwindSafe, catch_unwind};
use togle_native_terminal::pages::{
    jobs::checks::{AWAY, FIXED},
    status::{self as page, Control, ELSEWHERE, EXPIRED, REVIEW},
};
use togle_session::{InboxAccess, InboxTarget, Service, service_agents::Change as Order};

const JOB: u64 = 21;

/// What two computers share. Only the first one has checks.
struct Shares {
    /// What the checks read.
    service: Service,
    services: Services,
    checks: Checks,
    selected: Option<PlanKey>,
}

impl Shares {
    fn new() -> Self {
        Self::of(Service::Email)
    }

    fn of(service: Service) -> Self {
        let mut services = Services::default();
        let devices = [("pc", "Studio PC"), ("vps", "VEGA")];
        let devices = devices.map(|(id, name)| (id.to_owned(), name.to_owned()));
        services.configure(&devices, true);
        let mut shares = Self {
            service,
            services,
            checks: Checks::default(),
            selected: None,
        };
        shares.report(true, false, Some(JOB));
        shares
    }

    fn report(&mut self, enabled: bool, paused: bool, job: Option<u64>) {
        let now = Here::now().now.timestamp();
        let mut check = json!({
            "source": format!("{} · Work", self.service.label()),
            "service": self.service, "state": "finished",
            "checked_at": now - 900, "enabled": enabled, "partial": false,
            "next_at": enabled.then_some(now + 3600), "paused": paused,
        });
        if let Some(job) = job {
            check["job"] = json!(job);
        }
        let list = json!({"checks": [check], "items": [], "agents": []});
        let list = serde_json::from_value(list).unwrap();
        let report = Some(Shared::Inbox(list));
        self.services.receive("pc", Page::Inbox, report);
    }

    fn listed(&mut self) -> Listed {
        let found = of(self.services.feed(Page::Inbox), |device| device == "vps");
        let listed = self.checks.follow(&found, self.selected.as_ref());
        if self.selected.is_none() {
            self.selected = listed.plans.first().map(|plan| plan.key.clone());
        }
        listed
    }

    /// The page of the source, with why nobody can end its checks here.
    fn page(&mut self) -> (Shown, Option<String>) {
        let listed = self.listed();
        let listed = match listed.page {
            Some(_) => listed,
            None => self.listed(),
        };
        let fixed = listed.plans[0].checks.as_ref().unwrap().fixed.clone();
        (listed.page.expect("the page is open"), fixed)
    }

    fn press(&mut self, press: PlanPress) {
        let listed = self.listed();
        self.checks.press(press, &listed.plans[0]);
    }

    /// The question about this phone's right goes out and gets this answer.
    fn answers(&mut self, response: Response) -> Told {
        let query = self.checks.next(Instant::now(), true).expect("it asks");
        assert_eq!(query.request, Request::review(self.service));
        assert_eq!(query.host.id, "pc");
        self.checks.received(response, Instant::now())
    }

    /// The change that someone confirmed goes out.
    fn sends(&mut self) -> String {
        let query = self.checks.next(Instant::now(), true).expect("it sends");
        let confirm = query.request.confirm.expect("it is no question");
        assert_eq!(confirm.change, Order::Remove);
        confirm.offer
    }

    /// "Check status" opens on the source.
    fn opens_status(&mut self) {
        self.page();
        self.press(PlanPress::CheckStatus);
        assert!(matches!(self.control(), Control::Waiting(_)));
    }

    fn control(&mut self) -> Control {
        let found = of(self.services.feed(Page::Inbox), |device| device == "vps");
        self.checks.control(&found)
    }

    /// What someone can press there.
    fn buttons(&mut self) -> page::Checks {
        match self.control() {
            Control::Checks(checks) => *checks,
            Control::Reason(words) | Control::Stale(words) | Control::Waiting(words) => {
                panic!("nothing to press: {words}")
            }
        }
    }

    fn reason(&mut self) -> String {
        match self.control() {
            Control::Reason(words) => words,
            _ => panic!("someone can change it here"),
        }
    }

    fn stale(&mut self) -> String {
        match self.control() {
            Control::Stale(words) => words,
            _ => panic!("the review is still good"),
        }
    }

    /// The change that goes out, if there is one.
    fn changes(&mut self) -> Option<Order> {
        let query = self.checks.next(Instant::now(), true)?;
        query.request.confirm.map(|confirm| confirm.change)
    }

    fn asks_again(&mut self) {
        self.checks.open.as_mut().unwrap().source.asked = None;
    }
}

fn offer(letter: &str, state: State, checks: Option<u64>) -> Response {
    Response::Options(Report {
        service: Service::Email,
        issued: 7,
        folder: "storefront".into(),
        timezone: "Europe/Berlin".into(),
        reading: false,
        choices: vec![Candidate {
            key: "a".repeat(64),
            offer: letter.repeat(64),
            name: "work-codex · Codex".into(),
            remaining: Some(60),
            ready: true,
            state,
            checks,
            job: None,
            github: None,
        }],
        reserve: 20,
        tools: Some(vec!["search_threads".into()]),
        cli: None,
    })
}

/// The same from a host that names the schedule of every agent.
fn stands(letter: &str, state: State) -> Response {
    let Response::Options(mut report) = offer(letter, state, None) else {
        unreachable!();
    };
    report.choices[0].job = Some(JOB);
    Response::Options(report)
}

#[test]
fn the_page_says_what_its_computer_offers() {
    let mut shares = Shares::new();
    let listed = shares.listed();
    assert_eq!(listed.plans[0].title, "Work Email checks");
    assert!(listed.page.is_none());
    let (page, fixed) = shares.page();
    assert!(page.waits && !page.review && fixed.is_none());

    shares.answers(offer("b", State::Scheduled, Some(JOB)));
    let listed = shares.listed();
    assert!(!listed.page.unwrap().waits);
    let checks = listed.plans[0].checks.clone().unwrap();
    assert_eq!(checks.when, "Weekdays at 9:00 AM · Europe/Berlin");
    assert_eq!(checks.worker, "Studio PC · storefront · work-codex · Codex");
    assert_eq!(checks.fixed, None);
    // It asks again later, and only while the page is in front.
    assert!(shares.checks.next(Instant::now(), true).is_none());
    shares.asks_again();
    assert!(shares.checks.next(Instant::now(), false).is_none());

    shares.press(PlanPress::Remove);
    shares.answers(offer("b", State::Checking, Some(JOB)));
    let (page, fixed) = shares.page();
    assert_eq!(fixed.as_deref(), Some(BUSY));
    assert_eq!(page.warning.as_deref(), Some(BUSY));
}

#[test]
fn only_the_device_that_set_them_up_can_end_the_checks() {
    // Another device has them, or this phone has no right to set any up.
    for answer in [
        offer("b", State::ManagedElsewhere, None),
        offer("b", State::Scheduled, Some(JOB + 1)),
        Response::Denied,
    ] {
        let mut shares = Shares::new();
        shares.page();
        shares.answers(answer);
        let (page, fixed) = shares.page();
        assert_eq!(fixed.as_deref(), Some(FIXED));
        assert!(!page.waits);
        shares.press(PlanPress::Remove);
        assert!(!shares.page().0.review);
    }
    // One lost question says nothing.
    let mut shares = Shares::new();
    shares.page();
    shares.answers(Response::Unavailable);
    let (page, fixed) = shares.page();
    assert!(page.waits && fixed.is_none());
    shares.asks_again();
    shares.answers(Response::Unavailable);
    let (page, fixed) = shares.page();
    assert!(!page.waits && fixed.as_deref() == Some(FIXED));
    // An older host gets no question.
    let mut shares = Shares::new();
    shares.report(true, false, None);
    let (page, fixed) = shares.page();
    assert_eq!(fixed.as_deref(), Some(FIXED));
    assert!(!page.waits && shares.checks.next(Instant::now(), true).is_none());
    // A right that ends during the review ends the review.
    let mut shares = Shares::new();
    shares.page();
    shares.answers(offer("b", State::Scheduled, Some(JOB)));
    shares.press(PlanPress::Remove);
    shares.asks_again();
    shares.answers(Response::Denied);
    let (page, _) = shares.page();
    assert!(page.review);
    assert_eq!(page.warning.as_deref(), Some(DENIED));
    shares.press(PlanPress::Confirm);
    assert!(!shares.page().0.waits);
}

#[test]
fn a_confirmed_removal_goes_out_once_and_leaves_the_list() {
    let mut shares = Shares::new();
    shares.page();
    shares.answers(offer("b", State::Scheduled, Some(JOB)));
    shares.press(PlanPress::Remove);
    let (page, _) = shares.page();
    assert!(page.review && page.warning.is_none() && !page.waits);
    shares.press(PlanPress::Confirm);
    shares.press(PlanPress::Confirm);
    shares.press(PlanPress::Cancel);
    let (page, _) = shares.page();
    assert!(page.review && page.waits);
    assert_eq!(shares.sends(), "b".repeat(64));
    assert!(shares.checks.next(Instant::now(), true).is_none());

    let told = shares
        .checks
        .received(Response::Accepted(Order::Remove), Instant::now());
    assert_eq!(told.reads, Some((Page::Inbox, "pc".into())));
    // Its computer still names the schedule in its last report.
    assert!(shares.listed().plans.is_empty());
    shares.report(false, false, Some(JOB));
    assert!(shares.listed().plans.is_empty());
    // Someone sets the checks up again.
    shares.report(true, false, Some(JOB));
    assert_eq!(shares.listed().plans.len(), 1);
}

/// SRC-10. The review belongs to the schedule that someone saw.
#[test]
fn a_schedule_that_changed_needs_a_new_review() {
    let mut shares = Shares::new();
    shares.page();
    shares.answers(offer("b", State::Scheduled, Some(JOB)));
    shares.press(PlanPress::Remove);
    // The computer pauses it. The answer about the right comes first.
    shares.asks_again();
    let told = shares.answers(offer("c", State::Paused, Some(JOB)));
    assert!(told.reads.is_some(), "the list has to be read again");
    shares.report(false, true, Some(JOB));
    let (page, fixed) = shares.page();
    assert_eq!(page.warning.as_deref(), Some(CHANGED));
    assert!(fixed.is_none());
    shares.press(PlanPress::Confirm);
    assert!(shares.checks.next(Instant::now(), true).is_none());

    shares.press(PlanPress::Cancel);
    shares.press(PlanPress::Remove);
    let listed = shares.listed();
    assert_eq!(listed.plans[0].checks.as_ref().unwrap().next, "Paused");
    let page = listed.page.unwrap();
    assert!(page.review && page.warning.is_none());
    shares.press(PlanPress::Confirm);
    assert_eq!(shares.sends(), "c".repeat(64));
}

#[test]
fn a_refused_removal_says_why_and_is_not_sent_again() {
    let unsure = "Couldn’t confirm the change on Studio PC. \
                  Check its current status before trying again.";
    for (answer, words) in [
        (Response::Changed, CHANGED),
        (Response::Denied, DENIED),
        (Response::Unavailable, unsure),
        // An answer to something else says nothing about this change.
        (Response::Accepted(Order::Pause), unsure),
    ] {
        let mut shares = Shares::new();
        shares.page();
        shares.answers(offer("b", State::Scheduled, Some(JOB)));
        shares.press(PlanPress::Remove);
        shares.press(PlanPress::Confirm);
        shares.sends();
        let told = shares.checks.received(answer, Instant::now());
        assert!(told.reads.is_some() && told.words.is_none());
        let (page, _) = shares.page();
        assert_eq!(page.warning.as_deref(), Some(words));
        // Nobody can remove it until the computer says how it stands now.
        assert!(page.review && page.waits);
        shares.press(PlanPress::Confirm);
        shares.answers(offer("c", State::Scheduled, Some(JOB)));
        shares.press(PlanPress::Cancel);
        shares.press(PlanPress::Remove);
        assert_eq!(shares.page().0.warning, None);
    }
}

#[test]
fn someone_who_left_the_page_hears_what_became_of_it() {
    let mut shares = Shares::new();
    shares.page();
    shares.answers(offer("b", State::Scheduled, Some(JOB)));
    shares.press(PlanPress::Remove);
    shares.press(PlanPress::Confirm);
    let key = shares.selected.take();
    let found = of(shares.services.feed(Page::Inbox), |_| false);
    shares.checks.follow(&found, None);
    let query = shares.checks.next(Instant::now(), false).unwrap();
    assert!(query.request.confirm.is_some());
    let told = shares.checks.failed(Instant::now());
    assert!(told.words.unwrap().starts_with("Couldn’t confirm"));
    shares.selected = key;
    assert!(!shares.page().0.review);
}

#[test]
fn a_computer_that_stopped_answering_keeps_its_checks_on_the_list() {
    let mut shares = Shares::new();
    shares.page();
    shares.services.failed(Page::Inbox, "pc");
    let (page, fixed) = shares.page();
    assert_eq!(page.warning.as_deref(), Some(AWAY));
    assert_eq!(fixed.as_deref(), Some(FIXED));
    assert!(shares.checks.next(Instant::now(), true).is_none());
}

/// SRC-01. A press goes out once, for what the computer offered last.
#[test]
fn the_sheet_pauses_and_checks_what_its_computer_offers() {
    let mut shares = Shares::new();
    shares.opens_status();
    shares.answers(stands("b", State::Scheduled));
    let seen = shares.buttons();
    assert_eq!(seen.primary, Some(("Pause checks".into(), true)));
    assert!(seen.once && seen.problem.is_none());
    assert_eq!(seen.run, "Run on Studio PC · storefront");
    // Nothing goes out before someone presses.
    assert_eq!(shares.changes(), None);

    shares.checks.press_status(false);
    shares.checks.press_status(false);
    shares.checks.press_status(true);
    assert!(matches!(shares.control(), Control::Waiting(_)));
    assert_eq!(shares.changes(), Some(Order::Pause));
    let accepted = Response::Accepted(Order::Pause);
    let told = shares.checks.received(accepted, Instant::now());
    assert_eq!(told.reads, Some((Page::Inbox, "pc".into())));
    assert!(told.words.is_none());
    shares.answers(stands("c", State::Paused));
    assert_eq!(
        shares.buttons().primary,
        Some(("Resume checks".into(), true))
    );
    assert_eq!(shares.changes(), None);

    // A check starts and ends. That changes nothing about the schedule.
    shares.report(false, true, Some(JOB));
    shares.checks.press_status(true);
    assert_eq!(shares.changes(), Some(Order::CheckOnce));
    let accepted = Response::Accepted(Order::CheckOnce);
    shares.checks.received(accepted, Instant::now());
    shares.answers(stands("d", State::Checking));
    let seen = shares.buttons();
    assert!(!seen.once && seen.problem.is_some());
    shares.checks.waited();
    let told = shares.answers(stands("e", State::Paused));
    assert!(told.reads.is_some(), "it brought a new report");
    assert!(shares.buttons().once);
}

/// A computer can offer one agent with another source too. The buttons stay
/// with the schedule that is there.
#[test]
fn the_sheet_never_moves_a_check_to_another_source() {
    let mut shares = Shares::of(Service::Github);
    shares.opens_status();
    let Response::Options(mut report) = stands("b", State::Scheduled) else {
        unreachable!();
    };
    let repository = "northstar/storefront";
    report.service = Service::Github;
    let own = &mut report.choices[0];
    let other = Candidate {
        key: "d".repeat(64),
        offer: "d".repeat(64),
        state: State::Available,
        job: None,
        ..own.clone()
    };
    own.name = Candidate::through_github(&own.name, repository);
    own.github = Some(repository.into());
    report.choices.insert(0, other);
    shares.answers(Response::Options(report));
    let seen = shares.buttons();
    assert_eq!(seen.primary, Some(("Pause checks".into(), true)));
    // The facts above the buttons name the repository.
    assert_eq!(seen.tool, "Codex · work-codex");
    shares.checks.press_status(true);
    let query = shares.checks.next(Instant::now(), true).unwrap();
    let confirm = query.request.confirm.unwrap();
    assert_eq!(
        (confirm.change, confirm.offer),
        (Order::CheckOnce, "b".repeat(64))
    );
}

/// SRC-07. An approval holds for what someone saw.
#[test]
fn the_sheet_acts_on_nothing_that_changed_or_is_old() {
    let mut shares = Shares::new();
    shares.opens_status();
    shares.answers(stands("b", State::Scheduled));
    shares.checks.waited();
    shares.answers(stands("c", State::Paused));
    assert_eq!(shares.stale(), CHANGED);
    shares.checks.press_status(false);
    assert_eq!(shares.changes(), None);
    shares.checks.refresh_status();
    shares.answers(stands("d", State::Paused));
    shares.checks.press_status(false);
    assert_eq!(shares.changes(), Some(Order::Resume));

    // Its computer changed the schedule before the press arrived.
    shares.checks.received(Response::Changed, Instant::now());
    assert_eq!(shares.stale(), CHANGED);
    assert_eq!(shares.changes(), None);
    shares.checks.refresh_status();
    let query = shares.checks.next(Instant::now(), true);
    assert!(query.unwrap().request.confirm.is_none());
    let old = Instant::now() - REVIEW;
    shares.checks.received(stands("e", State::Paused), old);
    assert_eq!(shares.stale(), EXPIRED);
    shares.checks.press_status(false);
    assert_eq!(shares.changes(), None);

    // Nobody knows what became of a change without an answer.
    shares.checks.refresh_status();
    shares.answers(stands("f", State::Paused));
    shares.checks.press_status(true);
    assert_eq!(shares.changes(), Some(Order::CheckOnce));
    let told = shares.checks.failed(Instant::now());
    assert!(told.reads.is_some() && told.words.is_none());
    assert!(shares.stale().starts_with("Couldn’t confirm the change"));
    assert_eq!(shares.changes(), None);
}

/// SRC-05 and SRC-06. Reading a report gives no right to change its checks.
#[test]
fn the_sheet_says_why_this_phone_changes_nothing() {
    let mut shares = Shares::new();
    shares.opens_status();
    shares.answers(Response::Denied);
    assert_eq!(
        shares.reason(),
        "This phone can read reports. Allow background check setup on Studio PC to manage checks."
    );
    // The right comes back, and the original account is verified first.
    shares.checks.waited();
    shares.answers(stands("b", State::Reauthorize));
    let seen = shares.buttons();
    assert_eq!(
        seen.primary,
        Some(("Verify again and schedule".into(), true))
    );
    assert!(seen.warning.is_some());
    shares.checks.press_status(false);
    assert_eq!(shares.changes(), Some(Order::Schedule));
    let told = shares.checks.received(Response::Denied, Instant::now());
    assert!(told.words.is_none());
    assert!(shares.reason().starts_with("This phone can read reports."));

    for (answer, words) in [
        (stands("b", State::ManagedElsewhere), ELSEWHERE),
        // An older host doesn't say which schedule this is.
        (
            offer("b", State::Paused, None),
            "Manage this check on Studio PC.",
        ),
    ] {
        let mut shares = Shares::new();
        shares.opens_status();
        shares.answers(answer);
        assert_eq!(shares.reason(), words);
        shares.checks.press_status(true);
        assert_eq!(shares.changes(), None);
    }
    let mut shares = Shares::new();
    shares.opens_status();
    for _ in 0..2 {
        shares.checks.waited();
        shares.answers(Response::Unavailable);
    }
    assert_eq!(shares.reason(), "Manage this check on Studio PC.");
    shares.services.failed(Page::Inbox, "pc");
    assert_eq!(shares.reason(), AWAY);
}

#[test]
fn the_sheet_names_no_number_that_its_computer_keeps() {
    let mut shares = Shares::new();
    shares.opens_status();
    let Response::Options(mut report) = stands("b", State::Paused) else {
        unreachable!();
    };
    (report.choices[0].ready, report.choices[0].remaining) = (false, None);
    shares.answers(Response::Options(report));
    let seen = shares.buttons();
    assert!(!seen.once && seen.reading.is_none());
    assert_eq!(
        seen.problem.as_deref(),
        Some("The assigned agent is busy, or its Codex allowance is low or not known.")
    );
    shares.checks.press_status(false);
    assert_eq!(shares.changes(), None);
}

/// Only a computer that is there and shares its agent offers it.
#[test]
fn the_sheet_leads_to_the_agent_that_this_phone_may_ask() {
    let mut shares = Shares::new();
    shares.opens_status();
    let access = InboxAccess {
        grant: "d".repeat(32),
        target: InboxTarget {
            job: JOB,
            version: 1,
            update: None,
        },
    };
    let button = |shares: &mut Shares, shared: Option<&InboxAccess>| {
        let found = of(shares.services.feed(Page::Inbox), |_| false);
        let known = status::Known {
            summary: &|_| shared.is_none(),
            agent: &|_| shared.cloned(),
        };
        let details = shares.checks.details(&found, &known);
        (details.agent, details.summary_only)
    };
    let words = Some("Open Work Inbox agent".to_owned());
    assert_eq!(button(&mut shares, Some(&access)), (words, false));
    assert_eq!(button(&mut shares, None), (None, true));
    shares.services.failed(Page::Inbox, "pc");
    assert_eq!(button(&mut shares, Some(&access)).0, None);
}

/// This screen has none of Togle's fonts, so the frame fails at the first word
/// of the sheet.
#[test]
fn the_sheet_is_still_open_after_a_frame_that_failed() {
    let mut shares = Shares::new();
    shares.opens_status();
    let found = of(shares.services.feed(Page::Inbox), |_| false);
    let known = status::Known {
        summary: &|_| false,
        agent: &|_| None,
    };
    let checks = &mut shares.checks;
    let ctx = eframe::egui::Context::default();
    let drawn = catch_unwind(AssertUnwindSafe(|| {
        ctx.run(Default::default(), |ctx| {
            checks.show_status(ctx, &found, &known);
        })
    }));
    assert!(drawn.is_err());
    assert!(matches!(shares.control(), Control::Waiting(_)));
}

#[test]
fn someone_who_closed_the_sheet_hears_what_became_of_a_change() {
    let mut shares = Shares::new();
    shares.opens_status();
    shares.answers(stands("b", State::Scheduled));
    shares.checks.press_status(false);
    shares.checks.close_status();
    assert_eq!(shares.changes(), Some(Order::Pause));
    let told = shares.checks.failed(Instant::now());
    assert!(told.words.unwrap().starts_with("Couldn’t confirm"));
    assert!(told.reads.is_some());
}
