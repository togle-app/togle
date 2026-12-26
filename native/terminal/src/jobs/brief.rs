//! What the schedules of this computer mean for pages outside of Tasks.
use super::{JobPanel, ScheduledJob};
use togle_native_terminal::pages::computers::{reached, routine};
use togle_session::Service;

/// An account that an agent here reads on its own.
#[derive(Debug, PartialEq)]
pub(crate) struct Reached {
    pub service: Service,
    /// "Work Email"
    pub words: String,
}

/// Work that starts here by the clock.
#[derive(Debug, PartialEq)]
pub(crate) struct Routine {
    pub job: u64,
    pub title: String,
    /// "Weekdays · 8:30 AM"
    pub words: String,
}

impl JobPanel {
    fn running(&self) -> impl Iterator<Item = &ScheduledJob> {
        let jobs = self.report.iter().flat_map(|report| &report.jobs);
        jobs.filter(|job| job.enabled)
    }

    pub(crate) fn reached(&self) -> Vec<Reached> {
        let agents = self.running().filter_map(|job| {
            let service = job.schedule.service?;
            Some(Reached {
                service,
                words: reached(service, &job.schedule.title),
            })
        });
        agents.collect()
    }

    pub(crate) fn routines(&self) -> Vec<Routine> {
        let jobs = self.running().filter(|job| job.schedule.service.is_none());
        jobs.map(|job| Routine {
            job: job.id,
            title: job.schedule.title.clone(),
            words: routine(job.schedule.repeat, &job.schedule.time),
        })
        .collect()
    }
}
