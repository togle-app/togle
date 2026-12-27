//! What the Togle account includes, as the account service last said it. This
//! is the only place that keeps the answer. Everything else asks here, and no
//! work on this computer waits for it.
use super::{Connection, Signal, now, renewals, signed_in, vault::Vault};
use anyhow::Result;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use togle_native_reach::{
    Account, AccountRefused, AccountReport, AccountSession, GroupAccess, NoAnswer, NoGroupAccess,
    RelayEndpoint, Waitlist,
};
use togle_session::account_plan::{Access, Obstacle, PlanRequest, PlanState, Relay, Standing};

/// How long an answer holds when the service doesn't say it, and how soon to
/// ask again without one.
const FRESH: u64 = 10 * 60 * 1000;
const RETRY: Duration = Duration::from_secs(60);
const FAILED: &str = "The Togle account service did not answer. Try again.";
const NO_WAITLIST: &str = "The waitlist is not open yet.";
const NO_RESUME: &str = "The Togle account service can’t resume remote access yet.";
const ACCOUNT_CHANGED: &str = "The Togle account changed. Check the current account and try again.";

/// The parts of the account service and of the relay that this needs.
trait Service {
    fn access(&self, session: &AccountSession, at: u64) -> Result<AccountReport, NoAnswer>;
    fn waitlist(
        &self,
        session: &AccountSession,
        at: u64,
        request: Waitlist,
    ) -> Result<bool, NoAnswer>;

    /// Switches remote access on.
    fn resume(&self, session: &AccountSession, at: u64) -> Result<(), NoAnswer>;

    /// What the relay says when it keeps the devices of the account itself.
    fn group(&self, session: &AccountSession, at: u64) -> Result<GroupAccess, NoGroupAccess>;

    /// Ends the pause that someone saw at this revision.
    fn resume_group(
        &self,
        session: &AccountSession,
        at: u64,
        revision: &str,
    ) -> Result<GroupAccess, NoGroupAccess>;
}

struct Online {
    account: Account,
    relay: Option<RelayEndpoint>,
}

impl Online {
    /// Asks the relay with the sign-in of the account.
    fn relay(
        &self,
        session: &AccountSession,
        at: u64,
        ask: impl FnOnce(&RelayEndpoint, &str) -> Result<GroupAccess, NoGroupAccess>,
    ) -> Result<GroupAccess, NoGroupAccess> {
        let both = self.relay.as_ref().zip(session.access(at));
        let (relay, token) = both.ok_or(NoGroupAccess::Unavailable)?;
        ask(relay, token)
    }
}

impl Service for Online {
    fn access(&self, session: &AccountSession, at: u64) -> Result<AccountReport, NoAnswer> {
        self.account.access(session, at)
    }

    fn waitlist(
        &self,
        session: &AccountSession,
        at: u64,
        request: Waitlist,
    ) -> Result<bool, NoAnswer> {
        self.account.waitlist(session, at, request)
    }

    fn resume(&self, session: &AccountSession, at: u64) -> Result<(), NoAnswer> {
        self.account.resume_remote(session, at)
    }

    fn group(&self, session: &AccountSession, at: u64) -> Result<GroupAccess, NoGroupAccess> {
        self.relay(session, at, RelayEndpoint::group_access)
    }

    fn resume_group(
        &self,
        session: &AccountSession,
        at: u64,
        revision: &str,
    ) -> Result<GroupAccess, NoGroupAccess> {
        self.relay(session, at, |relay, token| {
            relay.resume_group(token, revision)
        })
    }
}

/// What a relay said that keeps the devices of the account itself.
#[derive(Clone)]
struct Group {
    revision: String,
    /// The account tried to end this pause, and it stayed.
    held: bool,
}

/// What someone saw who asks for something now.
#[derive(Default)]
struct Seen {
    worker: bool,
    paused: bool,
    group: Option<Group>,
}

/// What one question found out. A service can know the waitlist alone.
struct Told {
    at: u64,
    access: Result<Access, NoAnswer>,
    waitlisted: Option<bool>,
    /// How long the answer holds.
    fresh: u64,
    group: Option<Group>,
}

impl Told {
    /// Whether a paid period or a trial ended since. The clock of the service
    /// counts, so only the time that went by here does.
    fn ended(&self, at: u64) -> bool {
        let holds = self.access.as_ref().ok().and_then(Access::holds);
        holds.is_some_and(|left| self.at.saturating_add(left) <= at)
    }

