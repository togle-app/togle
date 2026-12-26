use super::*;
use std::cell::{Cell, RefCell};
use togle_session::account_plan::{Answer, Feature, Features, Subscription};

const DAY: u64 = 86_400_000;
const NOW: u64 = 1_800_000_000_000;
/// The clock of the service is wrong by a year here, and that must not matter.
const THERE: u64 = NOW - 365 * DAY;

/// Stands in for the account service. Nothing here goes to the network.
struct Fake {
    access: RefCell<Result<Access, NoAnswer>>,
    /// The hint of the service about the next question.
    again: Cell<Option<u64>>,
    /// The relay of an account that keeps the devices itself, and what it was
    /// asked to end.
    group: RefCell<Result<GroupAccess, NoGroupAccess>>,
    ends: RefCell<Vec<String>>,
    /// What a request to switch remote access on does.
    resumes: Cell<Result<(), NoAnswer>>,
    resumed: Cell<usize>,
    waits: Cell<Result<bool, NoAnswer>>,
    down: Cell<bool>,
    asked: RefCell<Vec<Waitlist>>,
}

impl Service for Fake {
    fn access(&self, _: &AccountSession, _: u64) -> Result<AccountReport, NoAnswer> {
        if self.down.get() {
            return Err(NoAnswer::Unavailable);
        }
        let access = self.access.borrow().clone()?;
        Ok(AccountReport {
            access,
            waitlisted: self.waits.get().unwrap_or_default(),
            again: self.again.get(),
        })
    }

    fn resume(&self, _: &AccountSession, _: u64) -> Result<(), NoAnswer> {
        self.resumed.set(self.resumed.get() + 1);
        self.resumes.get()?;
        if let Ok(access) = &mut *self.access.borrow_mut() {
            access.blocked = None;
        }
        Ok(())
    }

    fn group(&self, _: &AccountSession, _: u64) -> Result<GroupAccess, NoGroupAccess> {
        self.group.borrow().clone()
    }

    fn resume_group(
        &self,
        _: &AccountSession,
        _: u64,
        revision: &str,
    ) -> Result<GroupAccess, NoGroupAccess> {
        self.ends.borrow_mut().push(revision.into());
        let now = self.group.borrow().clone()?;
        if now.revision == revision {
            Ok(now)
        } else {
            Err(NoGroupAccess::Changed)
        }
    }

    fn waitlist(&self, _: &AccountSession, _: u64, request: Waitlist) -> Result<bool, NoAnswer> {
        if self.down.get() {
            return Err(NoAnswer::Unavailable);
        }
        self.asked.borrow_mut().push(request);
        let waits = self.waits.get()?;
        let waits = match request {
            Waitlist::Read => waits,
            Waitlist::Join => true,
            Waitlist::Leave => false,
        };
        self.waits.set(Ok(waits));
        Ok(waits)
    }
}

fn session(user: &str) -> Result<AccountSession> {
    let account = Account::new("https://fixture.togle.app", "test-public")?;
    let saved = serde_json::json!({
        "access": "access", "refresh": "refresh", "expires_at": NOW + 90 * DAY,
        "email": "fixture@example.com", "user": user, "origin": "https://fixture.togle.app",
    });
    account.restore(&saved.to_string())
}

fn free() -> Access {
    Access {
        as_of: THERE,
        ..Access::default()
    }
}

fn paid() -> Access {
    Access {
        pro: true,
        subscription: Subscription::Active,
        paid_until: Some(THERE + 30 * DAY),
        features: Features {
            studio: true,
            remote_access: true,
            hosted_monitoring: true,
            live_assistance: true,
            history_sync: true,
        },
        ..free()
    }
}

fn service(access: Result<Access, NoAnswer>) -> Fake {
    Fake {
        access: RefCell::new(access),
        again: Cell::new(None),
        group: RefCell::new(Err(NoGroupAccess::Unavailable)),
        ends: RefCell::default(),
        resumes: Cell::new(Ok(())),
        resumed: Cell::new(0),
        waits: Cell::new(Ok(false)),
        down: Cell::new(false),
        asked: RefCell::default(),
    }
}

