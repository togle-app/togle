//! Scheduled jobs: what runs when, and the reviewed changes to it. A new job
//! goes to an agent on a computer that stays on when there is one.
use super::{
    Host, Need, Question, Step,
    agents::Work,
    log::Note,
    registry::{Args, Operation, change, open, read},
    review::{self, Draft},
    told,
};
use anyhow::Result;
use chrono::{DateTime, NaiveDate, NaiveTime, TimeZone};
use chrono_tz::Tz;
use serde_json::{Value, json};
use togle_session::{
    Action, JobState, Repeat, ScheduledJob,
    geni_work::{Delegated, Fact, Place, Show},
    schedules::{chat::Timing, timing::first_day},
};

const MOST: usize = 40;
const RUNNING: &str = "This job runs now. Change it when the run is over.";
const ELSEWHERE: &str = "Manage meeting jobs in Calendar.";

pub(super) const OPERATIONS: &[Operation] = &[
    read(
        "schedules.list",
        "List scheduled jobs with their next run and last result",
        Need::Tasks,
        "",
        list,
    ),
    read(
        "schedule.read",
        "Read the instructions, the agent and the runs of a scheduled job",
        Need::Tasks,
        "schedule",
        one,
    ),
    open(
        "schedules.open",
        "Open the scheduled jobs",
        Need::Tasks,
        "",
        |_, _, _| Ok(Show::open(Place::Calls)),
    ),
    change(
        "schedule.create",
        "Schedule work for an agent, once, daily or on weekdays. Togle prefers a computer that stays on.",
        Need::Owner,
        "text title? worker? day? time? repeat?",
        |host, question, args| {
            let when = host.when(args)?;
            let work = Work {
                kind: Delegated::Custom,
                title: args.given("title"),
                text: args.text("text"),
                worker: args.given("worker"),
                sources: Vec::new(),
                when: Some(when),
            };
            host.delegation(question, work)
        },
    ),
    change(
        "schedule.edit",
        "Change the title, the instructions or the time of a scheduled job",
        Need::Owner,
        "schedule title? text? day? time? repeat?",
        edit,
    ),
    change(
        "schedule.setEnabled",
        "Pause a scheduled job, or resume it",
        Need::Owner,
        "schedule enabled",
        set_enabled,
    ),
    change(
        "schedule.remove",
        "Remove a scheduled job. Its finished runs stay readable.",
        Need::Owner,
        "schedule",
        remove,
    ),
    change(
        "schedule.run",
        "Run a scheduled job now",
        Need::Owner,
        "schedule",
        run,
    ),
];

/// A checked time in the person's own time zone. The computer that runs the
/// job keeps this zone, so 9:00 stays 9:00 for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct When {
    pub day: String,
    pub time: String,
    pub timezone: String,
    pub repeat: Repeat,
}

pub(super) fn repeats(repeat: Repeat) -> &'static str {
    match repeat {
        Repeat::Once => "Once",
        Repeat::Daily => "Daily",
        Repeat::Weekdays => "Every weekday",
        Repeat::Weekly => "Weekly",
        Repeat::Every30Minutes => "Every 30 minutes",
    }
}

pub(super) fn state(state: JobState) -> &'static str {
    match state {
        JobState::Starting => "Starting",
        JobState::Working => "Working",
        JobState::Finished => "Finished",
        JobState::Failed => "Failed",
        JobState::Interrupted => "Interrupted",
        JobState::Skipped => "Skipped",
    }
}

impl When {
    /// "Every weekday at 09:00"
    pub fn label(&self) -> String {
        format!("{} at {}", repeats(self.repeat), self.time)
    }

    /// "Thu 24 Dec, 09:00 · Europe/Lisbon"
    pub fn next(&self) -> String {
        let day = NaiveDate::parse_from_str(&self.day, "%Y-%m-%d");
        let day = day.map_or_else(
            |_| self.day.clone(),
            |day| day.format("%a %-d %b").to_string(),
        );
        format!("{day}, {} · {}", self.time, self.timezone)
    }