    fn old(&self, at: u64) -> bool {
        self.ended(at) || self.at.saturating_add(self.fresh) <= at || self.at > at
    }
}

/// A question that a worker asks now.
struct Asking {
    turn: u64,
    request: PlanRequest,
}

#[derive(Default)]
struct Known {
    /// The account that all of this is about.
    user: String,
    /// A different account service or relay invalidates even a matching ID.
    scope: String,
    told: Option<Told>,
    asking: Option<Asking>,
    /// Counts the questions. An answer to an older one comes too late.
    turn: u64,
    problem: Option<String>,
    tried: Option<Instant>,
    /// The renewals of the sign-in that the last question knew.
    renewals: u64,
    /// What the relay said the last time that this looked.
    relay: Relay,
    /// Something happened after which the answer may be wrong.
    doubt: bool,
}

#[derive(Clone, Default)]
pub(super) struct Plans(Arc<Mutex<Known>>);

impl Plans {
    /// What is known about `user`. Asks the service first when that is wanted
    /// or due. The answer comes with a later request.
    pub fn answer(
        &self,
        root: &Path,
        connection: Connection,
        user: &str,
        request: PlanRequest,
        signal: &Signal,
    ) -> Result<PlanState> {
        let at = now()?;
        self.use_scope(connection.scope());
        let relay = relay(signal);
        self.hear(relay);
        if let Some(turn) = self.due(user, request, at, renewals()) {
            let (plans, folder, owner) = (self.clone(), root.to_owned(), user.to_owned());
            let (mut seen, signal) = (self.seen(), signal.clone());
            let reason = signal.refused();
            if reason == Some(AccountRefused::Paused)
                && self
                    .state(user, at, relay)
                    .access()
                    .is_some_and(|access| !access.worker)
            {
                seen.paused = true;
            }
            let worker = std::thread::Builder::new().name("togle-account-plan".into());
            let started = worker.spawn(move || {
                let told = ask_account(&folder, &connection, &owner, request, &seen);
                let resumed = request == PlanRequest::ResumeRemote
                    && told.as_ref().is_ok_and(|told| {
                        told.access.as_ref().is_ok_and(|access| {
                            matches!(access.blocked, None | Some(Obstacle::NeedsPro))
                        })
                    });
                if plans.receive(turn, told, renewals()) && resumed {
                    // A previous account's reply must not clear a newer refusal.
                    signal.forgive(reason);
                }
            });
            if started.is_err() {
                self.receive(turn, Err(NoAnswer::Unavailable), renewals());
            }
        }
        Ok(explained(self.state(user, at, relay), signal.refused()))
    }

    /// Nobody is signed in. Nothing of the account stays here.
    pub fn forget(&self) {
        let mut known = self.0.lock().unwrap();
        let turn = known.turn + 1;
        *known = Known {
            turn,
            ..Known::default()
        };
    }

    fn use_scope(&self, scope: String) {
        let mut known = self.0.lock().unwrap();
        if known.scope.is_empty() {
            known.scope = scope;
        } else if known.scope != scope {
            *known = Known {
                scope,
                turn: known.turn + 1,
                ..Known::default()
            };
        }
    }

    /// A new answer of the relay can follow from a change of the account.
    fn hear(&self, relay: Relay) {
        let mut known = self.0.lock().unwrap();
        let news = relay != Relay::Unknown && relay != known.relay;
        let rested = known.tried.is_none_or(|tried| tried.elapsed() >= RETRY);
        if !news || rested {
            known.relay = relay;
            known.doubt |= news && known.told.is_some();
        }
    }

    fn seen(&self) -> Seen {
        let known = self.0.lock().unwrap();
        let told = known.told.as_ref();
        let access = told.and_then(|told| told.access.as_ref().ok());
        Seen {
            worker: access.is_some_and(|access| access.worker),
            paused: access.is_some_and(|access| access.blocked == Some(Obstacle::Paused)),
            group: told.and_then(|told| told.group.clone()),
        }
    }

