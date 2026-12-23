//! Match visible jobs and available profiles before building a review.
//! Rebuilding on approval detects changed jobs and replacement accounts.
use super::{
    Actor, Confirm, EXPIRED, Host, Intent, Offer, Result, Review, Scope, Step, Worker, time,
};
use crate::server::schedule_offer::repeated;
use anyhow::{Context, ensure};
use togle_session::{
    Repeat, Schedule, ScheduledJob,
    schedules::{
        agent::{self, Place},
        chat::normalized,
    },
};

const NO_WORKER: &str = "Choose an available subscription profile in Scheduled under Tasks. A recent allowance above the reserve is required.";
const NO_MATCH: &str = "I need one matching schedule. Check the name in Scheduled under Tasks.";

/// The computer that owns these schedules and runs their agents.
pub(super) fn here() -> String {
    crate::computer::name().unwrap_or_else(|| "this computer".into())
}

fn choices(offer: &Offer, available: bool) -> Vec<Worker> {
    let mut choices = offer
        .setup
        .workers
        .iter()
        .filter(|w| !available || (w.automatic && !offer.setup.reading))
        .filter_map(|w| {
            Some(Worker {
                key: w.key.clone(),
                name: w.name.clone(),
                profile: offer.profiles.get(&w.key)?.clone(),
            })
        })
        .collect::<Vec<_>>();
    choices.sort_by(|a, b| a.name.cmp(&b.name).then(a.key.cmp(&b.key)));
    choices
}

fn requested(text: &str, workers: &mut Vec<Worker>) -> Result<String> {
    let host = here();
    let place = Place {
        name: &host,
        server: false,
        runs_geni: true,
    };
    let names = workers.iter().map(|worker| worker.name.as_str());
    let Some(work) = agent::assign(text, place, names) else {
        anyhow::bail!("I couldn’t find that agent on {host}. Check its name in Agents.");
    };
    *workers = work
        .agents
        .into_iter()
        .map(|index| workers[index].clone())
        .collect();
    Ok(work.task)
}

impl Review {
    pub(super) fn description(&self) -> String {
        let row = &self.schedule;
        let folder = crate::credentials::redacted(
            row.folder
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Shared project"),
            64,
        );
        if self.action == Confirm::Remove {
            return format!(
                "Remove “{}” from Scheduled on {}? Earlier reports will stay available.",
                row.title,
                here()
            );
        }
        let operation = if self.action == Confirm::Change {
            "Change"
        } else {
            "Schedule"
        };
        let cadence = match row.repeat {
            Repeat::Daily => "daily",
            Repeat::Weekdays => "every weekday",
            _ => "once",
        };
        let paused = if self.paused {
            " It will stay paused."
        } else {
            ""
        };
        format!(
            "{operation} “{}” {cadence} at {} ({}) starting {} with {} on {} in {folder}?{paused}",
            row.title,
            row.time,
            row.timezone,
            row.first_day,
            self.worker.name,
            here()
        )
    }
}

fn in_project(row: &ScheduledJob, scope: &Scope, _offer: &Offer) -> bool {
    let job = &row.schedule;
    if job.service.is_some() || job.meeting.is_some() {
        return false;
    }
    match &scope.actor {
        Actor::Desktop(_) => {
            job.folder == scope.folder
                || job
                    .folder
                    .canonicalize()
                    .is_ok_and(|folder| folder == scope.folder)
        }
        #[cfg(feature = "reach-setup")]
        Actor::Phone(_) => _offer
            .setup
            .managed
            .iter()
            .any(|target| target.id == row.id && target.version == row.version),
    }
}

