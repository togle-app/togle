//! What the Togle account of this phone includes. The phone asks while its
//! account page is open. It renews the sign-in when needed and changes no plan.
use super::{ACCOUNT, PUBLIC, RELAY, connection, now, services, vault::Record};
use eframe::egui::Context;
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
    time::{Duration, Instant},
};
use togle_native_reach::{Account, NoAnswer, Waitlist};
use togle_session::account_plan::{Obstacle, PlanState, Standing};

/// How long an answer holds when the service doesn't say it, and how soon to
/// ask again without one.
const FRESH: Duration = Duration::from_secs(10 * 60);
const RETRY: Duration = Duration::from_secs(30);
/// How long an answer holds that keeps the devices apart. Someone may change
/// that on a computer while this phone waits.
const BLOCKED: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Plan {
    /// The address of the account that the state is about.
    email: String,
    state: PlanState,
    /// How long the service lets the answer hold.
    fresh: Option<Duration>,
    asked: Option<Instant>,
    reads: Option<Receiver<Option<Told>>>,
}

/// One answer, and how long it holds when the service says so.
type Told = (PlanState, Option<Duration>);

/// The phone shows a problem only when the relay or the account explained it.
pub(super) fn remote_note(plan: &PlanState) -> Option<&'static str> {
    Some(match plan.obstacle()? {
        Obstacle::Paused => "Remote access is paused. Resume it on your computer.",
        Obstacle::Unverified => "Togle couldn’t check the relay. Your local work continues.",
        Obstacle::BetaEnded => {
            "The remote access beta ended. Check Account & plan on your computer."
        }
        _ => return None,
    })
}

/// The title and the words of the page for pairing, when the account can't
/// connect a phone now. Nothing for an account with remote access, whoever
/// gave it, and nothing as long as nobody knows. The relay decides either way,
/// so the page keeps its buttons.
pub(super) fn pairing_note(plan: &PlanState) -> Option<(&'static str, &'static str)> {
    Some(match plan.obstacle()? {
        Obstacle::Paused => (
            "Remote access paused",
            "On your computer, open Devices & access in Settings and choose Add device to resume remote access. Then pair this phone.",
        ),
        Obstacle::NeedsPro => (
            "Remote access is off",
            "Remote access needs Pro, an active trial or an invitation. Check Account & plan on your computer, then pair this phone.",
        ),
        Obstacle::BetaEnded => (
            "Remote access is off",
            "The remote access beta of this account ended. Check Account & plan on your computer.",
        ),
        Obstacle::Unsaid => (
            "Remote access is unavailable",
            "Check your account and device setup on your computer, then pair this phone.",
        ),
        Obstacle::Held | Obstacle::Unverified | Obstacle::PassExpired | Obstacle::GroupChanged => {
            return None;
        }
    })
}

impl Plan {
    /// The plan of the account that is signed in now. Reads it when it is due,
    /// and nothing else on the phone waits for the answer.
    pub fn follow(&mut self, ctx: &Context, store: &Path, email: &str) -> &PlanState {
        if self.email != email {
            *self = Self {
                email: email.to_owned(),
                ..Self::default()
            };
            self.state.standing = Standing::Reading;
        }
        let answer = self.reads.as_ref().map(Receiver::try_recv);
        if let Some(answer) = answer.filter(|answer| *answer != Err(TryRecvError::Empty)) {
            self.reads = None;
            if let Ok(Some(told)) = answer {
                (self.state, self.fresh) = told;
            } else {
                self.state = PlanState {
                    standing: Standing::Unavailable,
                    ..PlanState::default()
                };
                self.fresh = None;
            }
        }
        let ends = self.state.access().and_then(|access| access.holds());
        let ends = ends.map(Duration::from_millis);
        if ends.is_some_and(|left| self.asked.is_none_or(|at| at.elapsed() >= left)) {
            // A paid period or a trial ended. Only the service knows the rest.
            self.state.standing = Standing::Reading;
            self.asked = None;
        }
        let holds = match self.state.access() {
            Some(_) => {
                let blocked = self.state.obstacle().is_some();
                let most = if blocked { BLOCKED } else { FRESH };
                let fresh = self.fresh.unwrap_or(FRESH).min(most);
                ends.map_or(fresh, |left| left.min(fresh))
            }
            None => RETRY,
        };
        if self.reads.is_none() && self.asked.is_none_or(|at| at.elapsed() >= holds) {
            self.asked = Some(Instant::now());
            let (store, email) = (store.to_owned(), email.to_owned());
            let (tx, rx) = sync_channel(1);
            let window = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(read(store, &email));
                window.request_repaint();
            });
            self.reads = Some(rx);
        }
        let elapsed = self.asked.map(|at| at.elapsed()).unwrap_or_default();
        let remaining = holds.saturating_sub(elapsed);
        if !remaining.is_zero() {
            ctx.request_repaint_after(remaining);
        }
        &self.state
    }

    /// What a made-up account includes.
    #[cfg(test)]
    pub fn tell(&mut self, email: &str, state: PlanState) {
        *self = Self {
            email: email.to_owned(),
            state,
            asked: Some(Instant::now()),
            ..Self::default()
        };
    }
}