    /// The number of the question that has to go out now.
    fn due(&self, user: &str, request: PlanRequest, at: u64, renewals: u64) -> Option<u64> {
        let mut known = self.0.lock().unwrap();
        if known.user != user {
            let turn = known.turn;
            *known = Known {
                user: user.to_owned(),
                scope: std::mem::take(&mut known.scope),
                turn,
                renewals,
                ..Known::default()
            };
            // A press in the previous account must never change this one.
            if request.changes() {
                known.problem = Some(ACCOUNT_CHANGED.into());
                return None;
            }
        }
        // A press doesn't wait for a question that reads.
        let asking = known.asking.as_ref();
        if asking.is_some_and(|asking| asking.request.changes() || !request.changes()) {
            return None;
        }
        let old = known.told.as_ref().is_none_or(|told| told.old(at));
        let answered = known.told.as_ref().is_some_and(|told| told.access.is_ok());
        let retries = known.tried.is_none_or(|tried| tried.elapsed() >= RETRY);
        let renewed = known.renewals != renewals;
        let due = renewed || known.doubt || (old && answered) || (!answered && retries);
        if request == PlanRequest::Show && !due {
            return None;
        }
        known.turn += 1;
        known.asking = Some(Asking {
            turn: known.turn,
            request,
        });
        known.tried = Some(Instant::now());
        known.renewals = renewals;
        known.doubt = false;
        if request.changes() {
            known.problem = None;
        }
        Some(known.turn)
    }

    fn receive(&self, turn: u64, told: Result<Told, NoAnswer>, renewals: u64) -> bool {
        let mut known = self.0.lock().unwrap();
        let Some(asking) = known.asking.take_if(|asking| asking.turn == turn) else {
            return false;
        };
        // The question may have renewed the sign-in itself.
        known.renewals = renewals;
        match told {
            Ok(told) => known.told = Some(told),
            Err(why) if asking.request.changes() => {
                let closed = why == NoAnswer::Missing;
                let words = match asking.request {
                    _ if !closed => FAILED,
                    PlanRequest::ResumeRemote => NO_RESUME,
                    _ => NO_WAITLIST,
                };
                known.problem = Some(words.into());
                known.doubt = !closed;
            }
            Err(why) => {
                known.told = Some(Told {
                    at: 0,
                    access: Err(why),
                    waitlisted: None,
                    fresh: FRESH,
                    group: None,
                });
            }
        }
        true
    }

    fn state(&self, user: &str, at: u64, relay: Relay) -> PlanState {
        let known = self.0.lock().unwrap();
        let told = known.told.as_ref().filter(|_| known.user == user);
        let standing = match told {
            None => Standing::Reading,
            Some(told) if told.ended(at) => Standing::Reading,
            Some(told) => match &told.access {
                Ok(access) => Standing::Known(access.clone()),
                Err(NoAnswer::SignIn) => Standing::SignInAgain,
                // A question that repeats after an outage promises nothing.
                Err(NoAnswer::Missing | NoAnswer::Unavailable) => Standing::Unavailable,
            },
        };
        let asking = known.asking.as_ref();
        PlanState {
            standing,
            waitlisted: told.and_then(|told| told.waitlisted),
            relay,
            busy: asking.is_some_and(|asking| asking.request.changes()),
            problem: known.problem.clone(),
        }
    }
}

/// What the relay said to this computer.
fn relay(signal: &Signal) -> Relay {
    if signal.connected() {
        Relay::Connected
    } else if signal.refused().is_some() {
        Relay::Refused
    } else {
        Relay::Unknown
    }
}

/// Adds what the relay said when it turned this device away.
fn explained(mut state: PlanState, reason: Option<AccountRefused>) -> PlanState {
    if state.relay == Relay::Refused
        && let Some(reason) = reason
        && let Standing::Known(access) = &mut state.standing
    {
        explain(access, reason);
    }
    state
}

/// Device refusals take precedence over an account explanation. For a
/// transferred group, only the Worker's status can offer a resume. A refusal
/// without a reason leaves what the account service said in its details.
/// Without them it stays unexplained: a paused account can come without
/// remote access and without a reason, just as one that needs Pro.
fn explain(access: &mut Access, reason: AccountRefused) {
    let said = access.blocked.unwrap_or(Obstacle::Unsaid);
    access.blocked = Some(match reason {
        AccountRefused::PassExpired => Obstacle::PassExpired,
        AccountRefused::GroupChanged => Obstacle::GroupChanged,
        _ if access.worker => said,
        AccountRefused::Paused => Obstacle::Paused,
        AccountRefused::NeedsPro => Obstacle::NeedsPro,
        AccountRefused::Denied => said,
    });
}

