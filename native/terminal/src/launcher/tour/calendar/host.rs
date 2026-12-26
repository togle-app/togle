//! A host with a Google calendar, sources for a brief and a microphone. It
//! keeps what a window changes, like the real one.
use super::super::sample::Work;
use super::computer::Computer;
use chrono::{Days, Local, NaiveTime, TimeZone};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use togle_session::{
    Action, AddedFollowUp, GeniChatMessage, GeniResponse, Meeting, MeetingAudio, MeetingClip,
    MeetingRecap, MeetingSource, MeetingSourceId, Reply, Task, TaskSuggestion,
    calls::{CallCommand, CallList, CallResult},
    geni_connections::{Row, Service as Account, Source, State as Standing, View},
    planner::{
        Change, Draft, Holds, Keeper, PlannerCommand, PlannerResult,
        direct::{DirectCalendar, DirectEvent, DirectLink, DirectState, DirectView},
        sources::{SourceChoice, SourceKind, SourceList},
    },
    transcripts::{RecordingRoom, TranscriptPage},
};

pub const BRIEF: &str = "## What to cover\n- Agree on the release date\n- Decide who answers customers\n\n## One question to ask\nWhat is still missing for Friday?";
pub const ANSWER: &str = "Leo fixes the export today. The date is still open.";
const RECAP: &str = "The release stays on Friday.\n\nFollow-ups:\n- Write the release notes\n- Tell Maya about the date";
const SAID: [&str; 3] = [
    "Let’s keep the release on Friday.",
    "The export fix is ready for review.",
    "I’ll write the release notes.",
];
/// Everything that this file hands out has a number above this one, so that
/// other areas can have tickets of their own.
const FIRST: u64 = 7_000;

/// What this host keeps of meetings between two requests.
#[derive(Default)]
pub struct State {
    /// The Google calendar and the rest are there too.
    pub full: bool,
    /// A letter in the Inbox asks for a meeting.
    pub asks: bool,
    /// There is no AI account at all.
    pub alone: bool,
    /// The OpenAI account refuses its key.
    pub refused: bool,
    /// The recording of a whole day, and the disk is almost full.
    pub long: bool,
    /// Its own speech recognition.
    pub computer: Computer,
    /// The recording that plays, and its second.
    plays: Option<(u64, u32)>,
    /// The recording that an account writes down, and how far it is.
    online: Option<(u64, u8)>,
    last: u64,
    meetings: Vec<Meeting>,
    events: Vec<DirectEvent>,
    waits: BTreeMap<u64, Waits>,
    sound: Option<Sound>,
    clips: BTreeMap<u64, Vec<MeetingClip>>,
    suggestions: Vec<TaskSuggestion>,
    tasks: Vec<Task>,
}

/// What a ticket is for, and how often someone asked for it.
struct Waits {
    asked: u32,
    of: Of,
}

enum Of {
    Change(Change),
    Brief(u64),
    Question(u64, String),
}

struct Sound {
    meeting: u64,
    live: bool,
    paused: bool,
    polls: usize,
}

/// What an hour takes at 48 kHz.
const HOUR: u64 = 345_715_200;

/// The pages of what was said on a whole day.
fn day(page: u32) -> String {
    const FIRST: [&str; 3] = [
        "Good morning. We start with the roadmap.",
        "After lunch we look at the budget.",
        "Thanks everyone. We meet again on Thursday.",
    ];
    let lines = SAID.iter().cycle().take(4 * SAID.len());
    let first = [FIRST[page as usize]];
    let all: Vec<_> = first.iter().chain(lines).copied().collect();
    all.join("\n")
}

fn refused(words: &str) -> Reply {
    Reply::Error(words.into())
}

fn choice(
    id: MeetingSourceId,
    kind: SourceKind,
    title: &str,
    detail: &str,
    said: &str,
) -> SourceChoice {
    SourceChoice {
        id,
        kind,
        provider: None,
        title: title.into(),
        detail: detail.into(),
        summary: said.into(),
        at: 0,
        version: "1".into(),
    }
}

