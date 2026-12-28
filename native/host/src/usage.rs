//! Count usage off the host request thread. The worker retains numeric readings
//! and identifiers only, and only reads profiles managed by this workspace.
use crate::{local, workspace};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use togle_session::{AgentProfile, AgentUsage, ProfileUsage, Provider, Usage};

mod accounts;
mod agy;
mod plans;
mod transcripts;
pub(crate) use plans::Running;
pub(crate) use transcripts::{claude_tokens, codex_window};

/// How long a count answers. The next one starts earlier and may still run
/// when someone confirms what a review showed.
#[cfg(feature = "geni-api")]
const LASTS: Duration = Duration::from_secs(120);

#[derive(Default)]
pub(crate) struct Meter {
    ready: Option<(Instant, Reading)>,
    index: transcripts::Index,
    worker: Option<Receiver<(transcripts::Index, Reading)>>,
    plans: plans::Plans,
    agy: agy::Quotas,
}

#[derive(Default)]
struct Reading {
    profiles: Vec<(String, ProfileUsage)>,
    /// What each subscription last reported about its limits.
    #[cfg(feature = "geni-api")]
    limits: Vec<(String, transcripts::Latest)>,
    checked_at: i64,
    partial: bool,
    unavailable: bool,
}

impl Reading {
    fn count(index: &mut transcripts::Index) -> Self {
        let now = workspace::now();
        let mut reading = Self {
            checked_at: now,
            ..Self::default()
        };
        index.prune(now);
        let mut budget = 512 * 1024 * 1024;
        for provider in Provider::ALL {
            let Ok(profiles) = local::read_profiles(provider) else {
                reading.partial = true;
                continue;
            };
            for profile in profiles {
                if reading.profiles.len() >= 128 {
                    reading.partial = true;
                    break;
                }
                let Ok(home) = local::home(provider, &profile.id) else {
                    reading.partial = true;
                    continue;
                };
                let (tokens, partial) = index.read(provider, &home, now, &mut budget);
                reading.partial |= partial;
                let limits = if provider == Provider::Codex {
                    index.limits(&home, now)
                } else {
                    Vec::new()
                };
                #[cfg(feature = "geni-api")]
                if provider == Provider::Codex
                    && let Some(latest) = index.latest(&home, now)
                {
                    reading.limits.push((profile.id.clone(), latest));
                }
                reading.profiles.push((
                    profile.id,
                    ProfileUsage {
                        provider,
                        name: profile.name,
                        weekly_tokens: tokens,
                        partial,
                        limits,
                        session_costs: Vec::new(),
                        account: match provider {
                            Provider::Codex => accounts::codex(&home),
                            // Claude Code says it with its limits.
                            Provider::Claude
                            | Provider::Hermes
                            | Provider::Grok
                            | Provider::Antigravity => None,
                        },
                    },
                ));
            }
        }
        reading.unavailable = reading.partial && reading.profiles.is_empty();
        reading
    }

    fn report(&self, plans: &plans::Plans, agy: &agy::Quotas) -> AgentUsage {
        let mut report = AgentUsage {
            checked_at: self.checked_at,
            partial: self.partial,
            unavailable: self.unavailable,
            ..Default::default()
        };
        let now = workspace::now() as u64;
        for (id, profile) in &self.profiles {
            let mut item = profile.clone();
            if item.provider == Provider::Claude {
                item.limits = plans.windows(id, now);
                item.account = plans.account(id);
            } else if item.provider == Provider::Antigravity {
                item.limits = agy.windows(id, now);
            }
            item.limits
                .retain(|window| window.resets_at.is_none_or(|at| at > now));
            report.profiles.push(item);
        }
        report
    }
}

#[cfg(feature = "geni-api")]
#[derive(Default)]
pub(crate) struct Allowance {
    pub remaining: Option<u16>,
    pub verified: bool,
    pub can_refresh: bool,
}

