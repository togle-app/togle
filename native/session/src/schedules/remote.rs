//! A paired desktop uses the same task, schedule-control and creation
//! grants as a phone. A listing never contains the private instructions.
use super::{
    Change, Create, Details, JOB_LIMIT, Manage, ManagedReply, Management, Outcome, Runs, RunsQuery,
    Setup,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectSchedule {
    pub title: String,
    pub enabled: bool,
    pub next: Option<i64>,
    pub state: Option<String>,
    #[serde(default)]
    pub details: Option<Details>,
}

pub fn valid(rows: &[ProjectSchedule], offer: Option<&Setup>) -> bool {
    let mut ids = BTreeSet::new();
    rows.len() <= JOB_LIMIT
        && rows.iter().all(|job| {
            !job.title.trim().is_empty()
                && job.title.chars().count() <= 180
                && !job.title.chars().any(char::is_control)
                && job.next.is_none_or(|at| at >= 0)
                && job
                    .state
                    .as_ref()
                    .is_none_or(|s| s.len() <= 64 && !s.chars().any(char::is_control))
                && job
                    .details
                    .as_ref()
                    .is_none_or(|d| d.valid() && ids.insert(d.target.id))
        })
        && offer.is_none_or(|setup| {
            setup.valid()
                && setup.managed.iter().all(|target| {
                    rows.iter()
                        .any(|job| job.details.as_ref().is_some_and(|d| &d.target == target))
                })
        })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub scheduled: Vec<ProjectSchedule>,
    #[serde(default)]
    pub schedule_setup: Option<Setup>,
}
impl Report {
    pub fn valid(&self) -> bool {
        valid(&self.scheduled, self.schedule_setup.as_ref())
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    rename_all = "snake_case",
    tag = "action",
    content = "data",
    deny_unknown_fields
)]
pub enum Request {
    List,
    /// Request updated worker availability for an open scheduling review.
    Review {
        grant: String,
    },
    Create(Box<Create>),
    Change(Change),
    Manage(Box<Manage>),
    /// A part of the runs before the ones in the report.
    Earlier(RunsQuery),
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "result", content = "data")]
pub enum Response {
    Report(Option<Report>),
    Changed(Outcome),
    Managed(ManagedReply),
    /// None when this device may no longer read them.
    Earlier(Option<Runs>),
}
impl Request {
    /// It only reads, so another connection may send it again.
    pub fn reads(&self) -> bool {
        matches!(self, Self::List | Self::Earlier(_))
    }
    pub fn valid(&self) -> bool {
        match self {
            Self::List => true,
            Self::Review { grant } => super::creation::token(grant, 32),
            Self::Create(draft) => draft.validate().is_ok(),
            Self::Change(change) => change.target.valid(),
            Self::Earlier(query) => query.target.valid(),
            Self::Manage(req) => {
                req.job.target.valid()
                    && super::creation::token(&req.job.grant, 32)
                    && match &req.action {
                        Management::Save(task) => {
                            task.grant == req.job.grant && task.validate().is_ok()
                        }
                        _ => true,
                    }
            }
        }
    }
    /// Do not dispatch from an out-of-date form even if a transport
    /// connection to the same named device is still available.
    pub fn current(&self, rows: &[ProjectSchedule], setup: Option<&Setup>) -> bool {
        self.valid()
            && match self {
                Self::List => true,
                Self::Review { grant } => setup.is_some_and(|s| s.grant == *grant && s.can_refresh),
                Self::Create(draft) => setup.is_some_and(|offer| draft.check(offer).is_ok()),
                Self::Manage(cmd) => setup.is_some_and(|offer| cmd.check(offer).is_ok()),
                Self::Change(change) => change.current(rows),
                Self::Earlier(query) => rows.iter().any(|job| {
                    let details = job.details.as_ref();
                    details.is_some_and(|details| details.target == query.target)
                }),
            }
    }
    pub fn accepts(&self, response: &Response) -> bool {
        match (self, response) {
            (Self::List | Self::Review { .. }, Response::Report(report)) => {
                report.as_ref().is_none_or(Report::valid)
            }
            (Self::Create(_), Response::Changed(outcome)) => *outcome != Outcome::Started,
            (Self::Change(change), Response::Changed(outcome)) => match outcome {
                Outcome::Saved => change.action != super::Action::Run,
                Outcome::Started => change.action == super::Action::Run,
                _ => true,
            },
            (Self::Manage(req), Response::Managed(ManagedReply::Draft(task))) => {
                matches!(req.action, Management::Inspect)
                    && task.grant == req.job.grant
                    && task.validate().is_ok()
            }
            (Self::Manage(req), Response::Managed(ManagedReply::Done(outcome))) => {
                *outcome != Outcome::Started
                    && (!matches!(req.action, Management::Inspect) || *outcome != Outcome::Saved)
            }
            (Self::Earlier(_), Response::Earlier(runs)) => runs.as_ref().is_none_or(Runs::valid),
            _ => false,
        }
    }
}

impl Change {
    pub fn current(&self, rows: &[ProjectSchedule]) -> bool {
        rows.iter().any(|job| {
            job.details.as_ref().is_some_and(|details| {
                details.target == self.target
                    && details
                        .availability(job.enabled, job.next)
                        .allows(self.action)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        JobState,
        schedules::{Action, RunSummary, ScheduleRef},
    };

    #[test]
    fn earlier_runs_are_only_read_and_need_an_answer_of_their_own() {
        let request = Request::Earlier(RunsQuery {
            target: ScheduleRef {
                id: 1,
                version: 1,
                grant: "f".repeat(32),
            },
            before: Some(9),
        });
        assert!(request.valid() && request.reads() && !request.current(&[], None));
        let part = |at| {
            Response::Earlier(Some(Runs {
                runs: vec![RunSummary {
                    at,
                    state: JobState::Finished,
                }],
                next: None,
            }))
        };
        assert!(request.accepts(&part(4)) && request.accepts(&Response::Earlier(None)));
        assert!(!request.accepts(&part(-4)));
        assert!(!request.accepts(&Response::Changed(Outcome::Saved)));
        assert!(!Request::List.accepts(&part(4)));
    }

    #[test]
    fn a_reply_cannot_report_a_launch_for_a_pause_or_inspection() {
        let change = Request::Change(Change {
            action: Action::Pause,
            target: ScheduleRef {
                id: 1,
                version: 1,
                grant: "f".repeat(32),
            },
        });
        assert!(change.valid());
        assert!(!change.accepts(&Response::Changed(Outcome::Started)));
        assert!(!Request::List.accepts(&Response::Changed(Outcome::Saved)));
        assert!(
            !Request::Review {
                grant: "old".into()
            }
            .valid()
        );
        let review = Request::Review {
            grant: "1".repeat(32),
        };
        assert!(review.valid() && review.accepts(&Response::Report(None)));
        assert!(!review.accepts(&Response::Changed(Outcome::Saved)));
        assert!(change.accepts(&Response::Changed(Outcome::Saved)));
        assert!(!Request::List.accepts(&Response::Report(Some(Report {
            scheduled: vec![ProjectSchedule {
                title: "test\n".into(),
                enabled: true,
                next: None,
                state: None,
                details: None
            }],
            schedule_setup: None
        }))));
    }
}
