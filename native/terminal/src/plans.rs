//! What the window knows about the Togle account, and the dialog about Togle
//! Pro. The host asks the account service and keeps the answer. Nothing here
//! decides what works on this computer.
use crate::launcher::refresh::{Errand, Pending, Query};
use eframe::egui::{Context, Id};
use std::time::{Duration, Instant};
use togle_native_host::Client;
pub use togle_native_terminal::pages::plans::Feature;
use togle_native_terminal::{
    pages::plans::{Offer, OfferAction, offer},
    theme, view,
};
use togle_session::{
    Action, Reply,
    account_plan::{Access, Answer, Obstacle, PlanRequest, PlanState, Standing},
};

/// How often the host is asked, while someone looks at the plan or waits for
/// an answer, and otherwise.
const NEAR: Duration = Duration::from_secs(1);
const FAR: Duration = Duration::from_secs(60);
/// The account service hears of a return to the window once in this time.
const RETURN: Duration = Duration::from_secs(30);

/// The dialog that is open.
#[derive(Default)]
struct Open {
    feature: Option<Feature>,
    /// What someone pressed, until the service answered.
    pressed: Option<PlanRequest>,
    message: Option<String>,
}

#[derive(Default)]
pub struct Plans {
    /// The email of the account that the state is about. Nothing outside
    /// means that nobody told it yet, and nothing inside that nobody is
    /// signed in.
    account: Option<Option<String>>,
    state: PlanState,
    checked: Option<Instant>,
    /// A question that a thread of its own asks the host.
    asked: Option<(Instant, PlanRequest)>,
    reads: Pending,
    /// A press that the host has not taken yet.
    sent: Option<Errand>,
    /// The window was behind another one.
    away: bool,
    returned: Option<Instant>,
    /// The host is too old to tell a plan.
    outdated: bool,
    open: Option<Open>,
}

impl Plans {
    pub fn state(&self) -> &PlanState {
        &self.state
    }

