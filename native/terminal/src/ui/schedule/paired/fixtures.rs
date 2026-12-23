use super::Report;
use togle_session::{checks::Worker, schedules::Setup};
pub(super) fn report(setup: &Setup) -> Report<'_> {
    Report {
        device: "desktop",
        name: "Computer",
        server: false,
        scheduled: &[],
        schedule_setup: Some(setup),
    }
}
pub(super) fn offer() -> Setup {
    Setup {
        managed: vec![],
        reserve: 10,
        grant: "a".repeat(32),
        folder: "Project".into(),
        timezone: "UTC".into(),
        day: "2040-04-09".into(),
        time: "16:00".into(),
        reading: false,
        can_refresh: false,
        workers: vec![Worker {
            key: "b".repeat(64),
            name: "Planning".into(),
            automatic: true,
            remaining: Some(82),
        }],
    }
}