fn choices() -> Vec<SourceChoice> {
    vec![
        choice(
            MeetingSourceId::Inbox(21),
            SourceKind::Email,
            "Can we ship on Friday?",
            "Maya Chen · Work",
            "Maya needs a release update before her 3 PM customer call.",
        ),
        choice(
            MeetingSourceId::Agent(11),
            SourceKind::Coding,
            "Storefront",
            "Codex · Work",
            "The export fix is ready for review.",
        ),
    ]
}

impl State {
    /// Tomorrow has two meetings with guests, whatever time it is now.
    pub fn full() -> Self {
        let tomorrow = Local::now().date_naive().checked_add_days(Days::new(1));
        let at = |hour| {
            let time = NaiveTime::from_hms_opt(hour, 0, 0)?;
            let local = Local.from_local_datetime(&tomorrow?.and_time(time));
            Some(local.earliest()?.timestamp())
        };
        let event = |id: &str, title: &str, hour, minutes, guests: &[&str]| DirectEvent {
            id: id.into(),
            keeper: Keeper::Google,
            revision: "1".into(),
            title: title.into(),
            start: at(hour).unwrap_or_default(),
            minutes,
            guests: guests.iter().map(|guest| (*guest).to_owned()).collect(),
            read_only: false,
        };
        Self {
            full: true,
            last: FIRST,
            events: vec![
                event(
                    "release",
                    "Release review",
                    11,
                    30,
                    &[
                        "maya.chen@northstar.example",
                        "leo.santos@northstar.example",
                    ],
                ),
                event(
                    "roadmap",
                    "Roadmap planning",
                    14,
                    60,
                    &["sofia.reed@northstar.example"],
                ),
            ],
            ..Self::default()
        }
    }

    /// There is a task with this title besides the ones that all areas share.
    pub fn knows(&mut self, title: &str) {
        let id = self.number();
        self.tasks.push(Task {
            id,
            version: 1,
            title: title.into(),
            notes: String::new(),
            done: false,
            updated_at: None,
            sessions: Vec::new(),
            links_version: None,
            account: Default::default(),
        });
    }

    fn number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    fn wait(&mut self, of: Of) -> u64 {
        let ticket = self.number();
        self.waits.insert(ticket, Waits { asked: 0, of });
        ticket
    }

    /// The first two looks are too early.
    fn due(&mut self, ticket: u64) -> Option<bool> {
        let waits = self.waits.get_mut(&ticket)?;
        waits.asked += 1;
        Some(waits.asked > 2)
    }

    fn meeting(&mut self, id: u64) -> Option<&mut Meeting> {
        self.meetings.iter_mut().find(|meeting| meeting.id == id)
    }

    /// Changes a meeting that the window has seen in this version.
    fn update(&mut self, id: u64, version: u64, change: impl FnOnce(&mut Meeting)) -> Reply {
        let Some(meeting) = self.meeting(id) else {
            return refused("This meeting is gone.");
        };
        if meeting.version != version {
            return refused("The meeting changed. Reopen it and try again.");
        }
        meeting.version += 1;
        change(meeting);
        Reply::Meeting(meeting.clone())
    }

    fn save(&mut self, title: String, start: Option<i64>) -> &mut Meeting {
        let id = self.number();
        self.meetings.push(Meeting::new(id, title, start));
        self.meetings.last_mut().expect("it was just added")
    }

    /// The private record of an event in the Google calendar.
    fn open(&mut self, link: &DirectLink) -> Option<Meeting> {
        let mut meetings = self.meetings.iter();
        if let Some(meeting) = meetings.find(|meeting| meeting.direct.as_ref() == Some(link)) {
            return Some(meeting.clone());
        }
        let event = self
            .events
            .iter()
            .find(|event| event.id == link.event)?
            .clone();
        let meeting = self.save(event.title, Some(event.start));
        meeting.minutes = Some(event.minutes);
        meeting.guests = event.guests;
        meeting.direct = Some(link.clone());
        Some(meeting.clone())
    }