    /// What is known, once a host told it.
    pub fn shown(&self) -> Option<&PlanState> {
        (!self.outdated && self.checked.is_some()).then_some(&self.state)
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Opens the dialog about this function, or the comparison of the plans.
    pub fn open(&mut self, feature: Option<Feature>) {
        self.account_changed();
        self.open = Some(Open {
            feature,
            ..Open::default()
        });
    }

    /// Something about the account may be different now. The next frame asks.
    pub fn account_changed(&mut self) {
        self.asked = Some((Instant::now(), PlanRequest::Show));
    }

    /// Keeps the state to the account that this computer names now. What
    /// another one had goes away before its answer comes.
    pub fn keep_to(&mut self, account: Option<&str>) {
        let now = Some(account.map(str::to_owned));
        if self.account == now {
            return;
        }
        if std::mem::replace(&mut self.account, now).is_none() {
            return;
        }
        // An answer that is still on its way is about the earlier one.
        self.reads.cancel();
        self.sent = None;
        self.state = PlanState {
            standing: match account {
                Some(_) => Standing::Reading,
                None => Standing::SignedOut,
            },
            ..PlanState::default()
        };
        if let Some(open) = &mut self.open {
            (open.pressed, open.message) = (None, None);
        }
        self.account_changed();
    }

    /// Asks the account service again.
    pub fn again(&mut self) {
        self.asked = Some((Instant::now(), PlanRequest::Read));
    }

    /// Keeps the plan current without holding up the window. `near` says that
    /// it shows on the page.
    pub fn follow(&mut self, ctx: &Context, client: &mut Client, near: bool) {
        let outdated = !client.supports_account_plan();
        if outdated && !self.outdated {
            self.reads.cancel();
            self.sent = None;
            self.asked = None;
            self.checked = None;
            self.unavailable();
        }
        self.outdated = outdated;
        if self.outdated {
            return;
        }
        self.answer(client);
        if self.sent.is_some() {
            // What the host says before it took the press is old.
            return;
        }
        let near = near || self.is_open() || self.state.busy;
        let every = if near { NEAR } else { FAR };
        ctx.request_repaint_after(every);
        let away = ctx.input(|input| !input.focused);
        let back = std::mem::replace(&mut self.away, away) && !away;
        if back && self.returned.is_none_or(|at| at.elapsed() >= RETURN) {
            self.returned = Some(Instant::now());
            self.again();
        }
        if self.asked.is_none() && self.checked.is_none_or(|at| at.elapsed() >= every) {
            self.account_changed();
        }
        let Some((at, request)) = self.asked else {
            return;
        };
        if let Some(reply) = self.reads.poll(ctx, client, at, Query::Account(request)) {
            self.asked = None;
            self.checked = Some(Instant::now());
            if let Ok(Reply::AccountPlan(state)) = reply {
                self.receive(state);
            } else {
                self.unavailable();
            }
        }
    }

    /// Changes the account as someone pressed it, once.
    fn change(&mut self, client: &mut Client, request: PlanRequest) {
        if self.sent.is_some() {
            return;
        }
        if let Some(open) = &mut self.open {
            open.pressed = Some(request);
            open.message = None;
        }
        // An answer that is still on its way knows nothing of this press.
        self.reads.cancel();
        self.asked = None;
        self.sent = Some(Errand::start(client, Action::AccountPlan { request }));
        self.answer(client);
    }

    /// Takes the answer to a press once it is there.
    fn answer(&mut self, client: &Client) {
        let Some(reply) = self.sent.as_ref().and_then(|sent| sent.take(client)) else {
            return;
        };
        self.sent = None;
        self.reads.cancel();
        self.checked = Some(Instant::now());
        if let Ok(Reply::AccountPlan(state)) = reply {
            self.receive(state);
        } else {
            self.unavailable();
        }
    }

    /// A lost connection must not keep a paid feature or a waitlist button
    /// from the previous account available.
    fn unavailable(&mut self) {
        self.state = PlanState {
            standing: Standing::Unavailable,
            ..PlanState::default()
        };
        self.settle(Err(
            "Togle on this computer did not answer. Try again.".into()
        ));
    }

    fn receive(&mut self, state: PlanState) {
        self.state = state;
        if self.state.busy {
            return;
        }
        self.settle(match &self.state.problem {
            Some(problem) => Err(problem.clone()),
            None => Ok(()),
        });
    }

    /// Says what a press did, once that is known.
    fn settle(&mut self, done: Result<(), String>) {
        let Some(open) = &mut self.open else {
            return;
        };
        let Some(request) = open.pressed.take() else {
            return;
        };
        let words = || outcome(&self.state, request).to_owned();
        open.message = Some(done.map_or_else(|problem| problem, |()| words()));
    }

    /// Shows the open dialog. Returns what only the window can do.
    pub fn show(&mut self, ctx: &Context, client: &mut Client) -> Option<OfferAction> {
        let open = self.open.as_ref()?;
        let page = Offer {
            feature: open.feature,
            // The buttons rest until the host took the press.
            plan: PlanState {
                busy: self.state.busy || self.sent.is_some(),
                ..self.state.clone()
            },
            outdated: self.outdated,
            message: open.message.clone(),
            narrow: view::narrow(ctx),
        };
        let p = theme::palette(&ctx.style().visuals);
        let form = view::Form {
            shares: true,
            ..view::Form::default()
        };
        let id = Id::new("plan-offer");
        let seen = view::dialog_as(ctx, id, page.narrow, offer(p, &page), form);
        let mut wish = None;
        for action in seen.actions {
            ctx.request_repaint();
            match action {
                OfferAction::Join => self.change(client, PlanRequest::JoinWaitlist),
                OfferAction::Leave => self.change(client, PlanRequest::LeaveWaitlist),
                OfferAction::Resume => self.change(client, PlanRequest::ResumeRemote),
                OfferAction::Again => self.again(),
                OfferAction::Close => self.open = None,
                OfferAction::SignIn | OfferAction::Server => {
                    self.open = None;
                    wish = Some(action);
                }
            }
        }
        wish
    }
}

/// What a press did, as the account shows it now.
fn outcome(state: &PlanState, request: PlanRequest) -> &'static str {
    let extra = state.access().is_some_and(Access::extra);
    match (request, state.waitlisted) {
        (PlanRequest::JoinWaitlist, Some(true)) if extra => {
            return "You’re on the waitlist. Your access stays as it is.";
        }
        (PlanRequest::JoinWaitlist, Some(true)) => {
            return "You’re on the waitlist. Togle Free is still active.";
        }
        (PlanRequest::LeaveWaitlist, Some(false)) => return "Removed from the waitlist.",
        _ => {}
    }
    let blocked = state.access().and_then(|access| access.blocked);
    match blocked {
        _ if request != PlanRequest::ResumeRemote => {}
        Some(Obstacle::Held | Obstacle::BetaEnded) => {
            return "Remote access is still off.";
        }
        Some(
            Obstacle::Paused
            | Obstacle::Unverified
            | Obstacle::Unsaid
            | Obstacle::PassExpired
            | Obstacle::GroupChanged,
        ) => {}
        _ if state.has(Feature::RemoteAccess) == Answer::Yes => {
            return "Remote access is on again.";
        }
        Some(Obstacle::NeedsPro) => {
            return "Remote access isn’t paused any more. It still needs Pro, an active trial or an invitation.";
        }
        None if state.access().is_some() => return "Remote access is still off.",
        _ => {}
    }
    "Something changed. Check your account and try again."
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::account_plan::Features;

    #[test]
    fn a_lost_host_clears_the_old_entitlements_and_pending_press() {
        let mut plans = waiting(PlanRequest::JoinWaitlist);
        plans.state = PlanState {
            standing: Standing::Known(Access {
                pro: true,
                features: Features {
                    live_assistance: true,
                    ..Features::default()
                },
                ..Access::default()
            }),
            ..state(true, true)
        };
        plans.unavailable();
        assert_eq!(plans.state().has(Feature::LiveAssistance), Answer::Unknown);
        assert!(!plans.state().busy && !plans.state().takes_waitlist());
        assert!(says(&plans).unwrap().contains("Try again"));
    }