/// Asks the service when that is due and keeps the answer, as the worker does.
fn answer(plans: &Plans, service: &Fake, request: PlanRequest, at: u64) -> Result<PlanState> {
    if let Some(turn) = plans.due("one", request, at, 0) {
        let told = ask(service, &session("one")?, at, request, &plans.seen());
        plans.receive(turn, told, 0);
    }
    Ok(plans.state("one", at, Relay::Unknown))
}

/// The next question may go out again.
fn later(plans: &Plans) {
    plans.0.lock().unwrap().tried = None;
}

#[test]
fn an_account_without_an_answer_is_neither_free_nor_pro() -> Result<()> {
    let (plans, service) = (Plans::default(), service(Err(NoAnswer::Missing)));
    let turn = plans.due("one", PlanRequest::Show, NOW, 0).unwrap();
    let reads = plans.state("one", NOW, Relay::Unknown);
    assert_eq!(reads.standing, Standing::Reading);
    let told = ask(
        &service,
        &session("one")?,
        NOW,
        PlanRequest::Show,
        &plans.seen(),
    );
    plans.receive(turn, told, 0);
    let state = plans.state("one", NOW, Relay::Unknown);
    assert_eq!(state.standing, Standing::Unavailable);
    assert_eq!(state.has(Feature::Studio), Answer::Unknown);
    // The waitlist works on its own.
    assert!(state.takes_waitlist());
    let state = answer(&plans, &service, PlanRequest::JoinWaitlist, NOW)?;
    assert_eq!(
        (state.waitlisted, state.standing),
        (Some(true), Standing::Unavailable)
    );
    // It is not asked again at once, but later it is.
    assert!(plans.due("one", PlanRequest::Show, NOW, 0).is_none());
    later(&plans);
    *service.access.borrow_mut() = Ok(free());
    let state = answer(&plans, &service, PlanRequest::Show, NOW)?;
    assert_eq!(state.has(Feature::Studio), Answer::No);
    Ok(())
}

#[test]
fn an_outage_after_pro_is_unknown_and_no_cancellation() -> Result<()> {
    let (plans, service) = (Plans::default(), service(Ok(paid())));
    assert!(answer(&plans, &service, PlanRequest::Show, NOW)?.pro());
    service.down.set(true);
    let state = answer(&plans, &service, PlanRequest::Read, NOW)?;
    assert_eq!(state.standing, Standing::Unavailable);
    assert!(!state.pro() && state.has(Feature::Studio) == Answer::Unknown);
    // The next question changes nothing before it has an answer.
    later(&plans);
    let turn = plans.due("one", PlanRequest::Show, NOW, 0).unwrap();
    let state = plans.state("one", NOW, Relay::Unknown);
    assert_eq!(state.standing, Standing::Unavailable);
    service.down.set(false);
    let told = ask(
        &service,
        &session("one")?,
        NOW,
        PlanRequest::Show,
        &plans.seen(),
    );
    plans.receive(turn, told, 0);
    assert!(plans.state("one", NOW, Relay::Unknown).pro());
    Ok(())
}

#[test]
fn a_deadline_that_passes_by_the_clock_of_the_service_asks_again() -> Result<()> {
    let soon = Access {
        paid_until: Some(THERE + 60_000),
        ..paid()
    };
    let (plans, service) = (Plans::default(), service(Ok(soon)));
    assert!(answer(&plans, &service, PlanRequest::Show, NOW)?.pro());
    assert!(
        plans
            .due("one", PlanRequest::Show, NOW + 59_999, 0)
            .is_none()
    );
    let after = NOW + 60_000;
    let state = plans.state("one", after, Relay::Unknown);
    assert_eq!(state.standing, Standing::Reading);
    *service.access.borrow_mut() = Ok(Access {
        subscription: Subscription::Expired,
        as_of: THERE + 60_000,
        paid_until: Some(THERE + 60_000),
        ..free()
    });
    let state = answer(&plans, &service, PlanRequest::Show, after)?;
    assert_eq!(state.access().unwrap().subscription, Subscription::Expired);
    assert_eq!(state.has(Feature::LiveAssistance), Answer::No);
    // An end that is over asks no more than any other answer.
    assert!(plans.due("one", PlanRequest::Show, after, 0).is_none());
    Ok(())
}