    fn put(&mut self, id: u64, draft: &Draft) -> Option<Meeting> {
        let meeting = self.meeting(id)?;
        meeting.title.clone_from(&draft.title);
        meeting.starts_at = draft.start;
        meeting.minutes = Some(draft.minutes);
        meeting.guests.clone_from(&draft.guests);
        if let Some(agenda) = &draft.agenda {
            meeting.agenda.clone_from(agenda);
        }
        if draft.request.is_some() {
            meeting.request.clone_from(&draft.request);
        }
        meeting.version += 1;
        let meeting = meeting.clone();
        if let Some(link) = &meeting.direct
            && let Some(event) = self.events.iter_mut().find(|event| event.id == link.event)
        {
            event.title.clone_from(&draft.title);
            event.start = draft.start.unwrap_or(event.start);
            event.minutes = draft.minutes;
            event.guests.clone_from(&draft.guests);
        }
        Some(meeting)
    }

    fn change(&mut self, change: Change) -> Option<Meeting> {
        match change {
            Change::Create { draft } => {
                let link = (draft.keeper != Keeper::Togle).then(|| DirectLink {
                    keeper: draft.keeper,
                    event: format!("new-{}", self.last),
                });
                if let Some(link) = &link {
                    self.events.push(DirectEvent {
                        id: link.event.clone(),
                        keeper: link.keeper,
                        revision: "1".into(),
                        title: draft.title.clone(),
                        start: draft.start?,
                        minutes: draft.minutes,
                        guests: draft.guests.clone(),
                        read_only: false,
                    });
                }
                let meeting = self.save(draft.title.clone(), draft.start);
                meeting.direct = link;
                let id = meeting.id;
                self.put(id, &draft)
            }
            Change::Edit { id, draft, .. } => self.put(id, &draft),
            Change::Cancel { id, .. } => {
                let meeting = self.meeting(id)?;
                meeting.cancelled = true;
                Some(meeting.clone())
            }
        }
    }

    fn plan(&mut self, now: i64, command: PlannerCommand) -> Option<Reply> {
        let saved = |meeting: Meeting| PlannerResult::Saved(Some(Box::new(meeting)));
        let result = match command {
            PlannerCommand::Calendars => PlannerResult::Calendars(DirectView {
                calendars: vec![DirectCalendar {
                    keeper: Keeper::Google,
                    state: DirectState::Connected,
                    configured: true,
                    account: Some("alex@northstar.example".into()),
                    synced_at: Some(now - 120),
                    problem: None,
                }],
                events: self.events.clone(),
            }),
            PlannerCommand::Open { event } => saved(self.open(&event)?),
            PlannerCommand::Change { change, notify } => {
                let draft = match &change {
                    Change::Create { draft } | Change::Edit { draft, .. } => Some(draft),
                    Change::Cancel { .. } => None,
                };
                let guests = draft.is_some_and(|draft| !draft.guests.is_empty());
                if guests && !notify {
                    return Some(refused("Confirm the calendar guest notifications first."));
                }
                if draft.is_some_and(|draft| draft.keeper == Keeper::Togle) {
                    saved(self.change(change)?)
                } else {
                    let ticket = self.wait(Of::Change(change));
                    PlannerResult::Working { ticket }
                }
            }
            PlannerCommand::Outcome { ticket } => {
                if !self.due(ticket)? {
                    PlannerResult::Pending
                } else if let Of::Change(change) = self.waits.remove(&ticket)?.of {
                    saved(self.change(change)?)
                } else {
                    return None;
                }
            }
            PlannerCommand::Sources { id } => {
                let meeting = self.meeting(id)?;
                PlannerResult::Sources(SourceList {
                    meeting: id,
                    version: meeting.version,
                    choices: choices(),
                    selected: meeting.sources.iter().map(|one| one.id.clone()).collect(),
                })
            }
            PlannerCommand::Select {
                id,
                version,
                sources,
            } => {
                let reply = self.update(id, version, |meeting| {
                    let chosen = choices().into_iter();
                    let chosen =
                        chosen.filter(|one| sources.iter().any(|source| source.id == one.id));
                    meeting.sources = chosen
                        .map(|one| MeetingSource {
                            id: one.id,
                            label: one.title,
                        })
                        .collect();
                });
                match reply {
                    Reply::Meeting(meeting) => saved(meeting),
                    other => return Some(other),
                }
            }
            PlannerCommand::Brief { id, .. } => PlannerResult::Asked {
                ticket: self.wait(Of::Brief(id)),
            },
            PlannerCommand::Find { query } => {
                let query = query.to_lowercase();
                let holds = |meeting: &&Meeting| {
                    let brief = meeting.preparation.as_ref();
                    brief.is_some_and(|text| text.to_lowercase().contains(&query))
                };
                let found = self.meetings.iter().filter(holds);
                PlannerResult::Found(found.map(|meeting| meeting.id).collect())
            }
            PlannerCommand::FollowUp { suggestion, task } => {
                let one = self
                    .suggestions
                    .iter()
                    .find(|one| one.id == suggestion)?
                    .clone();
                saved(self.settle(&one, task)?)
            }
            PlannerCommand::RemoveRecording { meeting, clip } => {
                let clips = self.clips.get_mut(&meeting)?;
                clips.retain(|one| one.id != clip);
                PlannerResult::Done
            }
            _ => return None,
        };
        Some(Reply::Planner(result))
    }

