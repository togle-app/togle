//! Removing a schedule or a background agent. Tasks, Inbox and Calendar ask
//! the same question and send the same request.
use eframe::egui;
use togle_native_terminal::ui::{
    Answer, Answers, Density, dialog,
    page::{ButtonStyle, Words},
};
use togle_session::{Action, CalendarConnectionRef, ScheduledJob, ScheduledJobs, Service};

pub(crate) const CHANGED: &str = "It changed in the meantime. Check it before you remove it.";

/// The request that removes the job. None when this host has no way to.
pub(crate) fn request(report: &ScheduledJobs, job: &ScheduledJob) -> Option<Action> {
    if job.schedule.meeting.is_some() {
        return None;
    }
    let (id, version) = (job.id, job.version);
    let supported = match job.schedule.service {
        None => report.schedule_removal,
        Some(Service::Calendar) => {
            // Its meetings let go of it first.
            return report
                .calendar_disconnect
                .then(|| Action::DisconnectCalendar {
                    connection: CalendarConnectionRef {
                        job: id,
                        version,
                        profile: job.schedule.profile.clone(),
                        folder: job.schedule.folder.clone(),
                    },
                });
        }
        Some(_) => report.agent_removal,
    };
    supported.then_some(Action::RemoveScheduledJob { id, version })
}

/// Whether it has a run now. The host keeps it until that one ends.
pub(crate) fn busy(job: &ScheduledJob) -> bool {
    job.latest.as_ref().is_some_and(|run| run.state.active())
}

pub(crate) fn label(job: &ScheduledJob) -> &'static str {
    if job.schedule.service.is_some() {
        "Remove agent"
    } else {
        "Remove schedule"
    }
}

/// The job that someone wants to remove, in the version that they saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Question {
    job: u64,
    version: u64,
}

pub(crate) enum Asked {
    /// Nobody answered yet.
    Open,
    Kept,
    /// The job changed while the question was open.
    Changed,
    Remove(Box<Action>),
}

impl Question {
    pub fn new(job: &ScheduledJob) -> Self {
        Self {
            job: job.id,
            version: job.version,
        }
    }

    pub fn job(self) -> u64 {
        self.job
    }

    fn find(self, report: &ScheduledJobs) -> Option<(&ScheduledJob, Action)> {
        let mut jobs = report.jobs.iter();
        let job = jobs.find(|job| job.id == self.job && job.version == self.version)?;
        let action = request(report, job).filter(|_| !busy(job))?;
        Some((job, action))
    }

    /// `online` is false while the host does not answer.
    pub fn show(self, ctx: &egui::Context, report: &ScheduledJobs, online: bool) -> Asked {
        let Some((job, action)) = self.find(report) else {
            // Someone else removed it first, so there is nothing to ask.
            let stays = report.jobs.iter().any(|job| job.id == self.job);
            return if stays { Asked::Changed } else { Asked::Kept };
        };
        let density = Density::Desktop;
        let id = egui::Id::new(("remove-job", self.job, self.version));
        let shown = dialog(ctx, id, density, |ui| {
            let (title, text) = match job.schedule.service {
                None => (
                    "Remove this schedule?",
                    "Future runs will stop. Previous results stay in Recent runs.",
                ),
                Some(Service::Calendar) => (
                    "Remove this agent?",
                    "It stops reading the calendar, and its events leave Togle. Saved meetings and notes stay on this computer.",
                ),
                Some(_) => (
                    "Remove this agent?",
                    "It stops checking. Its updates and chat leave the Inbox. Tasks made from them stay.",
                ),
            };
            Words::Title.show(ui, density, title);
            Words::Body.show(ui, density, &job.schedule.title);
            Words::Note.show(ui, density, text);
            Answers::new(label(job), ButtonStyle::Danger)
                .enabled(online)
                .show(ui, density)
        });
        if shown.should_close() {
            return Asked::Kept;
        }
        match shown.inner {
            Some(Answer::Confirm) => Asked::Remove(Box::new(action)),
            Some(_) => Asked::Kept,
            None => Asked::Open,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use togle_session::JobState;

    fn job(id: u64, service: Option<Service>) -> ScheduledJob {
        serde_json::from_value(json!({
            "id": id, "version": 4, "enabled": true, "next_at": 60, "latest": null,
            "schedule": {
                "title": "Made up", "instructions": "Look at it", "profile": "codex:one",
                "folder": "project", "first_day": "2026-12-21", "time": "09:30",
                "timezone": "UTC", "repeat": "daily", "service": service
            }
        }))
        .unwrap()
    }

    fn report(jobs: Vec<ScheduledJob>) -> ScheduledJobs {
        ScheduledJobs {
            jobs,
            calendar_disconnect: true,
            schedule_removal: true,
            agent_removal: true,
            past_jobs: Default::default(),
            phone_jobs: Vec::new(),
            today: "2026-12-21".into(),
            timezone: "UTC".into(),
            history: Default::default(),
        }
    }

    #[test]
    fn each_kind_of_job_has_its_own_request() {
        let mut jobs = report(Vec::new());
        assert!(matches!(
            request(&jobs, &job(1, None)),
            Some(Action::RemoveScheduledJob { id: 1, version: 4 })
        ));
        for service in Service::INBOX {
            assert!(matches!(
                request(&jobs, &job(2, Some(service))),
                Some(Action::RemoveScheduledJob { id: 2, version: 4 })
            ));
        }
        let calendar = job(3, Some(Service::Calendar));
        let Some(Action::DisconnectCalendar { connection }) = request(&jobs, &calendar) else {
            panic!("a calendar leaves its meetings first");
        };
        assert_eq!((connection.job, connection.version), (3, 4));
        assert_eq!(connection.profile, "codex:one");
        // An older host refuses an agent, so nothing offers it there.
        jobs.agent_removal = false;
        assert!(request(&jobs, &job(2, Some(Service::Email))).is_none());
        assert!(request(&jobs, &job(1, None)).is_some());
        let mut meeting = job(4, None);
        meeting.schedule.meeting = Some(8);
        assert!(request(&jobs, &meeting).is_none());
    }

    #[test]
    fn a_question_never_removes_a_job_that_changed_or_runs() {
        let asked = Question::new(&job(2, Some(Service::Email)));
        let mut jobs = report(vec![job(2, Some(Service::Email))]);
        assert!(asked.find(&jobs).is_some());
        jobs.jobs[0].latest = Some(togle_session::JobRun {
            id: 1,
            at: 0,
            state: JobState::Working,
            session: None,
            notice: None,
        });
        assert!(asked.find(&jobs).is_none());
        jobs.jobs[0].latest = None;
        jobs.jobs[0].version += 1;
        assert!(asked.find(&jobs).is_none());
        jobs.jobs.clear();
        assert!(asked.find(&jobs).is_none());
    }
}