    /// Seconds since 1970, for a meeting or a single run.
    pub fn starts_at(&self) -> Option<i64> {
        let day = NaiveDate::parse_from_str(&self.day, "%Y-%m-%d").ok()?;
        let time = NaiveTime::parse_from_str(&self.time, "%H:%M").ok()?;
        self.timezone
            .parse::<Tz>()
            .ok()?
            .from_local_datetime(&day.and_time(time))
            .earliest()
            .map(|date| date.timestamp())
    }
}

/// Without a time it is the next quarter of an hour that leaves ten minutes.
fn soon(now: i64, zone: Tz) -> (String, String) {
    let at = (now + 600 + 899).div_euclid(900) * 900;
    let at = DateTime::from_timestamp(at, 0).unwrap_or_default();
    let at = at.with_timezone(&zone);
    (
        at.format("%Y-%m-%d").to_string(),
        at.format("%H:%M").to_string(),
    )
}

/// "2026-12-24 09:00", in the time zone of a job.
pub(super) fn clock(at: i64, zone: &str) -> String {
    let zone = zone.parse::<Tz>().unwrap_or(Tz::UTC);
    DateTime::from_timestamp(at, 0).map_or_else(String::new, |at| {
        at.with_timezone(&zone).format("%Y-%m-%d %H:%M").to_string()
    })
}

/// "Wednesday", so "on Friday" becomes the right date.
pub(super) fn weekday(at: i64, zone: &str) -> String {
    let zone = zone.parse::<Tz>().unwrap_or(Tz::UTC);
    DateTime::from_timestamp(at, 0).map_or_else(String::new, |at| {
        at.with_timezone(&zone).format("%A").to_string()
    })
}

impl Host {
    /// Jobs that this viewer may know about. A phone sees those of the
    /// shared project, without service checks and meetings.
    pub(super) fn jobs_for(&self, question: &Question) -> Vec<ScheduledJob> {
        let mut jobs = self.workspace.scheduled_jobs(crate::workspace::now()).jobs;
        jobs.retain(|job| {
            #[cfg(feature = "reach-setup")]
            if let Some(folder) = question.viewer.folder() {
                return crate::reach_setup::shared_schedule(job, folder);
            }
            let _ = (job, question);
            true
        });
        jobs.sort_by_key(|job| (!job.enabled, job.next_at.unwrap_or(i64::MAX)));
        jobs.truncate(MOST);
        jobs
    }

    fn job(&self, question: &Question, args: &Args<'_>) -> Result<ScheduledJob> {
        let id = args.text("schedule").strip_prefix('J');
        let id = id.and_then(|id| id.parse::<u64>().ok());
        self.jobs_for(question)
            .into_iter()
            .find(|job| Some(job.id) == id)
            .ok_or_else(|| told("Use a schedule ID from schedules_list."))
    }

    /// The same, for a change. A running job keeps its instructions.
    fn job_to_change(&self, question: &Question, args: &Args<'_>) -> Result<ScheduledJob> {
        let job = self.job(question, args)?;
        if job.schedule.meeting.is_some() {
            return Err(told(ELSEWHERE));
        }
        if job.latest.as_ref().is_some_and(|run| run.state.active()) {
            return Err(told(RUNNING));
        }
        Ok(job)
    }

    /// The time that an input names, checked against the clock.
    pub(super) fn when(&self, args: &Args<'_>) -> Result<When> {
        let now = crate::workspace::now();
        let timezone = self.workspace.scheduled_jobs(now).timezone;
        let repeat = match args.text("repeat") {
            "daily" => Repeat::Daily,
            "weekdays" => Repeat::Weekdays,
            _ => Repeat::Once,
        };
        when(args.given("day"), args.given("time"), repeat, timezone, now)
    }
}

