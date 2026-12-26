//! Meetings and calendars: what comes next, which sessions belong to it, and
//! the private brief that an agent writes before it starts.
use super::{
    Host, Need, Question, Step,
    log::Note,
    registry::{Args, Operation, change, open, read},
    review::{self, Change, Draft},
    schedules::clock,
    told,
};
use crate::credentials::redacted;
use anyhow::Result;
use serde_json::{Value, json};
use std::path::PathBuf;
use togle_session::{
    Action, MeetingCalendar, MeetingSourceId, Reply, ScheduledJob, Service, ServiceRows,
    geni_work::{CHANGED, Fact, Pick, Place, Review, Show},
};

const MOST: usize = 25;
/// Older meetings are found in Meetings.
const PAST: i64 = 7 * 24 * 60 * 60;
const ORIGINAL: &str = "Change this event in its original calendar.";
const WRONG: &str = "Use a meeting ID from events_list.";

pub(super) const OPERATIONS: &[Operation] = &[
    read(
        "calendars.list",
        "List the connected calendars and their last check",
        Need::Calendar,
        "",
        calendars,
    ),
    open(
        "calendars.open",
        "Open the calendar connections",
        Need::Nothing,
        "",
        |_, _, _| Ok(Show::open(Place::Calendars)),
    ),
    read(
        "events.list",
        "List the next meetings and calendar events",
        Need::Calendar,
        "query?",
        list,
    ),
    read(
        "event.read",
        "Read the brief and the notes of a meeting",
        Need::Calendar,
        "meeting",
        one,
    ),
    open(
        "event.open",
        "Open a meeting",
        Need::Calendar,
        "meeting",
        |host, question, args| {
            let event = host.event(question, args)?;
            Ok(match event.meeting {
                Some((id, _)) if question.viewer.phone().is_none() => Show::Meeting { id },
                _ => Show::open(Place::Meetings),
            })
        },
    ),
    change(
        "event.create",
        "Add a meeting to Togle. It is not added to an online calendar.",
        Need::Owner,
        "title day? time?",
        create,
    ),
    change(
        "event.edit",
        "Change the title or the time of a meeting that was added in Togle",
        Need::Owner,
        "meeting title? day? time?",
        edit,
    ),
    read(
        "prep.sources",
        "List the sessions and inbox checks that a meeting brief can use",
        Need::Owner,
        "meeting",
        sources,
    ),
    change(
        "prep.selectSources",
        "Choose the sessions that a meeting brief uses",
        Need::Owner,
        "meeting sessions inbox?",
        |host, question, args| prepare(host, question, args, false),
    ),
    change(
        "prep.create",
        "Let an agent write a private brief for a meeting from selected sessions",
        Need::Owner,
        "meeting sessions? inbox? worker?",
        |host, question, args| prepare(host, question, args, true),
    ),
];

/// A saved meeting, a calendar event, or both when they belong together.
#[derive(Clone, Debug)]
pub(super) struct Event {
    /// Its number and version in Togle.
    pub meeting: Option<(u64, u64)>,
    pub calendar: Option<MeetingCalendar>,
    pub title: String,
    pub start: Option<i64>,
    pub sources: Vec<MeetingSourceId>,
    pub ready: bool,
}

/// A brief that waits for a person.
pub(super) struct Preparation {
    event: Event,
    sources: Option<Vec<MeetingSourceId>>,
    /// The agent accounts of this computer that can write it.
    workers: Vec<String>,
    chosen: usize,
    folder: Option<PathBuf>,
}

impl Preparation {
    pub fn pick(&mut self, picks: &[usize]) -> Result<()> {
        if let Some(option) = picks.first() {
            if *option >= self.workers.len() {
                return Err(told(CHANGED));
            }
            self.chosen = *option;
        }
        Ok(())
    }
}

impl Host {
    fn calendar_jobs(&self, question: &Question) -> Vec<ScheduledJob> {
        let mut jobs = self.workspace.scheduled_jobs(crate::workspace::now()).jobs;
        jobs.retain(|job| {
            #[cfg(feature = "reach-setup")]
            if let Some(folder) = question.viewer.folder()
                && !crate::reach_setup::shares(folder, &job.schedule.folder)
            {
                return false;
            }
            let _ = question;
            job.schedule.service == Some(Service::Calendar)
        });
        jobs
    }

