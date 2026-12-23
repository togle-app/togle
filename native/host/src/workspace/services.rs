use super::{Records, Workspace};
use crate::services::{Check, Checked, inbox_signature};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;
use togle_session::{
    AgentProfile, CalendarConnectionRef, InboxUpdateRef, JobRun, JobState, Repeat, Schedule,
    ScheduledJob, Service, ServiceReport, ServiceRows,
};

const MAX_HANDLED_PER_CONNECTION: usize = 250;
pub(crate) const SERVICE_INSTRUCTIONS: &str = "Review unresolved requests and upcoming deadlines.";
pub(crate) fn service_time(service: Service) -> (&'static str, Repeat) {
    if service == Service::Calendar {
        ("00:00", Repeat::Every30Minutes)
    } else {
        ("09:00", Repeat::Weekdays)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct InboxMark {
    thread: String,
    signature: String,
}

/// Drops everything that a removed background agent kept: who set it up, its
/// account, reports, runs and chat. Tasks made from its updates stay.
pub(super) fn forget_agent(records: &mut Records, id: u64) {
    records.phone_jobs.remove(&id);
    records.reports.remove(&id);
    records.bindings.remove(&id);
    records.job_history.remove(&id);
    records.inbox_marks.remove(&id);
    records.inbox.remove(id);
}

impl Workspace {
    pub fn connect_service(
        &mut self,
        profile: AgentProfile,
        service: Service,
        folder: PathBuf,
        recurring: bool,
        at: i64,
    ) -> Result<ScheduledJob> {
        self.connect_for(profile, service, folder, recurring, at, None)
    }

    pub(crate) fn connect_for(
        &mut self,
        profile: AgentProfile,
        service: Service,
        folder: PathBuf,
        recurring: bool,
        at: i64,
        owner: Option<super::PhoneJob>,
    ) -> Result<ScheduledJob> {
        let folder = std::fs::canonicalize(folder).context("Choose an existing project folder")?;
        let key = profile.schedule_key();
        ensure!(
            !recurring || AgentProfile::supports_recurring_checks(&key),
            "Automatic checks need a Codex profile with verified allowance. Choose a one-time check for this profile."
        );
        if let Some(peer) = &owner {
            ensure!(
                peer.profile == key
                    && !peer.device.is_empty()
                    && peer.binding.len() == 64
                    && peer.binding.bytes().all(|b| b.is_ascii_hexdigit())
                    && profile.provider == togle_session::Provider::Codex,
                "Invalid shared service setup"
            );
        }
        ensure!(
            !self
                .records
                .jobs
                .iter()
                .any(|job| job.schedule.service == Some(service)
                    && self.display_job(job).schedule.profile == key
                    && (job.schedule.folder == folder
                        || std::fs::canonicalize(&job.schedule.folder)
                            .is_ok_and(|previous| previous == folder))),
            "This service is already connected to that profile in this project"
        );
        let date = self.scheduled_jobs(at);
        let (time, repeat) = service_time(service);
        self.save_job_internal(
            None,
            None,
            Schedule {
                title: format!("{} · {}", service.label(), profile.label()),
                instructions: SERVICE_INSTRUCTIONS.into(),
                profile: key,
                folder,
                first_day: date.today,
                time: time.into(),
                timezone: date.timezone,
                repeat,
                service: Some(service),
                meeting: None,
            },
            at,
            recurring,
            owner,
        )
    }

    #[cfg(feature = "geni-api")]
    pub(crate) fn connected_service(&self, id: u64) -> bool {
        self.records.bindings.contains_key(&id) && self.records.reports.contains_key(&id)
    }

    #[cfg(feature = "geni-api")]
    pub(crate) fn review_service_retry(
        &mut self,
        id: u64,
        version: u64,
        recurring: bool,
        renewal: Option<super::PhoneJob>,
    ) -> Result<u64> {
        let mut records = self.records.clone();
        let job = records
            .jobs
            .iter_mut()
            .find(|job| {
                job.id == id
                    && job.version == version
                    && job.schedule.service.is_some()
                    && job.schedule.meeting.is_none()
                    && !job.enabled
                    && job.latest.as_ref().is_none_or(|run| !run.state.active())
            })
            .context("This connection changed. Review it again.")?;
        if let Some(new) = renewal {
            let owner = records
                .phone_jobs
                .get_mut(&id)
                .context("The original device must review this connection.")?;
            ensure!(
                job.schedule.profile == super::phone_jobs::PHONE_PROFILE
                    && !job.enable_on_success
                    && !new.device.is_empty()
                    && owner.device == new.device
                    && owner.profile == new.profile
                    && new.binding.len() == 64
                    && new.binding.bytes().all(|b| b.is_ascii_hexdigit()),
                "This connection belongs to a different device or profile."
            );
            // Keep the verified service identity and last good report. Any
            // different tenant fails the normal initial check.
            *owner = new;
        }
        job.enable_on_success = recurring;
        job.version += 1;
        let updated = job.version;
        self.replace(records)?;
        Ok(updated)
    }

    pub fn disconnect_calendar(
        &mut self,
        connection: CalendarConnectionRef,
        meeting_active: impl Fn(u64) -> bool,
    ) -> Result<()> {
        let id = connection.job;
        let position = self
            .records
            .jobs
            .iter()
            .position(|job| {
                job.id == id
                    && job.version == connection.version
                    && job.schedule.service == Some(Service::Calendar)
                    && job.schedule.meeting.is_none()
                    && self.display_job(job).schedule.profile == connection.profile
                    && job.schedule.folder == connection.folder
            })
            .context("This calendar connection changed. Open Calendars and try again.")?;
        let job = &self.records.jobs[position];
        ensure!(
            !job.latest.as_ref().is_some_and(|run| run.state.active()),
            "Wait for the current calendar check to finish"
        );

        let mut records = self.records.clone();
        for meeting in records
            .meetings
            .iter_mut()
            .filter(|meeting| meeting.calendar.as_ref().is_some_and(|link| link.job == id))
        {
            ensure!(
                !meeting_active(meeting.id),
                "Finish the current meeting activity before disconnecting its calendar"
            );
            meeting.calendar = None;
            meeting.share_preparation = false;
            meeting.share_chat = false;
            meeting.device_preparation = false;
            records.preparation_reviews.remove(&meeting.id);
            meeting.device_captions = false;
            meeting.version = meeting
                .version
                .checked_add(1)
                .context("Meeting version overflow")?;
        }
        records.jobs.remove(position);
        forget_agent(&mut records, id);
        self.replace(records)
    }

    #[cfg(feature = "reach-setup")]
    pub(crate) fn service_snapshots(
        &self,
    ) -> impl Iterator<Item = (&ScheduledJob, &ServiceReport)> {
        self.records.jobs.iter().filter_map(|job| {
            self.records
                .reports
                .get(&job.id)
                .map(|report| (job, report))
        })
    }

    pub fn service_report(&self, job: u64) -> Vec<ServiceReport> {
        self.records
            .reports
            .get(&job)
            .cloned()
            .into_iter()
            .collect()
    }

    pub fn inbox_unread(&self) -> usize {
        self.records
            .reports
            .values()
            .map(|report| match &report.rows {
                ServiceRows::Inbox { items } => items.iter().filter(|item| !item.handled).count(),
                ServiceRows::Calendar { .. } => 0,
            })
            .sum()
    }

    pub fn set_inbox_handled(
        &mut self,
        update: InboxUpdateRef,
        handled: bool,
    ) -> Result<ServiceReport> {
        const CHANGED: &str = "The Inbox update changed. Open it again.";
        let mut records = self.records.clone();
        let report = records
            .reports
            .get_mut(&update.job)
            .filter(|report| {
                report.updated_at == update.checked_at
                    && report.published_run == update.published_run
            })
            .context(CHANGED)?;
        let ServiceRows::Inbox { items } = &mut report.rows else {
            anyhow::bail!(CHANGED);
        };
        let item = items.get_mut(update.index).context(CHANGED)?;
        if item.handled == handled {
            return Ok(report.clone());
        }
        ensure!(item.state_version == update.version, CHANGED);
        item.state_version = item.state_version.checked_add(1).context(CHANGED)?;
        item.handled = handled;
        if let Some(thread) = &item.thread {
            let marks = records.inbox_marks.entry(update.job).or_default();
            marks.retain(|mark| &mark.thread != thread);
            if handled {
                marks.push(InboxMark {
                    thread: thread.clone(),
                    signature: inbox_signature(item)?,
                });
                if marks.len() > MAX_HANDLED_PER_CONNECTION {
                    marks.drain(..marks.len() - MAX_HANDLED_PER_CONNECTION);
                }
            }
        }
        let updated = report.clone();
        self.replace(records)?;
        Ok(updated)
    }

    pub fn fail_service_check(&mut self, job: u64, run: JobRun, retryable: bool) -> Result<()> {
        let mut records = self.records.clone();
        let schedule = records
            .jobs
            .iter_mut()
            .find(|record| record.id == job)
            .context("This service connection is no longer available")?;
        let previous = schedule
            .latest
            .as_mut()
            .filter(|current| current.id == run.id && current.state.active())
            .context("The service check is no longer active")?;
        *previous = run;
        schedule.enable_on_success = false;
        if !retryable {
            schedule.enabled = false;
            schedule.version += 1;
        }
        self.replace(records)
    }

    pub fn publish_service_check(
        &mut self,
        job: u64,
        mut run: JobRun,
        request: &Check,
        report: Checked,
        at: i64,
    ) -> Result<()> {
        let mut records = self.records.clone();
        let schedule = records
            .jobs
            .iter_mut()
            .find(|record| record.id == job)
            .context("This service connection is no longer available")?;
        let previous_run = schedule
            .latest
            .as_mut()
            .filter(|latest| latest.id == run.id && latest.state.active())
            .context("The service check is no longer active")?;
        if report.binding.is_none()
            && records.bindings.contains_key(&job)
            && matches!(&report.rows, ServiceRows::Inbox { .. })
        {
            run.state = JobState::Failed;
            run.notice = Some(
                "The service account could not be verified. Check the selected profile.".into(),
            );
            *previous_run = run;
            schedule.enabled = false;
            schedule.enable_on_success = false;
            schedule.version += 1;
            return self.replace(records);
        }
        if let Some(binding) = report.binding {
            if records
                .bindings
                .get(&job)
                .is_some_and(|previous| previous != &binding)
            {
                run.state = JobState::Failed;
                run.notice = Some("The connected account changed. Review the CLI profile and create a new connection.".into());
                *previous_run = run;
                schedule.enabled = false;
                schedule.enable_on_success = false;
                schedule.version += 1;
                return self.replace(records);
            }
            records.bindings.insert(job, binding);
        }
        let mut rows = report.rows;
        if let ServiceRows::Inbox { items } = &mut rows
            && let Some(marks) = records.inbox_marks.get_mut(&job)
        {
            for item in items {
                let Some(thread) = item.thread.as_ref() else {
                    continue;
                };
                if let Some(index) = marks.iter().position(|mark| &mark.thread == thread) {
                    if marks[index].signature == inbox_signature(item)? {
                        item.handled = true;
                    } else {
                        marks.remove(index);
                    }
                }
            }
        }
        if let ServiceRows::Calendar { events, complete } = &mut rows
            && let Some(ServiceReport {
                rows:
                    ServiceRows::Calendar {
                        events: previous, ..
                    },
                ..
            }) = records.reports.get(&job)
        {
            let (from, to) = request.range();
            let known: BTreeSet<_> = events.iter().map(|event| event.remote.as_str()).collect();
            let mut keep: Vec<_> = previous
                .iter()
                .filter(|event| {
                    !known.contains(event.remote.as_str())
                        && (!*complete || event.start >= to || event.end <= from)
                })
                .cloned()
                .collect();
            events.append(&mut keep);
            events.sort_by_key(|event| event.start);
        }
        records.reports.insert(
            job,
            ServiceReport {
                job,
                updated_at: at,
                published_run: Some(run.id),
                rows,
            },
        );
        if std::mem::take(&mut schedule.enable_on_success) {
            if records.bindings.contains_key(&job) {
                schedule.next_at = super::scheduling::next(&schedule.schedule, at)?;
                schedule.enabled = schedule.next_at.is_some();
            } else {
                run.notice =
                    Some("Checked once. Recurring checks need a verified service account.".into());
            }
            schedule.version += 1;
        }
        *previous_run = run;
        super::inbox::Journal::publish(&mut records, job)?;
        self.replace(records)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::InboxItem;

    fn item(thread: Option<&str>, next: &str) -> InboxItem {
        InboxItem {
            title: "Review the report".into(),
            sender: None,
            due: None,
            urgent: false,
            next: next.into(),
            draft: None,
            thread: thread.map(str::to_owned),
            handled: false,
            state_version: 0,
        }
    }

    fn update(workspace: &Workspace, job: u64, index: usize) -> (InboxUpdateRef, bool) {
        let report = &workspace.service_report(job)[0];
        let ServiceRows::Inbox { items } = &report.rows else {
            panic!("expected Inbox")
        };
        let item = &items[index];
        (
            InboxUpdateRef {
                job,
                checked_at: report.updated_at,
                published_run: report.published_run,
                index,
                version: item.state_version,
            },
            item.handled,
        )
    }

    #[test]
    fn calendar_disconnect_is_scoped_preserves_meetings_and_stops_checks() -> Result<()> {
        use togle_session::{CalendarEvent, GeniChatMessage, MeetingCalendar, MeetingRecap};

        let dir = tempfile::tempdir()?;
        let mut workspace = Workspace::open(dir.path())?;
        let at = 1_797_811_200;
        let profile = |name: &str| AgentProfile {
            provider: togle_session::Provider::Codex,
            id: name.into(),
            name: name.into(),
        };
        let calendar = workspace.connect_service(
            profile("work"),
            Service::Calendar,
            dir.path().into(),
            true,
            at,
        )?;
        let inbox = workspace.connect_service(
            profile("work"),
            Service::Email,
            dir.path().into(),
            false,
            at,
        )?;
        let personal = workspace.connect_service(
            profile("personal"),
            Service::Calendar,
            dir.path().into(),
            false,
            at,
        )?;
        let (_, mut run) = workspace.claim(calendar.id, calendar.version, at, false, None)?;
        let target = |workspace: &Workspace, id| {
            let job = workspace
                .scheduled_jobs(at)
                .jobs
                .into_iter()
                .find(|job| job.id == id)
                .unwrap();
            CalendarConnectionRef {
                job: job.id,
                version: job.version,
                profile: job.schedule.profile,
                folder: job.schedule.folder,
            }
        };
        let connection = target(&workspace, calendar.id);
        assert!(
            workspace
                .disconnect_calendar(connection.clone(), |_| false)
                .is_err()
        );
        assert!(
            workspace
                .disconnect_calendar(target(&workspace, inbox.id), |_| false)
                .is_err()
        );
        assert!(
            workspace
                .disconnect_calendar(
                    CalendarConnectionRef {
                        version: connection.version - 1,
                        ..connection.clone()
                    },
                    |_| false
                )
                .is_err()
        );
        assert!(
            workspace
                .disconnect_calendar(
                    CalendarConnectionRef {
                        profile: "personal".into(),
                        ..connection.clone()
                    },
                    |_| false
                )
                .is_err()
        );
        assert!(
            workspace
                .disconnect_calendar(
                    CalendarConnectionRef {
                        folder: dir.path().join("another-project"),
                        ..connection.clone()
                    },
                    |_| false
                )
                .is_err()
        );

        run.state = JobState::Finished;
        let check = Check::new(Service::Calendar, calendar.id, at)?;
        workspace.publish_service_check(
            calendar.id,
            run,
            &check,
            Checked {
                rows: ServiceRows::Calendar {
                    events: vec![CalendarEvent {
                        remote: "remote-event".into(),
                        title: "Design review".into(),
                        start: at + 3600,
                        end: at + 5400,
                    }],
                    complete: true,
                },
                binding: Some("work-calendar-binding".into()),
            },
            at,
        )?;
        let saved = workspace.save_meeting(
            None,
            None,
            String::new(),
            None,
            Some(MeetingCalendar {
                job: calendar.id,
                event: "remote-event".into(),
            }),
        )?;
        let mut records = workspace.records.clone();
        let record = records
            .meetings
            .iter_mut()
            .find(|meeting| meeting.id == saved.id)
            .unwrap();
        record.preparation = Some("Private preparation".into());
        record.preparation_current = true;
        record.share_preparation = true;
        record.device_preparation = true;
        record.recap = Some(MeetingRecap {
            text: "Private notes".into(),
            at,
            follow_ups: Vec::new(),
        });
        record.geni_history.push(GeniChatMessage {
            user: true,
            text: "Private discussion".into(),
        });
        let mut expected = record.clone();
        expected.version += 1;
        expected.calendar = None;
        expected.share_preparation = false;
        expected.device_preparation = false;
        workspace.replace(records)?;

        let connection = target(&workspace, calendar.id);
        let stored = std::fs::read(&workspace.path)?;
        assert!(
            workspace
                .disconnect_calendar(connection.clone(), |id| id == saved.id)
                .is_err()
        );
        assert_eq!(stored, std::fs::read(&workspace.path)?);
        assert!(workspace.scheduled_jobs(at).calendar_disconnect);
        workspace.disconnect_calendar(connection.clone(), |_| false)?;
        assert!(
            workspace
                .disconnect_calendar(connection, |_| false)
                .is_err()
        );

        let mut workspace = Workspace::open(dir.path())?;
        assert!(workspace.service_report(calendar.id).is_empty());
        assert!(!workspace.records.bindings.contains_key(&calendar.id));
        let jobs = workspace.scheduled_jobs(at + 86400);
        assert_eq!(
            jobs.jobs.iter().map(|job| job.id).collect::<Vec<_>>(),
            [inbox.id, personal.id]
        );
        assert_eq!(
            serde_json::to_value(workspace.meeting(saved.id)?)?,
            serde_json::to_value(expected)?
        );
        let replacement = workspace.connect_service(
            profile("work"),
            Service::Calendar,
            dir.path().into(),
            false,
            at,
        )?;
        assert!(replacement.id > personal.id);
        Ok(())
    }

    #[test]
    fn a_verified_empty_inbox_can_recur_but_an_unknown_one_cannot_erase_a_report() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut workspace = Workspace::open(dir.path())?;
        let at = 1_797_811_200;
        let job = workspace
            .connect_service(
                AgentProfile {
                    provider: togle_session::Provider::Codex,
                    id: "work".into(),
                    name: "Work".into(),
                },
                Service::Email,
                dir.path().into(),
                true,
                at,
            )?
            .id;
        let current = |ws: &Workspace| {
            ws.scheduled_jobs(at)
                .jobs
                .into_iter()
                .find(|j| j.id == job)
                .unwrap()
        };
        let publish = |ws: &mut Workspace, items, binding| {
            let (_, mut run) = ws.claim(job, current(ws).version, at, false, None)?;
            run.state = JobState::Finished;
            let check = Check::new(Service::Email, job, at)?;
            ws.publish_service_check(
                job,
                run,
                &check,
                Checked {
                    rows: ServiceRows::Inbox { items },
                    binding,
                },
                at,
            )
        };
        publish(&mut workspace, vec![], Some("fixture".into()))?;
        assert!(current(&workspace).enabled);
        publish(
            &mut workspace,
            vec![item(Some("one"), "Choose a date")],
            Some("fixture".into()),
        )?;
        assert_eq!(workspace.inbox_unread(), 1);
        publish(&mut workspace, vec![], None)?;
        let expired = current(&workspace);
        assert!(!expired.enabled);
        assert_eq!(expired.latest.unwrap().state, JobState::Failed);
        assert_eq!(workspace.inbox_unread(), 1);
        Ok(())
    }

    #[test]
    fn inbox_handling_survives_restarts_and_reordering_without_leaking_to_new_updates() -> Result<()>
    {
        let dir = tempfile::tempdir()?;
        let mut workspace = Workspace::open(dir.path())?;
        let at = 1_797_811_200;
        let mut schedule = Schedule {
            title: "Office email".into(),
            instructions: "Review the inbox".into(),
            profile: "work-profile".into(),
            folder: dir.path().into(),
            first_day: "2026-12-21".into(),
            time: "09:00".into(),
            timezone: "UTC".into(),
            repeat: Repeat::Daily,
            service: Some(Service::Email),
            meeting: None,
        };
        let job = workspace.save_job(None, None, schedule.clone(), at)?.id;
        let job_version = |workspace: &Workspace| {
            workspace
                .scheduled_jobs(at)
                .jobs
                .into_iter()
                .find(|entry| entry.id == job)
                .unwrap()
                .version
        };
        let publish = |workspace: &mut Workspace, items: Vec<InboxItem>| {
            let (_, mut run) = workspace.claim(job, job_version(workspace), at, false, None)?;
            run.state = JobState::Finished;
            let check = Check::new(Service::Email, job, at)?;
            workspace.publish_service_check(
                job,
                run,
                &check,
                Checked {
                    rows: ServiceRows::Inbox { items },
                    binding: Some("fixture-tenant".into()),
                },
                at,
            )
        };

        let known = item(Some("opaque-thread"), "Check the date");
        let unknown = item(None, "Check the date");
        publish(&mut workspace, vec![known.clone(), unknown.clone()])?;
        let (first, _) = update(&workspace, job, 0);
        workspace.set_inbox_handled(first, true)?;
        assert!(workspace.set_inbox_handled(first, false).is_err());
        workspace.set_inbox_handled(update(&workspace, job, 1).0, true)?;
        assert_eq!(workspace.inbox_unread(), 0);

        let mut workspace = Workspace::open(dir.path())?;
        assert_eq!(workspace.inbox_unread(), 0);
        publish(&mut workspace, vec![unknown.clone()])?;
        publish(&mut workspace, vec![unknown, known.clone()])?;
        assert!(workspace.set_inbox_handled(first, true).is_err());
        assert_eq!(workspace.inbox_unread(), 1);
        assert!(update(&workspace, job, 1).1);

        publish(
            &mut workspace,
            vec![item(Some("opaque-thread"), "Confirm the new date")],
        )?;
        assert!(!update(&workspace, job, 0).1);
        publish(&mut workspace, vec![known.clone()])?;
        assert!(!update(&workspace, job, 0).1);
        workspace.set_inbox_handled(update(&workspace, job, 0).0, true)?;
        workspace.set_inbox_handled(update(&workspace, job, 0).0, false)?;
        publish(&mut workspace, vec![known.clone()])?;
        assert!(!update(&workspace, job, 0).1);

        workspace.set_inbox_handled(update(&workspace, job, 0).0, true)?;
        schedule.profile = "other-profile".into();
        workspace.save_job(Some(job), Some(job_version(&workspace)), schedule, at)?;
        publish(&mut workspace, vec![known])?;
        assert_eq!(workspace.inbox_unread(), 1);
        Ok(())
    }
}