    /// A follow-up went to a task.
    fn settle(&mut self, one: &TaskSuggestion, task: u64) -> Option<Meeting> {
        self.suggestions.retain(|other| other.id != one.id);
        let meeting = self.meeting(one.meeting)?;
        meeting.version += 1;
        let recap = meeting.recap.as_mut()?;
        recap.follow_ups.retain(|text| *text != one.text);
        recap.added.push(AddedFollowUp {
            text: one.text.clone(),
            task,
        });
        Some(meeting.clone())
    }

    fn audio(&mut self, id: u64) -> Reply {
        let mut none = Vec::new();
        let kept = self.clips.get_mut(&id).unwrap_or(&mut none);
        let local = self.computer.look(id, kept, &SAID.join("\n"));
        if let Some((clip, part)) = &mut self.online
            && let Some(one) = kept.iter_mut().find(|one| one.id == *clip)
        {
            *part += 20;
            one.online = (*part < 100).then_some(*part);
            one.transcribing = one.online.is_some();
            if one.online.is_none() {
                one.transcript = Some(day(0));
                one.pages = 3;
                self.online = None;
            }
        }
        let mut clips = kept.clone();
        let sound = self.sound.as_mut().filter(|sound| sound.meeting == id);
        let mut said = None;
        if let Some(sound) = &sound {
            let lines = SAID.iter().take(sound.polls / 2);
            said = sound
                .live
                .then(|| lines.copied().collect::<Vec<_>>().join("\n"));
        }
        let (capturing, paused) = sound
            .as_ref()
            .map_or((false, false), |one| (true, one.paused));
        if let Some(sound) = sound.filter(|sound| !sound.paused) {
            sound.polls += 1;
        }
        clips.sort_by_key(|clip| clip.id);
        let long = self.long;
        let room = capturing.then_some(RecordingRoom {
            seconds: if long { 700 } else { 57_600 },
            disk: long,
            hour: HOUR,
        });
        Reply::MeetingAudio(MeetingAudio {
            available: true,
            local_transcription: Some(local.lacks.is_none()),
            local: Some(local),
            capturing,
            paused,
            can_control: true,
            clips,
            live_transcript: said,
            playing: self.plays.map(|(clip, _)| clip),
            playing_at: self.plays.map(|(_, at)| at),
            can_stop_playback: self.plays.is_some(),
            room,
            ..Default::default()
        })
    }

    fn stop(&mut self, id: u64) -> Reply {
        if let Some(sound) = self.sound.take() {
            let clip = MeetingClip {
                id: self.number(),
                seconds: if self.long { 29_640 } else { 25 },
                transcript: sound.live.then(|| SAID.join("\n")),
                live_caption: sound.live,
                size: if self.long {
                    HOUR / 60 * 494
                } else {
                    2_400_808
                },
                ..Default::default()
            };
            self.clips.entry(sound.meeting).or_default().push(clip);
            if self.alone && !sound.live {
                self.computer.recorded(sound.meeting);
            }
        }
        self.audio(id)
    }