impl Host {
    pub(super) fn plan_schedule(
        &self,
        scope: &Scope,
        offer: &Offer,
        intent: &Intent,
        selected: Option<&Worker>,
        now: i64,
    ) -> Result<Step> {
        let report = self.workspace.scheduled_jobs(now);
        let mut workers = choices(offer, !matches!(intent, Intent::Remove { .. }));
        let review = match intent {
            Intent::CheckTime => {
                anyhow::bail!("Choose a time such as tomorrow at 10 AM, or every weekday at 9 AM.")
            }
            Intent::New { instructions, when } => {
                let text = requested(instructions, &mut workers)?;
                if let Some(worker) = selected {
                    workers.retain(|current| current == worker);
                    ensure!(!workers.is_empty(), EXPIRED);
                }
                ensure!(!workers.is_empty(), NO_WORKER);
                if workers.len() > 1 {
                    return Ok(Step::Choose(workers));
                }
                let worker = workers.remove(0);
                let mut schedule = Schedule {
                    profile: worker.profile.clone(),
                    folder: scope.folder.clone(),
                    title: text.clone(),
                    instructions: text,
                    timezone: offer.setup.timezone.clone(),
                    first_day: String::new(),
                    time: String::new(),
                    repeat: Repeat::Once,
                    service: None,
                    meeting: None,
                };
                time::apply(&mut schedule, when, false, now)?;
                Review {
                    worker,
                    schedule,
                    target: None,
                    action: Confirm::Schedule,
                    paused: false,
                }
            }
            Intent::Move { title, .. } | Intent::Remove { title } => {
                let title = normalized(title);
                let mut rows = report.jobs.iter().filter(|row| {
                    row.next_at.is_some()
                        && in_project(row, scope, offer)
                        && (normalized(&row.schedule.title) == title
                            || normalized(&row.schedule.instructions) == title)
                });
                let row = rows.next().context(NO_MATCH)?;
                ensure!(rows.next().is_none(), NO_MATCH);
                ensure!(
                    !row.latest.as_ref().is_some_and(|run| run.state.active()),
                    "Wait for the current run to finish."
                );
                if matches!(scope.actor, Actor::Desktop(_)) && report.phone_jobs.contains(&row.id) {
                    anyhow::bail!(
                        "Review a phone schedule in Tasks before taking it over on this computer."
                    );
                }
                let mut schedule = row.schedule.clone();
                let worker = workers
                    .into_iter()
                    .find(|w| w.profile == schedule.profile)
                    .context(NO_WORKER)?;
                let action = if let Intent::Move { when, .. } = intent {
                    time::apply(&mut schedule, when, true, now)?;
                    Confirm::Change
                } else {
                    Confirm::Remove
                };
                Review {
                    worker,
                    schedule,
                    target: Some((row.id, row.version)),
                    action,
                    paused: !row.enabled,
                }
            }
        };
        if review.action != Confirm::Remove {
            ensure!(
                !report
                    .jobs
                    .iter()
                    .any(|row| review.target.is_none_or(|(id, _)| id != row.id)
                        && repeated(row, &review.schedule)),
                "This task is already scheduled on {}.",
                here()
            );
            #[cfg(feature = "reach-setup")]
            if matches!(scope.actor, Actor::Phone(_)) && review.target.is_none() {
                ensure!(
                    report
                        .jobs
                        .iter()
                        .filter(|job| crate::reach_setup::shared_schedule(job, &scope.folder))
                        .count()
                        < togle_session::schedules::JOB_LIMIT,
                    "There is no room for another shared schedule on {}.",
                    here()
                );
            }
        }
        Ok(Step::Review(Box::new(review)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn choices() -> Vec<Worker> {
        ["Quality · Claude Code", "Team · Codex", "Team QA · Codex"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| Worker {
                key: i.to_string(),
                name: name.into(),
                profile: format!("profile-{i}"),
            })
            .collect()
    }
    #[test]
    fn exact_profile_first_and_no_fallback_to_an_unrequested_host() {
        let mut all = choices();
        assert_eq!(
            requested("Ask my Team QA profile to check the queue", &mut all).unwrap(),
            "check the queue"
        );
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].profile, "profile-2");
        assert_eq!(
            requested("Have Codex check tests", &mut choices()).unwrap(),
            "check tests"
        );
        for other in [
            "Ask Unavailable to check tests",
            "Have Codex on another device to read files",
            "Use Team to",
        ] {
            assert!(requested(other, &mut choices()).is_err(), "{other}");
        }
        assert_eq!(
            requested("Use Claude Code to read tests", &mut choices()).unwrap(),
            "read tests"
        );
    }
}