/// Asks the account service. None means that someone else signed in since.
fn read(store: PathBuf, email: &str) -> Option<Told> {
    let account = Account::new(ACCOUNT?, PUBLIC?).ok()?;
    let vault = services::vault(&store).ok()?;
    let saved = vault.read(Record::Account).ok().flatten()?;
    let session = account.restore(&saved).ok()?;
    if session.email() != email {
        return None;
    }
    let mut state = PlanState {
        standing: Standing::Unavailable,
        ..PlanState::default()
    };
    let at = now().ok()?;
    let session = match connection::current(&vault, &account, session, at) {
        Ok(Some(session)) if session.email() == email => session,
        Ok(Some(_)) => return None,
        Ok(None) => {
            state.standing = Standing::SignInAgain;
            return Some((state, None));
        }
        Err(_) => return Some((state, None)),
    };
    let mut again = None;
    match account.access(&session, at) {
        Ok(mut report) => {
            if report.access.worker {
                let relay = RELAY.and_then(|url| connection::relay(url).ok());
                let group = relay
                    .zip(session.access(at))
                    .and_then(|(relay, token)| relay.group_access(token).ok());
                report.access.blocked = match group {
                    None => {
                        report.again = Some(report.again.unwrap_or(u64::MAX).min(30_000));
                        Some(Obstacle::Unverified)
                    }
                    Some(group) if group.expires_at <= report.access.as_of => {
                        Some(Obstacle::BetaEnded)
                    }
                    Some(group) => {
                        let until = group.expires_at - report.access.as_of;
                        report.again =
                            Some(report.again.unwrap_or(FRESH.as_millis() as u64).min(until));
                        group.paused.then_some(Obstacle::Paused)
                    }
                };
            }
            state.standing = Standing::Known(report.access);
            state.waitlisted = Some(report.waitlisted);
            again = report.again.map(Duration::from_millis);
        }
        Err(NoAnswer::SignIn) => state.standing = Standing::SignInAgain,
        Err(NoAnswer::Missing | NoAnswer::Unavailable) => {
            state.waitlisted = account.waitlist(&session, at, Waitlist::Read).ok();
        }
    }
    Some((state, again))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::vault::Vault;
    use togle_session::account_plan::{Access, Features, Subscription};

    #[test]
    fn an_expired_reader_uses_the_session_renewed_by_another_reader() -> anyhow::Result<()> {
        let folder = tempfile::tempdir()?;
        let vault = Vault::new(folder.path().to_owned());
        let origin = "https://fixture.togle.app";
        let account = Account::new(origin, "test-public")?;
        let stored = |user: &str, end: u64| {
            serde_json::json!({
                "access":"test", "refresh":"fake", "expires_at":end, "user":user,
                "email":"one@example.com", "origin":origin
            })
            .to_string()
        };
        let refresh =
            || connection::current(&vault, &account, account.restore(&stored("one", 1))?, 1_000);
        vault.save(Record::Account, &stored("one", 90_000))?;
        assert!(refresh()?.unwrap().access(1_000).is_some());
        vault.save(Record::Account, &stored("two", 90_000))?;
        assert!(refresh().is_err());
        let replacement = account.restore(&vault.read(Record::Account)?.unwrap())?;
        assert_eq!(replacement.user(), "two");
        vault.forget_account()?;
        assert!(refresh()?.is_none());
        Ok(())
    }

    #[test]
    fn a_failed_read_does_not_keep_a_paid_status_visible() {
        let folder = tempfile::tempdir().unwrap();
        let mut plan = Plan::default();
        plan.tell(
            "one@example.com",
            PlanState {
                standing: Standing::Known(Access {
                    pro: true,
                    ..Access::default()
                }),
                ..PlanState::default()
            },
        );
        let (tx, rx) = sync_channel(1);
        tx.send(None).unwrap();
        plan.reads = Some(rx);
        let state = plan.follow(&Context::default(), folder.path(), "one@example.com");
        assert_eq!(state.standing, Standing::Unavailable);
        assert!(!state.pro());
    }

    #[test]
    fn an_unverified_relay_does_not_offer_a_resume() {
        let state = |blocked| PlanState {
            standing: Standing::Known(Access {
                worker: true,
                blocked,
                ..Access::default()
            }),
            ..PlanState::default()
        };
        assert!(remote_note(&state(None)).is_none());
        assert!(
            remote_note(&state(Some(Obstacle::Paused)))
                .unwrap()
                .contains("Resume")
        );
        let note = remote_note(&state(Some(Obstacle::Unverified))).unwrap();
        assert!(note.contains("check the relay") && !note.contains("Resume"));
    }

    /// The ten accounts of the contract on the page that pairs this phone.
    /// Only an account without remote access hears what is missing, and only
    /// the one that says that it needs Pro hears of Pro.
    #[test]
    fn the_pairing_page_is_right_for_each_of_the_ten_accounts() {
        let on = Features {
            remote_access: true,
            ..Features::default()
        };
        let paid = |subscription| Access {
            pro: true,
            subscription,
            features: on,
            ..Access::default()
        };
        let needs = Access {
            blocked: Some(Obstacle::NeedsPro),
            ..Access::default()
        };
        let off = "Remote access needs Pro, an active trial or an invitation.";
        let beta = Access {
            reach_beta: true,
            features: on,
            ..Access::default()
        };
        let accounts = [
            ("free", needs.clone(), Some(off)),
            (
                "beta",
                Access {
                    studio_beta: true,
                    ..needs.clone()
                },
                Some(off),
            ),
            ("waitlist", needs.clone(), Some(off)),
            ("active", paid(Subscription::Active), None),
            ("ending", paid(Subscription::Ending), None),
            (
                "expired",
                Access {
                    subscription: Subscription::Expired,
                    ..needs
                },
                Some(off),
            ),
            (
                "trial",
                Access {
                    trial_until: Some(1),
                    features: on,
                    ..Access::default()
                },
                None,
            ),
            ("reach_beta", beta.clone(), None),
            (
                "disabled",
                Access {
                    features: Features::default(),
                    blocked: Some(Obstacle::Paused),
                    ..paid(Subscription::Active)
                },
                Some("choose Add device to resume remote access."),
            ),
            (
                "transferred",
                Access {
                    worker: true,
                    ..beta
                },
                None,
            ),
        ];
        let note = |access: &Access| {
            pairing_note(&PlanState {
                standing: Standing::Known(access.clone()),
                ..PlanState::default()
            })
        };
        for (name, access, says) in accounts {
            let told = note(&access);
            assert_eq!(told.is_some(), says.is_some(), "{name}");
            if let (Some((_, words)), Some(says)) = (told, says) {
                assert!(words.contains(says), "{name}: {words}");
            }
            // Without the details nobody knows why, so Pro is no answer.
            let silent = note(&Access {
                blocked: None,
                ..access.clone()
            });
            assert_eq!(silent.is_some(), !access.features.remote_access, "{name}");
            if let Some((title, words)) = silent {
                assert_eq!(title, "Remote access is unavailable", "{name}");
                assert!(
                    !words.contains("Pro") && !words.contains("resume"),
                    "{name}"
                );
            }
        }
        for standing in [
            Standing::Reading,
            Standing::Unavailable,
            Standing::SignInAgain,
        ] {
            let state = PlanState {
                standing,
                ..PlanState::default()
            };
            assert_eq!(pairing_note(&state), None);
        }
    }

    #[test]
    fn a_plan_belongs_to_the_account_that_is_signed_in() {
        let folder = tempfile::tempdir().unwrap();
        let (ctx, store) = (Context::default(), folder.path().join("devices"));
        let mut plan = Plan::default();
        let pro = PlanState {
            standing: Standing::Known(Access {
                pro: true,
                ..Access::default()
            }),
            ..PlanState::default()
        };
        plan.tell("one@example.com", pro);
        assert!(plan.follow(&ctx, &store, "one@example.com").pro());
        // The answer for the first account may still be on its way.
        let (tx, rx) = sync_channel(1);
        tx.send(Some((plan.state.clone(), None))).unwrap();
        plan.reads = Some(rx);
        let other = plan.follow(&ctx, &store, "two@example.com");
        assert_eq!(other.standing, Standing::Reading);
    }

    #[test]
    fn a_period_that_ended_is_asked_again() {
        let folder = tempfile::tempdir().unwrap();
        let (ctx, store) = (Context::default(), folder.path().join("devices"));
        let mut plan = Plan::default();
        let ends = |left: u64| PlanState {
            standing: Standing::Known(Access {
                pro: true,
                as_of: 1_000,
                paid_until: Some(1_000 + left),
                ..Access::default()
            }),
            ..PlanState::default()
        };
        plan.tell("one@example.com", ends(60_000));
        assert!(plan.follow(&ctx, &store, "one@example.com").pro());
        assert!(plan.reads.is_none());
        plan.tell("one@example.com", ends(1));
        std::thread::sleep(Duration::from_millis(5));
        let ended = plan.follow(&ctx, &store, "one@example.com");
        assert_eq!(ended.standing, Standing::Reading);
        assert!(plan.reads.is_some());
    }
}
