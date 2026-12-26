//! What the Togle account of this computer includes, and its place on the
//! waitlist for Togle Pro. The account service says both, and one place in
//! the host keeps its answer. Nothing that works on this computer waits for
//! it: only the functions of [`Feature`] ask, each for itself.
use serde::{Deserialize, Serialize};

/// A function that needs more than Togle Free. The names are those of the
/// account service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    /// The microphone of Togle Studio.
    Studio,
    /// Devices that reach each other through the relay of Togle.
    RemoteAccess,
    /// Private answers during a call.
    LiveAssistance,
    /// Opt-in backup and sync of scheduled reports.
    HistorySync,
}

impl Feature {
    pub const ALL: [Self; 4] = [
        Self::Studio,
        Self::RemoteAccess,
        Self::LiveAssistance,
        Self::HistorySync,
    ];
}

/// Whether the account includes a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// Nobody is signed in, or the account service gave no usable answer.
    /// This is no cancellation, and it is no Pro either.
    Unknown,
}

/// The paid period of an account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Subscription {
    #[default]
    None,
    Active,
    /// The renewal is off. Pro stays until the period ends.
    Ending,
    Expired,
}

/// The account service lists every function, so a missing one is no answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Features {
    pub studio: bool,
    pub remote_access: bool,
    /// Reserved wire field. The paused GitHub experiment is not offered.
    pub hosted_monitoring: bool,
    pub live_assistance: bool,
    pub history_sync: bool,
}

/// Why Togle connects no devices of an account. This picks the words and the
/// next step and grants nothing: whether a device connects is always the
/// answer of the relay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Obstacle {
    /// Remote access is off for the account, and the account can switch it on.
    Paused,
    /// The service holds it off, and the account can't change that.
    Held,
    /// The time ended that the relay gave to an account of the beta.
    BetaEnded,
    /// The account has no Pro, no trial and no beta.
    NeedsPro,
    /// The pass of this device ran out, or its clock is wrong. The managing
    /// computer can invite it again.
    PassExpired,
    /// A new invitation must verify any replacement of the saved group.
    GroupChanged,
    /// A Worker manages access, but its live status could not be read.
    Unverified,
    /// Nobody said why, or in a way that this Togle does not know.
    #[default]
    #[serde(other)]
    Unsaid,
}

/// One answer of the account service. The times are in milliseconds and
/// follow the clock of the service.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Access {
    /// A paid period runs. A trial and the betas are no Pro.
    pub pro: bool,
    pub subscription: Subscription,
    pub as_of: u64,
    pub paid_until: Option<u64>,
    pub trial_until: Option<u64>,
    pub studio_beta: bool,
    pub reach_beta: bool,
    /// The relay keeps the devices of this account in a directory of its own.
    pub worker: bool,
    pub features: Features,
    /// Why the account has no remote access now, when someone explains it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<Obstacle>,
    /// What a month of Pro is proposed to cost, in cents of a US dollar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<u32>,
}

impl Access {
    pub fn includes(&self, feature: Feature) -> bool {
        match feature {
            Feature::Studio => self.features.studio,
            Feature::RemoteAccess => self.features.remote_access,
            Feature::LiveAssistance => self.features.live_assistance,
            Feature::HistorySync => self.features.history_sync,
        }
    }

    /// A trial or a beta gives this account more than Free without a paid
    /// period.
    pub fn extra(&self) -> bool {
        !self.pro && (self.trial().is_some() || self.studio_beta || self.reach_beta)
    }

    /// When the trial that runs now ends.
    pub fn trial(&self) -> Option<u64> {
        self.trial_until.filter(|end| *end > self.as_of)
    }

    /// How long this answer holds at most.
    pub fn holds(&self) -> Option<u64> {
        let ends = [self.paid_until, self.trial_until].into_iter().flatten();
        let left = ends.filter_map(|end| end.checked_sub(self.as_of));
        left.filter(|left| *left > 0).min()
    }
}

/// What is known about the account.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    #[default]
    SignedOut,
    /// The first answer is on its way.
    Reading,
    /// The service no longer takes the sign-in of this computer.
    SignInAgain,
    /// The service is out of reach, can't tell this yet or said something
    /// that nobody can use.
    Unavailable,
    Known(Access),
}