#[test]
fn a_reply_after_a_switch_of_accounts_comes_too_late() -> Result<()> {
    let (plans, service) = (Plans::default(), service(Ok(paid())));
    let first = plans.due("one", PlanRequest::Show, NOW, 0).unwrap();
    let second = plans.due("two", PlanRequest::Show, NOW, 0).unwrap();
    let told = ask(
        &service,
        &session("one")?,
        NOW,
        PlanRequest::Show,
        &plans.seen(),
    );
    plans.receive(first, told, 0);
    let state = plans.state("two", NOW, Relay::Unknown);
    assert_eq!(state.standing, Standing::Reading);
    *service.access.borrow_mut() = Ok(free());
    let told = ask(
        &service,
        &session("two")?,
        NOW,
        PlanRequest::Show,
        &plans.seen(),
    );
    plans.receive(second, told, 0);
    let state = plans.state("two", NOW, Relay::Unknown);
    assert_eq!(state.standing, Standing::Known(free()));
    // The first account starts from nothing when it comes back.
    assert!(plans.due("one", PlanRequest::Show, NOW, 0).is_some());
    let state = plans.state("one", NOW, Relay::Unknown);
    assert_eq!(
        (state.standing, state.waitlisted),
        (Standing::Reading, None)
    );
    Ok(())
}

#[test]
fn a_stale_press_cannot_change_another_account_or_another_service() -> Result<()> {
    for request in [
        PlanRequest::JoinWaitlist,
        PlanRequest::LeaveWaitlist,
        PlanRequest::ResumeRemote,
    ] {
        let (plans, service) = (Plans::default(), service(Ok(paid())));
        plans.use_scope("first".into());
        assert!(answer(&plans, &service, PlanRequest::Show, NOW)?.pro());
        plans.use_scope("first".into());
        assert!(plans.due("one", PlanRequest::Show, NOW, 0).is_none());
        plans.use_scope("another".into());
        let state = answer(&plans, &service, request, NOW)?;
        assert!(!state.pro() && !state.busy);
        assert_eq!(state.problem.as_deref(), Some(ACCOUNT_CHANGED));
        assert!(plans.due("two", request, NOW, 0).is_none());
        assert!(plans.due("two", PlanRequest::Show, NOW, 0).is_some());
        assert!(service.asked.borrow().is_empty() && service.resumed.get() == 0);
    }
    Ok(())
}

#[test]
fn a_sign_out_keeps_nothing_and_drops_a_reply_on_its_way() -> Result<()> {
    let (plans, service) = (Plans::default(), service(Ok(paid())));
    assert!(answer(&plans, &service, PlanRequest::Show, NOW)?.pro());
    let turn = plans.due("one", PlanRequest::Read, NOW, 0).unwrap();
    plans.forget();
    let told = ask(
        &service,
        &session("one")?,
        NOW,
        PlanRequest::Read,
        &plans.seen(),
    );
    plans.receive(turn, told, 0);
    assert!(plans.0.lock().unwrap().told.is_none());
    // The same person signs in again: another question goes out.
    assert!(plans.due("one", PlanRequest::Show, NOW, 0).is_some());
    Ok(())
}

#[test]
fn a_renewed_sign_in_asks_again() -> Result<()> {
    let (plans, service) = (Plans::default(), service(Ok(free())));
    answer(&plans, &service, PlanRequest::Show, NOW)?;
    assert!(plans.due("one", PlanRequest::Show, NOW, 0).is_none());
    let turn = plans.due("one", PlanRequest::Show, NOW, 1).unwrap();
    let told = ask(
        &service,
        &session("one")?,
        NOW,
        PlanRequest::Show,
        &plans.seen(),
    );
    // This question renewed it once more.
    plans.receive(turn, told, 2);
    assert!(plans.due("one", PlanRequest::Show, NOW, 2).is_none());
    Ok(())
}

