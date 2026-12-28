//! An agent of this computer that does not reach its tool: what is in the way,
//! and the dialog that leads into its setup and then looks again.
use super::{ServiceDestination, ServicePanel, changes::Order};
use eframe::egui::{self, Id};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::{
        accounts::account,
        route::{Issue, RepairAgent, Route, RouteAction, repair_agent},
    },
    theme::palette,
    view,
};
use togle_session::{Action, JobState, ScheduledJob};

/// How a host starts what it says when an agent has no access to its tool,
/// and when the tool leads to another account than before.
const NO_ACCESS: &str = "Check the MCP sign-in for this profile";
const CHANGED: &str = "The connected account changed";
/// How it starts when Togle can't identify a server for the tool in a Codex
/// profile.
const NO_SERVER: &str = "Togle couldn’t identify an MCP server for ";

/// The agent whose setup someone asked for. It stays while they are in that
/// setup, so that its dialog goes on with the new check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Repair {
    pub job: u64,
    pub opened: bool,
}

pub(super) enum Repairing {
    /// Nothing of this agent needs a setup, so its own dialog shows.
    Done,
    Open,
    Closed,
    Go(ServiceDestination),
}

impl ServicePanel {
    /// What keeps an agent from its tool, when its last check said that. A
    /// tool that brought something before has lost its sign-in since.
    pub(super) fn access(&self, job: &ScheduledJob) -> Option<Issue> {
        let run = job.latest.as_ref()?;
        let notice = run.notice.as_deref()?.trim();
        if run.state != JobState::Failed {
            return None;
        }
        if notice.starts_with(CHANGED) {
            return Some(Issue::Identity);
        }
        // Nothing shows that the tool was set up, so nothing expired.
        if notice.starts_with(NO_SERVER) {
            return Some(Issue::Missing);
        }
        if !notice.starts_with(NO_ACCESS) {
            return None;
        }
        let schedules = self.jobs.as_ref();
        let runs = schedules.and_then(|all| all.history.get(&job.id));
        let mut runs = runs.into_iter().flatten();
        let read =
            runs.any(|run| run.state == JobState::Finished) || self.inbox.report(job.id).is_some();
        Some(if read { Issue::Expired } else { Issue::Missing })
    }

    /// [`Self::access`] of the agent with this schedule.
    pub(crate) fn access_of(&self, job: u64) -> Option<Issue> {
        let mut jobs = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
        self.access(jobs.find(|row| row.id == job)?)
    }

    /// The dialog about the setup of the agent of `job`, while someone asked
    /// for it and the tool still needs it.
    pub(super) fn show_repair(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        job: &ScheduledJob,
        route: Route,
    ) -> Repairing {
        let Some(repair) = self.repair.filter(|repair| repair.job == job.id) else {
            return Repairing::Done;
        };
        match route.issue {
            Some(Issue::Missing | Issue::Expired) => {}
            // It goes on when this computer answers again.
            Some(Issue::Offline) => return Repairing::Done,
            _ => {
                self.repair = None;
                return Repairing::Done;
            }
        }
        let account = account(&job.schedule.title, job.schedule.service);
        // The setup opens at any time. Only the check waits for the last change.
        let free = !repair.opened || self.changes.waits(job.id).is_none();
        let free = free && !self.offline;
        let page = RepairAgent::new(route, account, free, repair.opened);
        let p = palette(&ctx.style().visuals);
        let (app, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let id = Id::new("agent-setup");
        let seen = view::dialog(ctx, id, narrow, repair_agent(p, &page, app));
        let mut next = Repairing::Open;
        for action in seen.actions {
            match action {
                RouteAction::Setup => {
                    self.repair = Some(Repair {
                        opened: true,
                        ..repair
                    });
                    next = Repairing::Go(ServiceDestination::Setup {
                        profile: job.schedule.profile.clone(),
                        folder: job.schedule.folder.clone(),
                    });
                }
                RouteAction::Check => {
                    self.repair = None;
                    let (id, version) = (job.id, job.version);
                    self.apply(
                        client,
                        Order::of(id, Action::RunScheduledJob { id, version }),
                    );
                }
                RouteAction::Close => {
                    self.repair = None;
                    next = Repairing::Closed;
                }
                _ => {}
            }
            ctx.request_repaint();
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{found::tests::panel, tests::report};
    use togle_session::JobRun;

    fn run(state: JobState, notice: &str) -> JobRun {
        JobRun {
            id: 9,
            at: 0,
            state,
            session: None,
            notice: Some(notice.to_owned()),
        }
    }

    #[test]
    fn a_check_without_access_says_whether_the_tool_worked_before() {
        let mut panel = panel();
        let job = panel.jobs.as_ref().unwrap().jobs[0].id;
        panel.inbox.reports.clear();
        let mut fail = |notice: &str| {
            let jobs = panel.jobs.as_mut().unwrap();
            jobs.jobs[0].latest = Some(run(JobState::Failed, notice));
            panel.access_of(job)
        };
        assert_eq!(fail(NO_ACCESS), Some(Issue::Missing));
        let changed = format!("{CHANGED}. Review the CLI profile and create a new connection.");
        assert_eq!(fail(&changed), Some(Issue::Identity));
        assert_eq!(fail("The service was temporarily unavailable"), None);

        let jobs = panel.jobs.as_mut().unwrap();
        jobs.jobs[0].latest = Some(run(JobState::Failed, NO_ACCESS));
        jobs.history.insert(job, vec![run(JobState::Failed, "")]);
        assert_eq!(panel.access_of(job), Some(Issue::Missing));
        let jobs = panel.jobs.as_mut().unwrap();
        let runs = jobs.history.get_mut(&job).unwrap();
        runs.push(run(JobState::Finished, ""));
        assert_eq!(panel.access_of(job), Some(Issue::Expired));

        // The report of an earlier check says the same.
        panel.jobs.as_mut().unwrap().history.clear();
        panel
            .inbox
            .reports
            .insert(job, report(job, 1, 0, "Invoice"));
        assert_eq!(panel.access_of(job), Some(Issue::Expired));

        let jobs = panel.jobs.as_mut().unwrap();
        jobs.jobs[0].latest = Some(run(JobState::Working, NO_ACCESS));
        assert_eq!(panel.access_of(job), None, "nobody knows during a check");

        // A server that Togle can't identify is no sign-in that expired.
        let jobs = panel.jobs.as_mut().unwrap();
        let none = format!("{NO_SERVER}mail in this profile’s Codex settings.");
        jobs.jobs[0].latest = Some(run(JobState::Failed, &none));
        assert_eq!(panel.access_of(job), Some(Issue::Missing));
    }

    #[test]
    fn the_account_names_what_its_agent_misses() {
        let mut panel = panel();
        panel.inbox.reports.clear();
        let jobs = panel.jobs.as_mut().unwrap();
        jobs.history.clear();
        jobs.jobs[0].latest = Some(run(JobState::Failed, NO_ACCESS));
        let readers = panel.own_readers().unwrap();
        assert_eq!(
            readers[0].standing,
            crate::services::Standing::Trouble("Tool setup required".into())
        );
    }
}