fn ask_account(
    root: &Path,
    connection: &Connection,
    user: &str,
    request: PlanRequest,
    seen: &Seen,
) -> Result<Told, NoAnswer> {
    let opened = || {
        let account = Account::new(&connection.account_origin, &connection.public_key)?;
        let at = now()?;
        let vault = Vault::of(root, &connection.service())?;
        let session = signed_in(&vault, &account, at)?;
        anyhow::ensure!(session.user() == user, "Someone else signed in");
        anyhow::Ok((account, session, at))
    };
    let (account, session, at) = opened().map_err(|error| {
        let known = error.downcast_ref::<NoAnswer>().copied();
        known.unwrap_or(NoAnswer::Unavailable)
    })?;
    let relay = RelayEndpoint::parse(&connection.relay).ok();
    ask(&Online { account, relay }, &session, at, request, seen)
}

fn ask(
    service: &impl Service,
    session: &AccountSession,
    at: u64,
    request: PlanRequest,
    seen: &Seen,
) -> Result<Told, NoAnswer> {
    let (mut changed, mut tried) = (None, false);
    match request {
        PlanRequest::Show | PlanRequest::Read => {}
        PlanRequest::JoinWaitlist => {
            changed = Some(service.waitlist(session, at, Waitlist::Join)?);
        }
        PlanRequest::LeaveWaitlist => {
            changed = Some(service.waitlist(session, at, Waitlist::Leave)?);
        }
        PlanRequest::ResumeRemote if !seen.paused => return Err(NoAnswer::Unavailable),
        PlanRequest::ResumeRemote if seen.worker => {
            tried = resume_group(service, session, at, seen)?;
        }
        PlanRequest::ResumeRemote => service.resume(session, at)?,
    }
    let mut report = match service.access(session, at) {
        Ok(report) => report,
        // The waitlist works without the plan, so it counts on its own then.
        Err(why) => {
            let read = || service.waitlist(session, at, Waitlist::Read).ok();
            return Ok(Told {
                at,
                access: Err(why),
                waitlisted: changed.or_else(read),
                fresh: FRESH,
                group: None,
            });
        }
    };
    let mut group = None;
    if report.access.worker {
        let Ok(now) = service.group(session, at) else {
            report.access.blocked = Some(Obstacle::Unverified);
            return Ok(Told {
                at,
                access: Ok(report.access),
                waitlisted: Some(report.waitlisted),
                fresh: report.again.unwrap_or(FRESH).min(RETRY.as_millis() as u64),
                group: None,
            });
        };
        let until = now.expires_at.saturating_sub(report.access.as_of);
        if until > 0 {
            report.again = Some(report.again.unwrap_or(FRESH).min(until));
        }
        let same = |last: &&Group| last.revision == now.revision;
        let held = seen
            .group
            .as_ref()
            .filter(same)
            .is_some_and(|last| last.held);
        let held = now.paused && (tried || held);
        report.access.blocked = if now.expires_at <= report.access.as_of {
            Some(Obstacle::BetaEnded)
        } else if held {
            Some(Obstacle::Held)
        } else {
            now.paused.then_some(Obstacle::Paused)
        };
        group = Some(Group {
            revision: now.revision,
            held,
        });
    }
    Ok(Told {
        at,
        access: Ok(report.access),
        waitlisted: Some(report.waitlisted),
        fresh: report.again.unwrap_or(FRESH),
        group,
    })
}

/// Asks the relay to end the pause that the person saw. Returns whether it
/// decided about that one, so a pause that is still there stays.
fn resume_group(
    service: &impl Service,
    session: &AccountSession,
    at: u64,
    seen: &Seen,
) -> Result<bool, NoAnswer> {
    let Some(group) = &seen.group else {
        return Ok(false);
    };
    match service.resume_group(session, at, &group.revision) {
        Ok(_) | Err(NoGroupAccess::Refused) => Ok(true),
        // Someone changed it since. The person decides again.
        Err(NoGroupAccess::Changed) => Ok(false),
        Err(NoGroupAccess::Unavailable) => Err(NoAnswer::Unavailable),
    }
}

#[cfg(all(test, feature = "geni-api"))]
mod live;
#[cfg(test)]
mod tests;