fn when(
    day: Option<&str>,
    time: Option<&str>,
    repeat: Repeat,
    timezone: String,
    now: i64,
) -> Result<When> {
    let Some(time) = time else {
        if day.is_some() || repeat != Repeat::Once {
            return Err(told("Ask the user for the time."));
        }
        let (day, time) = soon(now, timezone.parse().unwrap_or(Tz::UTC));
        return Ok(When {
            day,
            time,
            timezone,
            repeat,
        });
    };
    let timing = Timing {
        day: day.map(str::to_owned),
        repeat: Some(repeat),
        time: time.to_owned(),
    };
    let day = first_day(&timing, &timezone, repeat, None, now).map_err(told)?;
    Ok(When {
        day,
        // "9:00" and "09:00" are the same time. A job keeps the second one.
        time: NaiveTime::parse_from_str(time, "%H:%M")
            .map_err(|_| told("Use a time such as 09:00."))?
            .format("%H:%M")
            .to_string(),
        timezone,
        repeat,
    })
}

pub(super) fn line(job: &ScheduledJob) -> Value {
    let schedule = &job.schedule;
    json!({
        "id": format!("J{}", job.id),
        "task": schedule.title,
        "repeats": repeats(schedule.repeat),
        "time": schedule.time,
        "timeZone": schedule.timezone,
        "next": job.next_at.filter(|_| job.enabled).map(|at| clock(at, &schedule.timezone)),
        "paused": !job.enabled,
        "for": match (schedule.meeting, schedule.service) {
            (Some(_), _) => "a meeting",
            (None, Some(_)) => "a service check",
            _ => "an agent job",
        },
        "last": job.latest.as_ref().map(|run| state(run.state)),
    })
}

fn list(host: &mut Host, question: &mut Question, _: &Args<'_>) -> Result<Step<Value>> {
    #[cfg(feature = "reach-setup")]
    if !host.find_crew(question) {
        return Ok(Step::Wait);
    }
    let mut jobs: Vec<_> = host.jobs_for(question).iter().map(line).collect();
    #[cfg(feature = "reach-setup")]
    for team in host.geni_work.fleet.teams(question.viewer.phone()) {
        for job in team.jobs {
            jobs.push(json!({"computer": team.computer, "task": job.title,
                "repeats": repeats(job.repeat), "time": job.time, "timeZone": job.timezone,
                "next": job.next_at.map(|at| clock(at, &job.timezone)), "paused": job.paused,
                "last": job.last.map(state),
                "note": "Change it in Scheduled jobs, which schedules_open shows."}));
        }
    }
    jobs.truncate(MOST);
    Ok(Step::Done(if jobs.is_empty() {
        json!("No jobs are scheduled.")
    } else {
        json!(jobs)
    }))
}

fn one(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    let job = host.job(question, args)?;
    let history = host
        .workspace
        .scheduled_jobs(crate::workspace::now())
        .history
        .remove(&job.id)
        .unwrap_or_default();
    let mut runs: Vec<_> = history.into_iter().chain(job.latest.clone()).collect();
    runs.sort_by_key(|run| std::cmp::Reverse(run.at));
    runs.dedup_by_key(|run| run.id);
    let runs: Vec<_> = runs
        .iter()
        .take(8)
        .map(|run| {
            json!({"when": clock(run.at, &job.schedule.timezone), "result": state(run.state),
                "notice": run.notice})
        })
        .collect();
    let mut page = line(&job);
    page["instructions"] = json!(crate::credentials::redacted(
        &job.schedule.instructions,
        1_500
    ));
    page["agent"] = json!(host.agent_name(&job.schedule.profile));
    page["project"] = json!(
        job.schedule
            .folder
            .file_name()
            .and_then(|name| name.to_str())
    );
    page["runs"] = json!(runs);
    Ok(Step::Done(page))
}

impl Host {
    /// "Work · Codex", never the ID of the account.
    pub(super) fn agent_name(&self, key: &str) -> String {
        crate::local::scheduled_profile(key)
            .map_or_else(|_| "Unavailable".into(), |profile| profile.label())
    }
}