#[test]
fn joining_and_leaving_ask_once_and_change_no_plan() -> Result<()> {
    let (plans, service) = (Plans::default(), service(Ok(free())));
    let press = |request| answer(&plans, &service, request, NOW);
    assert_eq!(press(PlanRequest::Show)?.waitlisted, Some(false));
    // A look at the plan never changes the waitlist.
    assert_eq!(press(PlanRequest::Read)?.waitlisted, Some(false));
    assert!(service.asked.borrow().is_empty());
    let joined = press(PlanRequest::JoinWaitlist)?;
    assert_eq!(joined.waitlisted, Some(true));
    assert!(!joined.pro() && joined.problem.is_none() && !joined.busy);
    assert_eq!(press(PlanRequest::LeaveWaitlist)?.waitlisted, Some(false));
    assert_eq!(*service.asked.borrow(), [Waitlist::Join, Waitlist::Leave]);
    Ok(())
}

#[test]
fn a_press_does_not_wait_for_a_question_that_reads() -> Result<()> {
    let (plans, service) = (Plans::default(), service(Ok(free())));
    let reads = plans.due("one", PlanRequest::Show, NOW, 0).unwrap();
    let old = ask(
        &service,
        &session("one")?,
        NOW,
        PlanRequest::Show,
        &plans.seen(),
    );
    let joins = plans.due("one", PlanRequest::JoinWaitlist, NOW, 0).unwrap();
    assert!(plans.state("one", NOW, Relay::Unknown).busy);
    assert!(
        plans
            .due("one", PlanRequest::JoinWaitlist, NOW, 0)
            .is_none()
    );
    let told = ask(
        &service,
        &session("one")?,
        NOW,
        PlanRequest::JoinWaitlist,
        &plans.seen(),
    );
    plans.receive(joins, told, 0);
    plans.receive(reads, old, 0);
    let state = plans.state("one", NOW, Relay::Unknown);
    assert_eq!((state.waitlisted, state.busy), (Some(true), false));
    Ok(())
}

#[test]
fn a_press_that_fails_says_so_and_checks_the_account() -> Result<()> {
    let (plans, service) = (Plans::default(), service(Ok(free())));
    answer(&plans, &service, PlanRequest::Show, NOW)?;
    service.down.set(true);
    let state = answer(&plans, &service, PlanRequest::JoinWaitlist, NOW)?;
    assert_eq!(state.problem.as_deref(), Some(FAILED));
    assert_eq!(state.waitlisted, Some(false));
    let state = answer(&plans, &service, PlanRequest::Show, NOW)?;
    assert_eq!(state.standing, Standing::Unavailable);
    assert_eq!(state.problem.as_deref(), Some(FAILED));
    service.down.set(false);
    service.waits.set(Err(NoAnswer::Missing));
    let state = answer(&plans, &service, PlanRequest::JoinWaitlist, NOW)?;
    assert_eq!(state.problem.as_deref(), Some(NO_WAITLIST));
    Ok(())
}

#[test]
fn a_sign_in_that_the_service_refuses_is_no_outage() -> Result<()> {
    let (plans, service) = (Plans::default(), service(Err(NoAnswer::SignIn)));
    let state = answer(&plans, &service, PlanRequest::Show, NOW)?;
    assert_eq!(state.standing, Standing::SignInAgain);
    assert!(state.signed_in() && state.has(Feature::Studio) == Answer::Unknown);
    // Signing in counts as a renewal, so the next look asks at once.
    *service.access.borrow_mut() = Ok(paid());
    let turn = plans.due("one", PlanRequest::Show, NOW, 1).unwrap();
    let told = ask(
        &service,
        &session("one")?,
        NOW,
        PlanRequest::Show,
        &plans.seen(),
    );
    plans.receive(turn, told, 1);
    assert!(plans.state("one", NOW, Relay::Unknown).pro());
    Ok(())
}

/// An account whose relay keeps the devices itself.
fn transferred(revision: &str, paused: bool) -> Result<Fake> {
    let access = Access {
        reach_beta: true,
        worker: true,
        features: Features {
            remote_access: true,
            ..Features::default()
        },
        ..free()
    };
    let service = service(Ok(access));
    service.says(revision, paused);
    Ok(service)
}