    fn collect(&mut self, ticket: u64) -> Option<Reply> {
        if !self.due(ticket)? {
            return Some(Reply::GeniPending);
        }
        let text = match self.waits.remove(&ticket)?.of {
            Of::Brief(id) => {
                let meeting = self.meeting(id)?;
                meeting.version += 1;
                meeting.preparation = Some(BRIEF.into());
                meeting.preparation_current = true;
                // Each new brief needs its own decision.
                meeting.stop_sharing();
                BRIEF
            }
            Of::Question(id, asked) => {
                let reply = if asked.contains("Follow-ups") {
                    RECAP
                } else {
                    ANSWER
                };
                let message = |user, text: &str| GeniChatMessage {
                    user,
                    text: text.into(),
                };
                let meeting = self.meeting(id)?;
                meeting.geni_history.push(message(true, &asked));
                meeting.geni_history.push(message(false, reply));
                reply
            }
            Of::Change(_) => return None,
        };
        Some(Reply::GeniAnswer(GeniResponse {
            text: text.into(),
            screen: None,
            work: None,
        }))
    }

    fn list(&self) -> Reply {
        let rows = self.meetings.iter().map(|meeting| {
            let mut row = meeting.clone();
            row.holds = Some(Holds {
                brief: meeting.preparation.is_some(),
                recap: meeting.recap.is_some(),
                chat: !meeting.geni_history.is_empty(),
            });
            row.preparation = None;
            row.recap = None;
            row.geni_history.clear();
            row
        });
        Reply::Meetings(rows.collect())
    }