fn base(title: &str, button: &str, job: &ScheduledJob) -> togle_session::geni_work::Review {
    let mut review = review::review(title, button, &crate::computer::label());
    review.facts = vec![Fact::new("Task", &job.schedule.title)];
    review
}

fn edit(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let job = host.job_to_change(question, args)?;
    let mut schedule = job.schedule.clone();
    let mut review = base("Edit schedule", "Review schedule", &job);
    if let Some(title) = args.given("title") {
        schedule.title = title.into();
        review.facts.push(Fact::new("New title", title));
    }
    if let Some(text) = args.given("text") {
        if schedule.service.is_some() {
            return Err(told("A service check keeps its own instructions."));
        }
        schedule.instructions = text.into();
        review.quote = Some(text.into());
    }
    if ["day", "time", "repeat"]
        .iter()
        .any(|name| args.given(name).is_some())
    {
        let repeat = match args.text("repeat") {
            "once" => Repeat::Once,
            "daily" => Repeat::Daily,
            "weekdays" => Repeat::Weekdays,
            _ => schedule.repeat,
        };
        if repeat == Repeat::Every30Minutes {
            return Err(told("Edit this schedule in Scheduled jobs."));
        }
        let time = args.given("time").unwrap_or(&schedule.time).to_owned();
        let now = crate::workspace::now();
        let when = when(
            args.given("day"),
            Some(&time),
            repeat,
            schedule.timezone.clone(),
            now,
        )?;
        review.facts.push(Fact::new("When", when.label()));
        review.facts.push(Fact::new("Next", when.next()));
        schedule.first_day = when.day;
        schedule.time = when.time;
        schedule.repeat = when.repeat;
    }
    if schedule == job.schedule {
        return Err(told(
            "Say what should change: the title, the instructions or the time.",
        ));
    }
    review.confirm = "Save changes".into();
    let detail = if job.enabled {
        "Schedule changed"
    } else {
        "Still paused"
    };
    let note = Note::new(format!("Updated {}", schedule.title), detail);
    let action = Action::SaveScheduledJob {
        id: Some(job.id),
        version: Some(job.version),
        schedule,
    };
    Ok(review::action(
        review,
        Need::Owner,
        "Schedule updated.",
        Some(note.at(Show::open(Place::Calls))),
        vec![action],
    ))
}

fn set_enabled(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let job = host.job_to_change(question, args)?;
    let enabled = args.flag("enabled") == Some(true);
    if job.enabled == enabled {
        return Err(told(if enabled {
            "This job is already on."
        } else {
            "This job is already paused."
        }));
    }
    let title = if enabled {
        "Resume schedule"
    } else {
        "Pause schedule"
    };
    let mut review = base(title, title, &job);
    let schedule = &job.schedule;
    let when = format!("{} at {}", repeats(schedule.repeat), schedule.time);
    review.facts.push(Fact::new("When", when));
    if enabled {
        review.quote = task(&job);
    }
    let done = if enabled {
        "Schedule resumed"
    } else {
        "Schedule paused"
    };
    let note = Note::new(done, &schedule.title).at(Show::open(Place::Calls));
    let action = Action::SetScheduleEnabled {
        id: job.id,
        version: job.version,
        enabled,
    };
    Ok(review::action(
        review,
        Need::Owner,
        &format!("{done}."),
        Some(note),
        vec![action],
    ))
}

fn remove(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let job = host.job_to_change(question, args)?;
    if job.schedule.service.is_some() {
        return Err(told("Remove a background agent in Tasks → Scheduled."));
    }
    let mut review = base("Remove schedule", "Remove schedule", &job);
    review.notes = vec!["Its finished runs stay readable.".into()];
    review.danger = true;
    let note = Note::new("Removed a schedule", &job.schedule.title);
    let action = Action::RemoveScheduledJob {
        id: job.id,
        version: job.version,
    };
    Ok(review::action(
        review,
        Need::Owner,
        "Schedule removed.",
        Some(note),
        vec![action],
    ))
}

