//! Local schedule proposals. A review lives in memory on the owning host.
//! Confirm consumes it once and rechecks the complete proposal and authority.
#[cfg(feature = "reach-setup")]
mod paired;
mod planning;
mod routing;
#[cfg(test)]
mod tests;
mod time;

use super::{Host, schedule_offer::Offer};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, Instant},
};
use togle_session::{
    Schedule,
    schedules::chat::{self, Confirm, Intent, Reply, Request},
};

const EXPIRED: &str = "That review expired or changed. Ask me to show the schedule again.";
const LIFETIME: Duration = Duration::from_secs(15 * 60);
const LIMIT: usize = 64;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Actor {
    Desktop(u64),
    #[cfg(feature = "reach-setup")]
    Phone(String),
}
#[derive(PartialEq, Eq)]
struct Scope {
    actor: Actor,
    folder: PathBuf,
    account: Option<String>,
    #[cfg(feature = "reach-setup")]
    phone: Option<paired::Permission>,
}

#[derive(PartialEq, Eq, Clone)]
struct Worker {
    key: String,
    name: String,
    profile: String,
}
#[derive(PartialEq, Eq)]
struct Review {
    action: Confirm,
    schedule: Schedule,
    worker: Worker,
    target: Option<(u64, u64)>,
    paused: bool,
}
enum Step {
    Choose(Vec<Worker>),
    Review(Box<Review>),
}

struct Hold {
    ticket: String,
    scope: Scope,
    since: Instant,
    intent: Intent,
    step: Step,
}

#[derive(Default)]
pub(super) struct Pending(BTreeMap<Actor, Hold>);

impl Pending {
    fn take(&mut self, scope: &Scope, ticket: &str) -> Result<Hold> {
        let hold = self.0.get(&scope.actor).context(EXPIRED)?;
        ensure!(hold.ticket == ticket, EXPIRED);
        let held = self.0.remove(&scope.actor).context(EXPIRED)?;
        ensure!(
            held.scope == *scope && held.since.elapsed() < LIFETIME,
            EXPIRED
        );
        Ok(held)
    }
    fn prepare(&mut self, scope: Scope, intent: Intent, step: Step) -> Result<Reply> {
        self.0.retain(|_, item| item.since.elapsed() < LIFETIME);
        if self.0.len() >= LIMIT
            && let Some(first) = self
                .0
                .iter()
                .min_by_key(|(_, item)| item.since)
                .map(|(key, _)| key.clone())
        {
            self.0.remove(&first);
        }
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes)
            .map_err(|_| anyhow::anyhow!("Could not prepare this review."))?;
        let ticket = format!("{:032x}", u128::from_le_bytes(bytes));
        let reply = match &step {
            Step::Choose(list) => Reply::Choose {
                ticket: ticket.clone(),
                description: "Which profile should run this task?".into(),
                workers: list.iter().map(|w| w.name.clone()).collect(),
            },
            Step::Review(review) => Reply::Review {
                ticket: ticket.clone(),
                description: review.description(),
                confirm: review.action,
            },
        };
        self.0.insert(
            scope.actor.clone(),
            Hold {
                ticket,
                scope,
                since: Instant::now(),
                intent,
                step,
            },
        );
        Ok(reply)
    }
}

impl Host {
    pub(super) fn desktop_schedule_chat(
        &mut self,
        client: u64,
        account: Option<String>,
        folder: PathBuf,
        request: Request,
    ) -> Result<Reply> {
        ensure!(
            self.geni.connection()?.context == account,
            "Your account changed. Review the request again."
        );
        ensure!(
            folder.is_absolute() && folder.is_dir(),
            "Choose a project folder before scheduling."
        );
        let folder = folder.canonicalize()?;
        let now = crate::workspace::now();
        let zone = self.workspace.scheduled_jobs(now).timezone;
        let grant = format!("{:032x}", u128::from_le_bytes(self.instance));
        let offer = self.schedule_choices(
            &folder, grant, &zone, now,
            // The model ticket already waited for any authorized refresh.
            false,
        )?;
        let scope = Scope {
            actor: Actor::Desktop(client),
            account,
            folder,
            #[cfg(feature = "reach-setup")]
            phone: None,
        };
        self.schedule_chat(scope, offer, request, now)
    }

    fn schedule_chat(
        &mut self,
        scope: Scope,
        offer: Offer,
        request: Request,
        now: i64,
    ) -> Result<Reply> {
        ensure!(
            offer.setup.valid(),
            "The agent list changed. Review it in Scheduled."
        );
        let (intent, selected, reviewed) = match request {
            Request::Propose { text } => {
                self.schedule_reviews.0.remove(&scope.actor);
                (
                    chat::parse(&text).context("Give the task name and a time.")?,
                    None,
                    None,
                )
            }
            Request::Choose { ticket, index } => {
                let hold = self.schedule_reviews.take(&scope, &ticket)?;
                let Step::Choose(workers) = hold.step else {
                    anyhow::bail!(EXPIRED);
                };
                (
                    hold.intent,
                    Some(workers.get(index).context(EXPIRED)?.clone()),
                    None,
                )
            }
            Request::Cancel { ticket } => {
                self.schedule_reviews.take(&scope, &ticket)?;
                return Ok(Reply::Note(
                    "Cancelled. Your schedules are unchanged.".into(),
                ));
            }
            Request::Confirm { ticket } => {
                let hold = self.schedule_reviews.take(&scope, &ticket)?;
                let Step::Review(review) = hold.step else {
                    anyhow::bail!(EXPIRED);
                };
                (hold.intent, Some(review.worker.clone()), Some(review))
            }
        };
        let plan = self.plan_schedule(&scope, &offer, &intent, selected.as_ref(), now)?;
        if let Some(want) = reviewed {
            let Step::Review(current) = plan else {
                anyhow::bail!(EXPIRED);
            };
            ensure!(want == current, EXPIRED);
            return self.approve_schedule(scope, offer, *current, now);
        }
        self.schedule_reviews.prepare(scope, intent, plan)
    }

    fn approve_schedule(
        &mut self,
        scope: Scope,
        offer: Offer,
        review: Review,
        now: i64,
    ) -> Result<Reply> {
        let Review {
            action,
            schedule,
            target,
            worker,
            ..
        } = review;
        let host = planning::here();
        if action == Confirm::Remove {
            let (id, version) = target.context(EXPIRED)?;
            self.workspace.remove_job(id, version)?;
            return Ok(Reply::Note(format!(
                "Removed the schedule. Earlier reports are still available on {host}."
            )));
        }
        match scope.actor {
            Actor::Desktop(_) => {
                let (id, version) = target.unzip();
                self.workspace.save_job(id, version, schedule, now)?;
                let _ = (worker, offer);
            }
            #[cfg(feature = "reach-setup")]
            Actor::Phone(device) => {
                self.apply_phone_review(&device, &offer, worker.key, schedule, target, now)?;
            }
        }
        Ok(Reply::Note(if action == Confirm::Change {
            format!("Saved the schedule changes on {host}.")
        } else {
            format!("Scheduled the task on {host}. You can review its next run in Tasks.")
        }))
    }
}