impl Fake {
    fn says(&self, revision: &str, paused: bool) {
        *self.group.borrow_mut() = Ok(GroupAccess {
            revision: revision.into(),
            expires_at: THERE + DAY,
            paused,
        });
    }
}

fn why(state: &PlanState) -> Option<Obstacle> {
    state.access().and_then(|access| access.blocked)
}

#[test]
fn only_a_press_switches_remote_access_on() -> Result<()> {
    let paused = Access {
        blocked: Some(Obstacle::Paused),
        ..paid()
    };
    let (plans, service) = (Plans::default(), service(Ok(paused)));
    for request in [PlanRequest::Show, PlanRequest::Read] {
        let state = answer(&plans, &service, request, NOW)?;
        assert_eq!(why(&state), Some(Obstacle::Paused));
    }
    assert_eq!(service.resumed.get(), 0);
    // A press that fails leaves it off and says so.
    service.resumes.set(Err(NoAnswer::Unavailable));
    let state = answer(&plans, &service, PlanRequest::ResumeRemote, NOW)?;
    assert_eq!(state.problem.as_deref(), Some(FAILED));
    assert_eq!(why(&state), Some(Obstacle::Paused));
    service.resumes.set(Err(NoAnswer::Missing));
    let state = answer(&plans, &service, PlanRequest::ResumeRemote, NOW)?;
    assert_eq!(state.problem.as_deref(), Some(NO_RESUME));
    service.resumes.set(Ok(()));
    let state = answer(&plans, &service, PlanRequest::ResumeRemote, NOW)?;
    assert_eq!((why(&state), state.problem), (None, None));
    assert_eq!(service.resumed.get(), 3);
    assert!(service.ends.borrow().is_empty() && service.asked.borrow().is_empty());
    Ok(())
}

#[test]
fn the_relay_says_whether_a_transferred_account_is_paused() -> Result<()> {
    let (plans, service) = (Plans::default(), transferred("a", false)?);
    let read = |request| answer(&plans, &service, request, NOW);
    assert_eq!(why(&read(PlanRequest::Show)?), None);
    service.says("b", true);
    assert_eq!(why(&read(PlanRequest::Read)?), Some(Obstacle::Paused));
    // Without an answer nobody knows it, and the account stays as it is.
    *service.group.borrow_mut() = Err(NoGroupAccess::Unavailable);
    let state = read(PlanRequest::Read)?;
    assert_eq!(why(&state), Some(Obstacle::Unverified));
    assert_eq!(state.has(Feature::RemoteAccess), Answer::Yes);
    assert!(!state.may_add());
    read(PlanRequest::ResumeRemote)?;
    assert!(service.ends.borrow().is_empty());
    *service.group.borrow_mut() = Ok(GroupAccess {
        revision: "c".into(),
        expires_at: THERE,
        paused: false,
    });
    assert_eq!(why(&read(PlanRequest::Read)?), Some(Obstacle::BetaEnded));
    // Reading ends no pause, and the account service has no part in it.
    assert!(service.ends.borrow().is_empty() && service.resumed.get() == 0);
    Ok(())
}

#[test]
fn a_pause_of_the_service_stays_and_offers_nothing() -> Result<()> {
    let (plans, service) = (Plans::default(), transferred("a", true)?);
    let read = |request| answer(&plans, &service, request, NOW);
    assert_eq!(why(&read(PlanRequest::Show)?), Some(Obstacle::Paused));
    // The relay takes the press, and the pause of the service is still there.
    let state = read(PlanRequest::ResumeRemote)?;
    assert_eq!((why(&state), state.problem), (Some(Obstacle::Held), None));
    assert_eq!(why(&read(PlanRequest::Read)?), Some(Obstacle::Held));
    // Another change can be one that the account made itself.
    service.says("b", true);
    assert_eq!(why(&read(PlanRequest::Read)?), Some(Obstacle::Paused));
    assert_eq!(*service.ends.borrow(), ["a"]);
    assert_eq!(service.resumed.get(), 0);
    Ok(())
}

