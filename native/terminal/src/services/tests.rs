use super::*;
use std::path::PathBuf;
use togle_session::{Repeat, Schedule};

pub(super) fn source(id: u64, service: Service) -> ScheduledJob {
    ScheduledJob {
        id,
        version: 1,
        schedule: Schedule {
            title: service.label().into(),
            instructions: String::new(),
            profile: "fixture".into(),
            folder: PathBuf::from("fixture"),
            first_day: "2026-12-21".into(),
            time: "09:00".into(),
            timezone: "UTC".into(),
            repeat: Repeat::Weekdays,
            service: Some(service),
            meeting: None,
        },
        enabled: true,
        enable_on_success: false,
        next_at: None,
        latest: None,
    }
}

pub(super) fn report(job: u64, run: u64, at: i64, title: &str) -> CachedReport {
    CachedReport {
        stale: false,
        run: Some((run, JobState::Finished)),
        published_run: Some(run),
        fetched: Instant::now(),
        report: Some(ServiceReport {
            job,
            updated_at: at,
            published_run: Some(run),
            rows: ServiceRows::Inbox {
                items: vec![InboxItem {
                    title: title.into(),
                    next: "Review the result.".into(),
                    ..InboxItem::default()
                }],
            },
        }),
    }
}

#[test]
fn only_messages_belong_to_the_inbox() {
    assert!(!inbox_source(&source(5, Service::Calendar)));
    assert!(inbox_source(&source(6, Service::Github)));
}

pub(super) fn known(jobs: Vec<ScheduledJob>) -> ScheduledJobs {
    serde_json::from_value(serde_json::json!({
        "jobs": jobs, "today": "2026-12-21", "timezone": "UTC",
        "calendar_disconnect": true, "schedule_removal": true, "agent_removal": true,
        "limits": true
    }))
    .unwrap()
}