/// What the relay said the last time that this computer connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relay {
    /// Nothing asked it, or it did not answer.
    #[default]
    Unknown,
    Connected,
    /// It connects no devices for this account.
    Refused,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlanState {
    pub standing: Standing,
    /// Whether the account waits for Togle Pro. Nothing when the service
    /// can't tell. It can answer while the plan is not available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waitlisted: Option<bool>,
    /// Only this says whether devices connect. The function in the account
    /// says that they may.
    pub relay: Relay,
    /// The service changes something now, because someone pressed that.
    pub busy: bool,
    /// Why the last such change failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

impl PlanState {
    pub fn signed_in(&self) -> bool {
        self.standing != Standing::SignedOut
    }

    pub fn access(&self) -> Option<&Access> {
        match &self.standing {
            Standing::Known(access) => Some(access),
            _ => None,
        }
    }

    /// Whether the account includes this function.
    pub fn has(&self, feature: Feature) -> Answer {
        match self.access() {
            Some(access) if access.includes(feature) => Answer::Yes,
            Some(_) => Answer::No,
            None => Answer::Unknown,
        }
    }

    /// The account has a paid period.
    pub fn pro(&self) -> bool {
        self.access().is_some_and(|access| access.pro)
    }

    /// Whether the person can join the waitlist or leave it. Who pays for Pro
    /// has nothing to wait for.
    pub fn takes_waitlist(&self) -> bool {
        self.signed_in() && self.waitlisted.is_some() && !self.pro()
    }

    /// The relay connects no devices for this account.
    pub fn remote_paused(&self) -> bool {
        self.signed_in() && self.relay == Relay::Refused
    }

    /// Why devices don't connect through Togle now. A connection says more
    /// than any explanation. A refusal or a missing function that nobody
    /// explains stays [`Obstacle::Unsaid`]: a paused account can look the same
    /// as one that needs Pro.
    pub fn obstacle(&self) -> Option<Obstacle> {
        let refused = self.relay == Relay::Refused;
        let unsaid = |off: bool| off.then_some(Obstacle::Unsaid);
        match &self.standing {
            _ if self.relay == Relay::Connected => None,
            Standing::Known(access) => {
                let off = refused || !access.features.remote_access;
                access.blocked.or_else(|| unsaid(off))
            }
            Standing::Reading | Standing::Unavailable => unsaid(refused),
            Standing::SignedOut | Standing::SignInAgain => None,
        }
    }

    /// Whether adding a device can work. With an unknown plan the relay
    /// decides, once someone tries.
    pub fn may_add(&self) -> bool {
        let included = self.has(Feature::RemoteAccess) != Answer::No && self.obstacle().is_none();
        self.signed_in()
            && match self.relay {
                Relay::Connected => true,
                Relay::Unknown => included,
                Relay::Refused => false,
            }
    }
}

/// What someone wants from the account service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanRequest {
    /// What the host knows. It asks the service when that is old.
    Show,
    /// Asks the service again.
    Read,
    JoinWaitlist,
    LeaveWaitlist,
    /// Switches remote access on for an account that has it off. Only a host
    /// that tells [`Obstacle::Paused`] knows this.
    ResumeRemote,
}