    /// Puts the next meetings into the question, in the order of their start.
    /// The model calls them M1, M2 and so on.
    pub(super) fn find_events(&self, question: &mut Question) {
        if !question.events.is_empty() {
            return;
        }
        let now = crate::workspace::now();
        let mut events = Vec::new();
        for job in self.calendar_jobs(question) {
            for report in self.workspace.service_report(job.id) {
                let ServiceRows::Calendar { events: found, .. } = report.rows else {
                    continue;
                };
                events.extend(
                    found
                        .into_iter()
                        .filter(|event| event.end >= now)
                        .map(|event| Event {
                            meeting: None,
                            calendar: Some(MeetingCalendar {
                                job: job.id,
                                event: event.remote,
                            }),
                            title: redacted(&event.title, 160),
                            start: Some(event.start),
                            sources: Vec::new(),
                            ready: false,
                        }),
                );
            }
        }
        // Meetings that someone added here are private to this computer.
        if question.viewer.phone().is_none() {
            for meeting in self.workspace.meetings() {
                let event = Event {
                    meeting: Some((meeting.id, meeting.version)),
                    title: redacted(&meeting.title, 160),
                    start: meeting.starts_at,
                    sources: meeting
                        .sources
                        .into_iter()
                        .map(|source| source.id)
                        .collect(),
                    ready: meeting.preparation_current,
                    calendar: meeting.calendar,
                };
                let same = |known: &&mut Event| {
                    event.calendar.is_some() && known.calendar == event.calendar
                };
                match events.iter_mut().find(same) {
                    Some(known) => *known = event,
                    None if event.start.is_none_or(|start| start > now - PAST) => {
                        events.push(event);
                    }
                    None => {}
                }
            }
        }
        // A meeting without a time comes after the ones that have one.
        events.sort_by_key(|event| {
            let start = event.start.unwrap_or(i64::MAX);
            (start < now, start)
        });
        events.truncate(MOST);
        question.events = events;
    }

    fn event(&self, question: &mut Question, args: &Args<'_>) -> Result<Event> {
        self.find_events(question);
        Question::at(&question.events, 'M', args.text("meeting"))
            .map(|at| question.events[at].clone())
            .ok_or_else(|| told(WRONG))
    }

    /// Saves the choice of sessions, and starts the agent when there is one.
    pub(super) fn save_preparation(&mut self, client: u64, work: Preparation) -> Result<()> {
        let saved = |reply: Reply| match reply {
            Reply::Meeting(meeting) => Ok((meeting.id, meeting.version)),
            _ => Err(told(CHANGED)),
        };
        let (id, mut version) = match work.event.meeting {
            Some(known) => known,
            None => saved(self.request(
                client,
                Action::SaveMeeting {
                    id: None,
                    version: None,
                    title: work.event.title,
                    starts_at: None,
                    calendar: work.event.calendar,
                },
            )?)?,
        };
        if let Some(sources) = work.sources {
            let action = Action::SetMeetingSources {
                id,
                version,
                sources,
            };
            (_, version) = saved(self.request(client, action)?)?;
        }
        if let (Some(folder), Some(profile)) = (work.folder, work.workers.get(work.chosen)) {
            let action = Action::PrepareMeeting {
                id,
                version,
                profile: profile.clone(),
                folder,
            };
            self.request(client, action)?;
        }
        Ok(())
    }

    /// "2026-12-24 09:00" in the time zone of this computer.
    pub(super) fn local_time(&self, at: i64) -> String {
        clock(
            at,
            &self
                .workspace
                .scheduled_jobs(crate::workspace::now())
                .timezone,
        )
    }
}

fn calendars(host: &mut Host, question: &mut Question, _: &Args<'_>) -> Result<Step<Value>> {
    let list: Vec<_> = host
        .calendar_jobs(question)
        .iter()
        .map(|job| {
            let report = host.workspace.service_report(job.id).pop();
            json!({"calendar": host.agent_name(&job.schedule.profile),
                "lastCheck": report.map(|report| host.local_time(report.updated_at)),
                "paused": !job.enabled})
        })
        .collect();
    Ok(Step::Done(if list.is_empty() {
        json!("No calendar is connected. calendars_open shows how to connect one.")
    } else {
        json!(list)
    }))
}

/// One line for each event, also for the first facts.
pub(super) fn line(host: &Host, index: usize, event: &Event) -> Value {
    json!({
        "id": format!("M{}", index + 1),
        "title": event.title,
        "start": event.start.map(|start| host.local_time(start)),
        "calendar": event.calendar.is_some(),
        "sessions": event.sources.len(),
        "briefReady": event.ready,
    })
}