fn run(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let job = host.job_to_change(question, args)?;
    Ok(run_now(host, &job, "Run now"))
}

/// What the agent will do. A check of a service has fixed instructions, and
/// its title says enough.
fn task(job: &ScheduledJob) -> Option<String> {
    let text = job.schedule.instructions.trim();
    let own = job.schedule.service.is_none() && job.schedule.meeting.is_none();
    (own && !text.is_empty()).then(|| crate::credentials::redacted(text, text.len()))
}

/// The review for a run between two scheduled ones.
pub(super) fn run_now(host: &Host, job: &ScheduledJob, title: &str) -> Draft {
    let mut review = base(title, "Review agent call", job);
    let agent = host.agent_name(&job.schedule.profile);
    review.facts.push(Fact::new("Agent", agent));
    review.quote = task(job);
    let note = Note::new(format!("Started {}", job.schedule.title), "Run now");
    let action = Action::RunScheduledJob {
        id: job.id,
        version: job.version,
    };
    review::action(
        review,
        Need::Owner,
        "The run started. Its result appears in Scheduled jobs.",
        Some(note.at(Show::open(Place::Calls))),
        vec![action],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> i64 {
        DateTime::parse_from_rfc3339(text).unwrap().timestamp()
    }

    #[test]
    fn a_time_without_a_day_is_the_next_one_and_nothing_starts_in_a_minute() {
        let zone = || "Europe/Lisbon".to_owned();
        let now = at("2026-12-23T10:02:00Z");
        let morning = when(None, Some("9:00"), Repeat::Once, zone(), now).unwrap();
        assert_eq!(
            (morning.day.as_str(), morning.time.as_str()),
            ("2026-12-24", "09:00")
        );
        assert_eq!(morning.label(), "Once at 09:00");
        assert_eq!(morning.next(), "Thu 24 Dec, 09:00 · Europe/Lisbon");
        assert_eq!(morning.starts_at(), Some(at("2026-12-24T09:00:00Z")));
        let today = when(None, Some("15:30"), Repeat::Daily, zone(), now).unwrap();
        assert_eq!(today.day, "2026-12-23");
        let soon = when(None, None, Repeat::Once, zone(), now).unwrap();
        assert_eq!(
            (soon.day.as_str(), soon.time.as_str()),
            ("2026-12-23", "10:15")
        );
        let named = when(Some("tomorrow"), Some("08:30"), Repeat::Once, zone(), now).unwrap();
        assert_eq!(named.day, "2026-12-24");
    }

    /// The words of a review say what the agent will do.
    #[test]
    fn a_review_shows_the_instructions_that_someone_wrote() {
        let job = |service| ScheduledJob {
            id: 4,
            version: 1,
            schedule: togle_session::Schedule {
                title: "Release check".into(),
                instructions: " Run the tests\nand fix them ".into(),
                profile: "p".into(),
                folder: "/shop".into(),
                first_day: "2026-12-01".into(),
                time: "09:00".into(),
                timezone: "UTC".into(),
                repeat: Repeat::Daily,
                service,
                meeting: None,
            },
            enabled: true,
            enable_on_success: false,
            next_at: None,
            latest: None,
        };
        let shown = task(&job(None));
        assert_eq!(shown.as_deref(), Some("Run the tests\nand fix them"));
        assert_eq!(task(&job(Some(togle_session::Service::Email))), None);
    }

    #[test]
    fn a_missing_or_past_time_goes_back_to_the_person() {
        let zone = || "Europe/Lisbon".to_owned();
        let now = at("2026-12-23T10:02:00Z");
        let error = when(None, None, Repeat::Weekdays, zone(), now).unwrap_err();
        assert_eq!(error.to_string(), "Ask the user for the time.");
        assert!(when(Some("2026-12-22"), Some("09:00"), Repeat::Once, zone(), now).is_err());
        assert!(when(None, Some("25:00"), Repeat::Once, zone(), now).is_err());
    }
}