impl PlanRequest {
    /// Someone pressed it, and it changes the account.
    pub fn changes(self) -> bool {
        !matches!(self, Self::Show | Self::Read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(access: Access) -> PlanState {
        PlanState {
            standing: Standing::Known(access),
            waitlisted: Some(false),
            ..PlanState::default()
        }
    }

    #[test]
    fn only_an_answer_says_yes_or_no() {
        for standing in [
            Standing::SignedOut,
            Standing::Reading,
            Standing::SignInAgain,
            Standing::Unavailable,
        ] {
            let state = PlanState {
                standing,
                ..PlanState::default()
            };
            assert!(!state.pro());
            for feature in Feature::ALL {
                assert_eq!(state.has(feature), Answer::Unknown);
            }
        }
        let beta = known(Access {
            studio_beta: true,
            features: Features {
                studio: true,
                ..Features::default()
            },
            ..Access::default()
        });
        assert_eq!(beta.has(Feature::Studio), Answer::Yes);
        assert_eq!(beta.has(Feature::LiveAssistance), Answer::No);
        assert!(!beta.pro() && beta.takes_waitlist());
    }

    #[test]
    fn the_relay_decides_whether_devices_connect() {
        let mut state = known(Access::default());
        assert!(!state.may_add() && !state.remote_paused());
        // It still connects a group that the account doesn't include.
        state.relay = Relay::Connected;
        assert!(state.may_add());
        let mut allowed = known(Access {
            features: Features {
                remote_access: true,
                ..Features::default()
            },
            ..Access::default()
        });
        assert!(allowed.may_add());
        allowed.relay = Relay::Refused;
        assert!(!allowed.may_add() && allowed.remote_paused());
        let unknown = PlanState {
            standing: Standing::Unavailable,
            ..PlanState::default()
        };
        assert!(unknown.may_add() && !PlanState::default().may_add());
    }

    #[test]
    fn an_explanation_stops_a_try_and_never_a_connection() {
        let mut paused = known(Access {
            blocked: Some(Obstacle::Held),
            features: Features {
                remote_access: true,
                ..Features::default()
            },
            ..Access::default()
        });
        assert_eq!(paused.obstacle(), Some(Obstacle::Held));
        assert!(!paused.may_add() && !paused.remote_paused());
        paused.relay = Relay::Connected;
        assert_eq!(paused.obstacle(), None);
        assert!(paused.may_add());
    }

    #[test]
    fn a_missing_reason_stays_unsaid_and_only_the_account_names_pro() {
        // A paused Pro account can look like this without its details.
        let paused = known(Access {
            pro: true,
            subscription: Subscription::Active,
            ..Access::default()
        });
        let free = known(Access::default());
        let unknown = |standing| PlanState {
            standing,
            ..PlanState::default()
        };
        for relay in [Relay::Unknown, Relay::Refused] {
            for state in [&paused, &free] {
                let state = PlanState {
                    relay,
                    ..state.clone()
                };
                assert_eq!(state.obstacle(), Some(Obstacle::Unsaid), "{relay:?}");
                assert!(!state.may_add());
            }
        }
        for standing in [Standing::Reading, Standing::Unavailable] {
            let mut state = unknown(standing);
            assert_eq!(state.obstacle(), None);
            state.relay = Relay::Refused;
            assert_eq!(state.obstacle(), Some(Obstacle::Unsaid));
        }
        for standing in [Standing::SignedOut, Standing::SignInAgain] {
            let mut state = unknown(standing);
            state.relay = Relay::Refused;
            assert_eq!(state.obstacle(), None);
        }
        let mut needs = known(Access {
            blocked: Some(Obstacle::NeedsPro),
            ..Access::default()
        });
        needs.relay = Relay::Refused;
        assert_eq!(needs.obstacle(), Some(Obstacle::NeedsPro));
    }

    #[test]
    fn a_window_and_a_host_of_other_versions_understand_each_other() {
        let state = known(Access {
            blocked: Some(Obstacle::Paused),
            price: Some(800),
            ..Access::default()
        });
        let mut said = serde_json::to_value(&state).unwrap();
        let read = |said: &serde_json::Value| -> PlanState {
            serde_json::from_value(said.clone()).unwrap()
        };
        assert_eq!(read(&said), state);
        let access = &mut said["standing"]["known"];
        access["blocked"] = "something_new".into();
        assert_eq!(read(&said).obstacle(), Some(Obstacle::Unsaid));
        let access = said["standing"]["known"].as_object_mut().unwrap();
        access.retain(|name, _| name != "blocked" && name != "price");
        assert_eq!(read(&said), known(Access::default()));
    }

    #[test]
    fn an_answer_holds_until_the_next_deadline() {
        let access = |paid_until, trial_until| Access {
            as_of: 1_000,
            paid_until,
            trial_until,
            ..Access::default()
        };
        assert_eq!(access(None, None).holds(), None);
        assert_eq!(access(Some(1_000), Some(900)).holds(), None);
        assert_eq!(access(Some(5_000), Some(3_000)).holds(), Some(2_000));
        assert_eq!(access(None, Some(900)).trial(), None);
        assert_eq!(access(None, Some(3_000)).trial(), Some(3_000));
    }

    #[test]
    fn the_state_goes_to_the_window_and_back() {
        for state in [PlanState::default(), known(Access::default())] {
            let sent = serde_json::to_string(&state).unwrap();
            assert_eq!(serde_json::from_str::<PlanState>(&sent).unwrap(), state);
        }
    }
}