#[test]
fn a_press_on_an_older_state_shows_the_new_one_and_repeats_nothing() -> Result<()> {
    let (plans, service) = (Plans::default(), transferred("a", true)?);
    let read = |request| answer(&plans, &service, request, NOW);
    read(PlanRequest::Show)?;
    service.says("b", true);
    let state = read(PlanRequest::ResumeRemote)?;
    assert_eq!(why(&state), Some(Obstacle::Paused));
    assert_eq!(*service.ends.borrow(), ["a"]);
    // The next press is about what the person sees now.
    assert_eq!(why(&read(PlanRequest::ResumeRemote)?), Some(Obstacle::Held));
    assert_eq!(*service.ends.borrow(), ["a", "b"]);
    Ok(())
}

#[test]
fn the_service_says_when_to_ask_again() -> Result<()> {
    let (plans, service) = (Plans::default(), service(Ok(free())));
    service.again.set(Some(20_000));
    answer(&plans, &service, PlanRequest::Show, NOW)?;
    let due = |at| plans.due("one", PlanRequest::Show, at, 0);
    assert!(due(NOW + 19_999).is_none());
    assert!(due(NOW + 20_000).is_some());
    // The account may still have what it had, so nothing changes until then.
    let state = plans.state("one", NOW + 20_000, Relay::Unknown);
    assert_eq!(state.standing, Standing::Known(free()));
    Ok(())
}

#[test]
fn a_new_answer_of_the_relay_asks_the_account_again() -> Result<()> {
    let (plans, service) = (Plans::default(), service(Ok(free())));
    let due = || plans.due("one", PlanRequest::Show, NOW, 0).is_some();
    plans.hear(Relay::Connected);
    answer(&plans, &service, PlanRequest::Show, NOW)?;
    plans.hear(Relay::Connected);
    assert!(!due());
    // It comes right after a question, so it waits.
    plans.hear(Relay::Unknown);
    plans.hear(Relay::Connected);
    assert!(!due());
    later(&plans);
    plans.hear(Relay::Connected);
    assert!(due());
    Ok(())
}

#[test]
fn relay_refusals_cannot_change_features_or_resume_an_unknown_account() -> Result<()> {
    let explained = |account: Access, reason| {
        let mut access = account.clone();
        explain(&mut access, reason);
        assert_eq!(access.features, account.features);
        access.blocked
    };
    for (reason, why) in [
        (AccountRefused::NeedsPro, Some(Obstacle::NeedsPro)),
        (AccountRefused::Paused, Some(Obstacle::Paused)),
        (AccountRefused::PassExpired, Some(Obstacle::PassExpired)),
        (AccountRefused::GroupChanged, Some(Obstacle::GroupChanged)),
        // Without a reason nobody knows whether Pro would help.
        (AccountRefused::Denied, Some(Obstacle::Unsaid)),
    ] {
        assert_eq!(explained(free(), reason), why);
    }
    // Relays that are older than the codes refuse without a reason.
    let silent = |blocked, account| {
        let account = Access { blocked, ..account };
        explained(account, AccountRefused::Denied)
    };
    for why in [Obstacle::NeedsPro, Obstacle::Paused] {
        assert_eq!(silent(Some(why), free()), Some(why));
    }
    assert_eq!(silent(None, paid()), Some(Obstacle::Unsaid));
    let mut access = free();
    access.worker = true;
    access.blocked = Some(Obstacle::Unverified);
    explain(&mut access, AccountRefused::Paused);
    assert_eq!(access.blocked, Some(Obstacle::Unverified));
    let (plans, service) = (Plans::default(), service(Ok(free())));
    answer(&plans, &service, PlanRequest::Show, NOW)?;
    let read = answer(&plans, &service, PlanRequest::ResumeRemote, NOW)?;
    assert_eq!(read.problem.as_deref(), Some(FAILED));
    assert_eq!(service.resumed.get(), 0);
    assert!(service.ends.borrow().is_empty());
    Ok(())
}

/// The relay turns this device away without a code that this Togle knows.
fn turned_away(plans: &Plans) -> PlanState {
    let state = plans.state("one", NOW, Relay::Refused);
    explained(state, Some(AccountRefused::Denied))
}