    fn act(&mut self, now: i64, action: Action) -> Option<Reply> {
        Some(match action {
            Action::Meetings => self.list(),
            Action::Meeting { id } => Reply::Meeting(self.meeting(id)?.clone()),
            Action::Planner { command } => self.plan(now, command)?,
            Action::SaveMeeting {
                id: None,
                title,
                starts_at,
                calendar,
                ..
            } => {
                let mut events = self.meetings.iter();
                let there = |one: &&Meeting| calendar.is_some() && one.calendar == calendar;
                if let Some(meeting) = events.find(there) {
                    return Some(Reply::Meeting(meeting.clone()));
                }
                // The event has its title and its time in the report.
                let title = match &calendar {
                    Some(link) => link.event.clone(),
                    None => title,
                };
                let meeting = self.save(title, starts_at);
                meeting.calendar = calendar;
                Reply::Meeting(meeting.clone())
            }
            Action::ShareMeetingPreparation {
                id,
                version,
                share,
                text,
            } => self.update(id, version, |meeting| {
                meeting.share_preparation = share;
                meeting.shared_text = text.filter(|_| share);
            }),
            Action::AllowDevicePreparation { id, version, allow } => {
                self.update(id, version, |meeting| meeting.device_preparation = allow)
            }
            Action::MeetingAudio { id } => self.audio(id),
            Action::StartMeetingCapture { id, live, .. } => {
                self.sound = Some(Sound {
                    meeting: id,
                    live,
                    paused: false,
                    polls: 0,
                });
                self.audio(id)
            }
            Action::PauseMeetingCapture { id, paused } => {
                self.sound.as_mut()?.paused = paused;
                self.audio(id)
            }
            Action::StopMeetingCapture { id } => self.stop(id),
            Action::TranscribeMeetingClip { id, clip } if self.long => {
                self.online = Some((clip, 0));
                self.audio(id)
            }
            Action::MeetingTranscriptPage { page, .. } => {
                Reply::MeetingTranscriptPage(TranscriptPage {
                    text: day(page),
                    page,
                    pages: 3,
                })
            }
            Action::PlayMeetingClip { id, clip, from } => {
                self.plays = Some((clip, from));
                self.audio(id)
            }
            Action::StopMeetingPlayback { id } => {
                self.plays = None;
                self.audio(id)
            }
            Action::TranscribeMeetingClip { id, clip } => {
                let mut clips = self.clips.get_mut(&id)?.iter_mut();
                let one = clips.find(|one| one.id == clip)?;
                one.transcript = Some(SAID.join("\n"));
                self.audio(id)
            }
            Action::MeetingTranscript { id, command } => {
                self.computer.act(id, command);
                self.audio(id)
            }
            Action::AskMeetingGeni { id, text, .. } => {
                Reply::GeniTicket(self.wait(Of::Question(id, text)))
            }
            Action::GeniAnswer { ticket } if ticket > FIRST => self.collect(ticket)?,
            Action::SaveMeetingRecap {
                id,
                version,
                text,
                follow_ups,
            } => {
                let title = self.meeting(id)?.title.clone();
                for text in &follow_ups {
                    let one = TaskSuggestion {
                        id: self.number(),
                        meeting: id,
                        meeting_title: title.clone(),
                        text: text.clone(),
                        account: None,
                    };
                    self.suggestions.push(one);
                }
                self.update(id, version, |meeting| {
                    meeting.recap = Some(MeetingRecap {
                        text,
                        at: now,
                        follow_ups,
                        added: Vec::new(),
                    });
                })
            }
            Action::TaskSuggestions => Reply::TaskSuggestions(self.suggestions.clone()),
            Action::ResolveTaskSuggestion { id, add } => {
                let one = self.suggestions.iter().find(|one| one.id == id)?.clone();
                let task = add.then(|| Task {
                    id: self.number(),
                    version: 1,
                    title: one.text.clone(),
                    notes: String::new(),
                    done: false,
                    updated_at: Some(now),
                    sessions: Vec::new(),
                    links_version: None,
                    account: Default::default(),
                });
                if let Some(task) = &task {
                    self.tasks.push(task.clone());
                    self.settle(&one, task.id);
                }
                Reply::TaskSuggestionResolved { task }
            }
            Action::Calls {
                command: CallCommand::List,
            } => Reply::Calls(CallResult::List(CallList::default())),
            Action::GeniConnections { .. } if self.alone => Reply::GeniConnections(View {
                at: "1".into(),
                rows: Vec::new(),
                routes: Vec::new(),
                check: None,
                models: None,
                space: None,
            }),
            Action::GeniConnections { .. } => Reply::GeniConnections(View {
                at: "1".into(),
                rows: vec![Row {
                    source: Source::Connection("openai-work".into()),
                    name: "Work".into(),
                    service: Some(Account::OpenAi),
                    local: false,
                    address: None,
                    model: Some("GPT-5.4".into()),
                    state: if self.refused {
                        Standing::KeyRefused
                    } else {
                        Standing::Connected
                    },
                    default: true,
                    spaces: Vec::new(),
                }],
                routes: Vec::new(),
                check: None,
                models: None,
                space: None,
            }),
            _ => return None,
        })
    }
}

/// Comes before the answers that all areas share.
pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    let now = work.now;
    if !work.calendar.full {
        return None;
    }
    match name {
        "geni_connection" if work.calendar.alone => {
            let data = json!({"available": true, "memory": true, "history": true});
            Some(json!({"result": "geni_connection", "data": data}))
        }
        "geni_connection" => {
            let data = json!({
                "available": true, "memory": true, "history": true, "model": "GPT-5.4",
                "chat_model": {"id": "GPT-5.4"}, "context": "tour",
            });
            Some(json!({"result": "geni_connection", "data": data}))
        }
        "tasks" => {
            let mut tasks = work.tasks();
            let more = work.calendar.tasks.iter().map(|task| json!(task));
            tasks.as_array_mut()?.extend(more);
            Some(json!({"result": "tasks", "data": tasks}))
        }
        _ => {
            let action = serde_json::from_value(action.clone()).ok()?;
            let reply = work.calendar.act(now, action)?;
            serde_json::to_value(reply).ok()
        }
    }
}