fn list(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    host.find_events(question);
    let query = args.text("query").to_lowercase();
    let list: Vec<_> = question
        .events
        .iter()
        .enumerate()
        .filter(|(_, event)| {
            let title = event.title.to_lowercase();
            query.split_whitespace().all(|word| title.contains(word))
        })
        .map(|(index, event)| line(host, index, event))
        .collect();
    Ok(Step::Done(if list.is_empty() {
        json!("No upcoming meetings. A connected calendar adds its events here.")
    } else {
        json!(list)
    }))
}

fn one(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    let event = host.event(question, args)?;
    let index = Question::at(&question.events, 'M', args.text("meeting")).unwrap_or_default();
    let mut page = line(host, index, &event);
    if let Some((id, _)) = event.meeting {
        let meeting = host.workspace.meeting(id)?;
        let labels: Vec<_> = meeting.sources.iter().map(|source| &source.label).collect();
        page["sources"] = json!(labels);
        page["brief"] = json!(meeting.preparation.map(|text| redacted(&text, 2_000)));
        page["recap"] = json!(meeting.recap.map(|recap| redacted(&recap.text, 1_200)));
    }
    #[cfg(feature = "reach-setup")]
    if question.viewer.phone().is_some()
        && let Some(calendar) = &event.calendar
    {
        // Only a brief that its owner shared leaves this computer.
        let brief = host
            .workspace
            .shared_preparation(calendar.job, &calendar.event);
        page["brief"] = json!(brief.map(|text| redacted(&text, 2_000)));
    }
    Ok(Step::Done(page))
}

fn base(title: &str, button: &str, name: &str) -> Review {
    let mut review = review::review(title, button, &crate::computer::label());
    review.facts = vec![Fact::new("Meeting", name)];
    review
}

fn create(host: &mut Host, _: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let title = args.text("title");
    let mut review = base("Add meeting", "Review meeting", title);
    let starts_at = match args.given("time") {
        None if args.given("day").is_some() => {
            return Err(told("Ask the user for the time."));
        }
        None => None,
        Some(_) => {
            let when = host.when(args)?;
            review.facts.push(Fact::new("When", when.next()));
            when.starts_at()
        }
    };
    review.notes = vec!["Togle keeps this meeting on this computer. Nobody is invited.".into()];
    let note = Note::new("Added a meeting", title).at(Show::open(Place::Meetings));
    let action = Action::SaveMeeting {
        id: None,
        version: None,
        title: title.into(),
        starts_at,
        calendar: None,
    };
    Ok(review::action(
        review,
        Need::Owner,
        "Meeting added.",
        Some(note),
        vec![action],
    ))
}

fn edit(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let event = host.event(question, args)?;
    // A calendar service has to confirm a change of its own event.
    let kept_here = |id| {
        let meeting = host.workspace.meeting(id);
        meeting.is_ok_and(|meeting| meeting.direct.is_none())
    };
    let own = event.meeting.filter(|_| event.calendar.is_none());
    let Some((id, version)) = own.filter(|(id, _)| kept_here(*id)) else {
        return Err(told(ORIGINAL));
    };
    let mut review = base("Edit meeting", "Review meeting changes", &event.title);
    let title = args.given("title").unwrap_or(&event.title).to_owned();
    if title != event.title {
        review.facts.push(Fact::new("New title", &title));
    }
    let starts_at = if args.given("time").is_some() || args.given("day").is_some() {
        if args.given("time").is_none() {
            return Err(told("Ask the user for the time."));
        }
        let when = host.when(args)?;
        review.facts.push(Fact::new("When", when.next()));
        when.starts_at()
    } else {
        event.start
    };
    if title == event.title && starts_at == event.start {
        return Err(told("Say what should change: the title or the time."));
    }
    review.confirm = "Save changes".into();
    let note = Note::new("Updated a meeting", &title).at(Show::Meeting { id });
    let action = Action::SaveMeeting {
        id: Some(id),
        version: Some(version),
        title,
        starts_at,
        calendar: None,
    };
    Ok(review::action(
        review,
        Need::Owner,
        "Meeting updated.",
        Some(note),
        vec![action],
    ))
}