#[test]
fn a_refusal_without_a_code_shows_plans_only_when_the_account_asks_for_them() -> Result<()> {
    let disabled = || {
        let mut access = paid();
        access.features.remote_access = false;
        access
    };
    let told = |blocked, access| Access { blocked, ..access };
    for (access, why) in [
        // A paused Pro account, a free one and one with everything look alike
        // without details.
        (disabled(), Obstacle::Unsaid),
        (free(), Obstacle::Unsaid),
        (paid(), Obstacle::Unsaid),
        (told(Some(Obstacle::NeedsPro), free()), Obstacle::NeedsPro),
        (told(Some(Obstacle::Paused), disabled()), Obstacle::Paused),
    ] {
        let (plans, service) = (Plans::default(), service(Ok(access)));
        answer(&plans, &service, PlanRequest::Show, NOW)?;
        assert_eq!(turned_away(&plans).obstacle(), Some(why));
        // A later answer without a reason takes the earlier one back.
        *service.access.borrow_mut() = Ok(disabled());
        answer(&plans, &service, PlanRequest::Read, NOW)?;
        assert_eq!(turned_away(&plans).obstacle(), Some(Obstacle::Unsaid));
        // A suspended account can fail the whole question.
        *service.access.borrow_mut() = Err(NoAnswer::Unavailable);
        answer(&plans, &service, PlanRequest::Read, NOW)?;
        let state = turned_away(&plans);
        assert_eq!(state.obstacle(), Some(Obstacle::Unsaid));
        assert!(state.access().is_none());
        assert_eq!(service.resumed.get(), 0);
    }
    Ok(())
}

#[test]
fn a_refused_transferred_account_hears_only_what_its_relay_says() -> Result<()> {
    let (plans, service) = (Plans::default(), transferred("a", false)?);
    // The account service has a reason of its own, and it doesn't count here.
    service.access.borrow_mut().as_mut().unwrap().blocked = Some(Obstacle::NeedsPro);
    let read = || -> Result<_> {
        answer(&plans, &service, PlanRequest::Read, NOW)?;
        Ok(turned_away(&plans).obstacle())
    };
    assert_eq!(read()?, Some(Obstacle::Unsaid));
    service.says("b", true);
    assert_eq!(read()?, Some(Obstacle::Paused));
    *service.group.borrow_mut() = Err(NoGroupAccess::Unavailable);
    assert_eq!(read()?, Some(Obstacle::Unverified));
    Ok(())
}

#[test]
fn a_worker_deadline_can_make_the_next_check_due_earlier() -> Result<()> {
    let (plans, service) = (Plans::default(), transferred("a", false)?);
    service.again.set(Some(300_000));
    service.group.borrow_mut().as_mut().unwrap().expires_at = THERE + 1_000;
    answer(&plans, &service, PlanRequest::Show, NOW)?;
    assert!(plans.due("one", PlanRequest::Show, NOW + 999, 0).is_none());
    assert!(
        plans
            .due("one", PlanRequest::Show, NOW + 1_000, 0)
            .is_some()
    );
    Ok(())
}

#[test]
fn the_reason_of_a_refused_first_group_outlasts_the_next_attempts() {
    let signal = Signal::default();
    signal.refuse(Some(AccountRefused::Paused));
    // Without a group the connection fails every few seconds on its own.
    signal.unheard();
    assert_eq!(signal.refused(), Some(AccountRefused::Paused));
    assert_eq!(relay(&signal), Relay::Refused);
    let long = Instant::now().checked_sub(Duration::from_secs(61)).unwrap();
    *signal.0.refused.lock().unwrap() = Some((AccountRefused::Paused, long));
    signal.unheard();
    assert_eq!(relay(&signal), Relay::Unknown);
    // The end of a pause forgives that refusal and no later one.
    signal.refuse(Some(AccountRefused::PassExpired));
    signal.forgive(Some(AccountRefused::Paused));
    assert_eq!(signal.refused(), Some(AccountRefused::PassExpired));
    signal.forgive(Some(AccountRefused::PassExpired));
    assert_eq!(signal.refused(), None);
}