    #[test]
    fn a_press_goes_out_once_and_holds_no_frame() {
        use crate::made_up_host::Held;
        let host = Held::start(|_| Some(Reply::AccountPlan(state(true, false))));
        let (mut client, _window) = host.client();
        let mut plans = Plans::default();
        plans.open(None);
        for _ in 0..3 {
            plans.change(&mut client, PlanRequest::JoinWaitlist);
            assert!(plans.sent.is_some() && says(&plans).is_none());
        }
        host.hold(false);
        Held::until(|| {
            plans.answer(&client);
            plans.sent.is_none().then_some(())
        });
        assert!(says(&plans).unwrap().starts_with("You’re on the waitlist."));
        assert_eq!(host.asked(), ["AccountPlan"]);
    }

    fn waiting(request: PlanRequest) -> Plans {
        Plans {
            open: Some(Open {
                pressed: Some(request),
                ..Open::default()
            }),
            ..Plans::default()
        }
    }

    fn state(waitlisted: bool, busy: bool) -> PlanState {
        PlanState {
            standing: Standing::Known(Access::default()),
            waitlisted: Some(waitlisted),
            busy,
            ..PlanState::default()
        }
    }

    fn says(plans: &Plans) -> Option<&str> {
        plans.open.as_ref()?.message.as_deref()
    }

    #[test]
    fn a_press_on_the_waitlist_answers_once_the_service_did() {
        let mut plans = waiting(PlanRequest::JoinWaitlist);
        plans.receive(state(false, true));
        assert_eq!(says(&plans), None);
        plans.receive(state(true, false));
        assert_eq!(
            says(&plans),
            Some("You’re on the waitlist. Togle Free is still active.")
        );
        let mut plans = waiting(PlanRequest::LeaveWaitlist);
        plans.receive(state(false, false));
        assert_eq!(says(&plans), Some("Removed from the waitlist."));
    }

    #[test]
    fn a_failed_press_never_claims_a_place_on_the_waitlist() {
        let mut plans = waiting(PlanRequest::JoinWaitlist);
        plans.receive(PlanState {
            problem: Some("The Togle account service did not answer. Try again.".into()),
            ..state(false, false)
        });
        assert_eq!(
            says(&plans),
            Some("The Togle account service did not answer. Try again.")
        );
        let mut plans = waiting(PlanRequest::JoinWaitlist);
        plans.receive(state(false, false));
        assert!(says(&plans).is_some_and(|words| words.starts_with("Something changed.")));
    }

    #[test]
    fn the_plan_of_an_account_never_shows_for_the_next_one() {
        let paid = || PlanState {
            standing: Standing::Known(Access {
                pro: true,
                ..Access::default()
            }),
            ..PlanState::default()
        };
        let mut plans = Plans::default();
        plans.receive(paid());
        // The first name belongs to what is known already.
        plans.keep_to(Some("one@example.com"));
        plans.keep_to(Some("one@example.com"));
        assert!(plans.state().pro());
        plans.keep_to(Some("two@example.com"));
        assert_eq!(plans.state().standing, Standing::Reading);
        assert!(plans.asked.is_some());
        plans.receive(paid());
        plans.open = waiting(PlanRequest::JoinWaitlist).open;
        plans.keep_to(None);
        assert!(!plans.state().pro() && !plans.state().signed_in());
        assert!(plans.open.is_some_and(|open| open.pressed.is_none()));
    }

    #[test]
    fn a_press_on_resume_says_what_the_account_has_now() {
        let after = |blocked, remote_access| {
            let mut plans = waiting(PlanRequest::ResumeRemote);
            let features = Features {
                remote_access,
                ..Features::default()
            };
            plans.receive(PlanState {
                standing: Standing::Known(Access {
                    blocked,
                    features,
                    ..Access::default()
                }),
                ..PlanState::default()
            });
            says(&plans).unwrap().to_owned()
        };
        assert_eq!(after(None, true), "Remote access is on again.");
        let needs = after(Some(Obstacle::NeedsPro), false);
        assert!(needs.ends_with("It still needs Pro, an active trial or an invitation."));
        // Without a reason nobody can say what would help.
        assert_eq!(after(None, false), "Remote access is still off.");
        let held = after(Some(Obstacle::Held), true);
        assert_eq!(held, "Remote access is still off.");
        // Someone changed it in the meantime, so the person looks again.
        assert!(after(Some(Obstacle::Paused), true).starts_with("Something changed."));
    }

    #[test]
    fn a_look_at_the_plan_says_nothing_about_the_waitlist() {
        let mut plans = Plans::default();
        plans.open(Some(Feature::RemoteAccess));
        plans.receive(state(true, false));
        assert_eq!(says(&plans), None);
    }
}