fn sources(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    let event = host.event(question, args)?;
    let sessions: Vec<_> = question
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.target().host.is_none())
        .take(24)
        .map(|(index, row)| {
            let selected = event
                .sources
                .contains(&MeetingSourceId::Agent(row.target().session));
            json!({"id": format!("S{}", index + 1), "title": row.session.title,
                "status": row.status(), "selected": selected})
        })
        .collect();
    let inbox: Vec<_> = host
        .workspace
        .inbox_sources()
        .into_iter()
        .map(|source| {
            let selected = event.sources.contains(&MeetingSourceId::Inbox(source.job));
            json!({"check": source.label, "selected": selected})
        })
        .collect();
    Ok(Step::Done(json!({"sessions": sessions, "inbox": inbox})))
}

/// The card for a brief, or for the sessions that it will use.
fn prepare(host: &mut Host, question: &mut Question, args: &Args<'_>, run: bool) -> Result<Draft> {
    let event = host.event(question, args)?;
    let title = if run {
        "Prepare meeting"
    } else {
        "Choose sources"
    };
    let mut review = base(title, "Prepare meeting", &event.title);
    if let Some(start) = event.start {
        review.facts.push(Fact::new("When", host.local_time(start)));
    }
    let mut chosen = Vec::new();
    for id in args.list("sessions") {
        let row = question.row(id)?;
        if row.target().host.is_some() {
            return Err(told(
                "A meeting on this computer can use only its own sessions.",
            ));
        }
        chosen.push(MeetingSourceId::Agent(row.target().session));
        review.sessions.push(row.session.clone());
    }
    if args.flag("inbox") == Some(true) {
        for source in host.workspace.inbox_sources() {
            chosen.push(MeetingSourceId::Inbox(source.job));
            review.facts.push(Fact::new("Inbox", source.label));
        }
    }
    // Without a choice the brief uses what the meeting has already.
    let sources = (!chosen.is_empty()).then_some(chosen);
    if sources.is_none() {
        let count = event.sources.len();
        review
            .facts
            .push(Fact::new("Sources", format!("{count} selected")));
        for row in &question.rows {
            let id = MeetingSourceId::Agent(row.target().session);
            if row.target().host.is_none() && event.sources.contains(&id) {
                review.sessions.push(row.session.clone());
            }
        }
    }
    if sources.as_ref().is_some_and(|sources| sources.len() > 12) {
        return Err(told("Choose up to 12 sources."));
    }
    let mut work = Preparation {
        sources,
        workers: Vec::new(),
        chosen: 0,
        folder: None,
        event,
    };
    if run {
        find_writer(host, question, args, &mut work, &mut review)?;
    }
    let (done, label) = if run {
        (
            "The agent writes the brief. It appears in the meeting.",
            "Prepared a meeting",
        )
    } else {
        ("Sources saved.", "Chose meeting sources")
    };
    let show = match work.event.meeting {
        Some((id, _)) => Show::Meeting { id },
        None => Show::open(Place::Meetings),
    };
    Ok(Draft {
        note: Some(Note::new(label, &work.event.title).at(show)),
        review,
        change: Change::Prepare(Box::new(work)),
        done: done.into(),
        need: Need::Owner,
    })
}

/// The brief stays on this computer, so only its own agents can write it.
fn find_writer(
    host: &mut Host,
    question: &mut Question,
    args: &Args<'_>,
    work: &mut Preparation,
    review: &mut Review,
) -> Result<()> {
    let folder = super::agents::project(&question.folder)
        .ok_or_else(|| told("Choose a local working folder or a shared project first."))?;
    if question.crew.is_empty() {
        question.crew = host.crew(question);
    }
    let named = args
        .given("worker")
        .and_then(|id| Question::at(&question.crew, 'W', id));
    let mut able: Vec<_> = question
        .crew
        .iter()
        .enumerate()
        .filter(|(index, worker)| {
            worker.profile.is_some() && !worker.busy && named.is_none_or(|named| named == *index)
        })
        .map(|(_, worker)| worker)
        .collect();
    able.sort_by_key(|worker| (!worker.automatic, std::cmp::Reverse(worker.remaining)));
    if able.is_empty() {
        return Err(told("No agent of this computer can write the brief now."));
    }
    review.picks = vec![Pick {
        label: "Agent".into(),
        options: able.iter().map(|worker| worker.name.clone()).collect(),
        picked: 0,
        computers: Vec::new(),
    }];
    review.notes = vec![
        "The agent reads the selected sources only. It contacts nobody and changes no files."
            .into(),
    ];
    work.workers = able
        .iter()
        .filter_map(|worker| worker.profile.clone())
        .collect();
    work.folder = Some(folder);
    Ok(())
}