impl Meter {
    #[cfg(feature = "geni-api")]
    pub(crate) fn allowance(
        &self,
        id: &str,
        now: i64,
        signed_in: Option<i64>,
        reserve: u16,
    ) -> Allowance {
        let Some((_, reading)) = self.ready.as_ref().filter(|_| !self.waits()) else {
            return Allowance::default();
        };
        let Some((_, profile)) = reading
            .profiles
            .iter()
            .find(|(key, row)| key == id && row.provider == Provider::Codex)
        else {
            return Allowance::default();
        };
        let latest = reading.limits.iter().find(|(key, _)| key == id);
        let (left, confirmed) =
            latest.map_or((None, false), |(_, latest)| latest.left(now, signed_in));
        let complete = !profile.partial && !reading.unavailable;
        let verified = confirmed && complete;
        Allowance {
            // Keep the guard against a known low balance even for a single
            // manual task. Don't advertise an old positive balance as current.
            remaining: left.filter(|&value| verified || value <= reserve),
            verified,
            can_refresh: complete && signed_in.is_some() && !confirmed,
        }
    }

    pub fn report(&mut self) -> AgentUsage {
        self.report_with_age(Duration::from_secs(60))
    }

    /// The report for someone who looks at it. Only this and an open Claude
    /// conversation start the program that knows Claude's limits.
    pub fn look(&mut self) -> AgentUsage {
        let asks = self.plans.ask(None) | self.agy.ask(None);
        let mut report = self.report();
        report.pending |= asks;
        report
    }

    /// Adds what is left of the account to a conversation that is open. Codex
    /// says it in the conversation itself.
    pub fn complete(&mut self, usage: &mut Usage, profile: &AgentProfile) {
        let now = workspace::now() as u64;
        let mut windows = match profile.provider {
            Provider::Claude => {
                self.plans.ask(Some(&profile.id));
                self.plans.windows(&profile.id, now).into_iter()
            }
            Provider::Antigravity => {
                self.agy.ask(Some(&profile.id));
                self.agy.windows(&profile.id, now).into_iter()
            }
            _ => return,
        };
        usage.primary = windows.next();
        usage.secondary = windows.next();
    }

    /// Whether an answer has to wait for a count.
    #[cfg(feature = "geni-api")]
    fn waits(&self) -> bool {
        self.ready
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() >= LASTS)
    }

    /// Starts a count when the last one is a minute old. That one answers
    /// until the new one is there, so a save never fails because of its own
    /// count. This never extends an allowance, a reset time or a sign-in.
    #[cfg(feature = "geni-api")]
    pub(crate) fn settling(&mut self) -> bool {
        self.report();
        self.waits()
    }

    /// The same for a review. Someone may read it for a while.
    #[cfg(feature = "geni-api")]
    pub(crate) fn review_settling(&mut self) -> bool {
        self.report_with_age(Duration::from_secs(30));
        self.waits()
    }

    #[cfg(all(test, feature = "geni-api"))]
    pub(crate) fn age_scan(&mut self, age: Duration) {
        self.ready.as_mut().expect("a completed test scan").0 = Instant::now() - age;
    }

    fn report_with_age(&mut self, max_age: Duration) -> AgentUsage {
        if let Some(worker) = self.worker.take() {
            match worker.try_recv() {
                Ok((index, reading)) => {
                    self.index = index;
                    self.ready = Some((Instant::now(), reading));
                }
                Err(TryRecvError::Empty) => self.worker = Some(worker),
                Err(TryRecvError::Disconnected) => {
                    self.ready = Some((
                        Instant::now(),
                        Reading {
                            unavailable: true,
                            ..Default::default()
                        },
                    ))
                }
            }
        }
        if self.worker.is_none()
            && self
                .ready
                .as_ref()
                .is_none_or(|(at, _)| at.elapsed() >= max_age)
        {
            let (tx, rx) = mpsc::sync_channel(1);
            let mut index = std::mem::take(&mut self.index);
            if std::thread::Builder::new()
                .name("togle-usage-counter".into())
                .spawn(move || {
                    let reading = Reading::count(&mut index);
                    let _ = tx.send((index, reading));
                })
                .is_ok()
            {
                self.worker = Some(rx);
            } else {
                return AgentUsage {
                    unavailable: true,
                    ..Default::default()
                };
            }
        }
        let mut report = self
            .ready
            .as_ref()
            .map(|(_, reading)| reading.report(&self.plans, &self.agy))
            .unwrap_or_default();
        report.pending = self.worker.is_some();
        report
    }
}
