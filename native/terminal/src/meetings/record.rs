//! What this computer keeps of a meeting that is over. The recap can reach
//! others, and the questions and the notes stay here.
use super::{Dialog, Preparation, live::RECAP, words};
use crate::services::{ServiceDestination, ServicePanel};
use eframe::egui;
use togle_native_terminal::{
    pages::live::{LiveSession, Record, RecordAction, SessionsAction, live_sessions, show_record},
    theme::palette,
    view,
};
use togle_session::{Meeting, MeetingAudio};

/// A meeting that left something on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Followed {
    pub meeting: u64,
    pub title: String,
    /// When it was, in seconds.
    pub at: Option<i64>,
}

/// Questions with their answers, without the one that asks for the recap.
pub(super) fn questions(meeting: &Meeting) -> Vec<(String, String)> {
    let mut all = Vec::new();
    let mut asked: Option<&str> = None;
    for message in &meeting.geni_history {
        if message.user {
            asked = Some(&message.text);
        } else if let Some(question) = asked.take()
            && question != RECAP
        {
            all.push((question.to_owned(), message.text.clone()));
        }
    }
    all
}

/// "Recorded on this computer · 1m 34s"
fn about(audio: Option<&MeetingAudio>) -> String {
    let clips = audio.map_or(&[][..], |audio| &audio.clips);
    let seconds: u32 = clips.iter().map(|clip| clip.seconds).sum();
    let captions = clips.iter().any(|clip| clip.live_caption);
    let who = if captions { "OpenAI" } else { "Recording" };
    if seconds == 0 {
        "Finished".into()
    } else if seconds < 3_600 {
        format!("{who} · Finished · {}m {}s", seconds / 60, seconds % 60)
    } else {
        let minutes = seconds / 60;
        format!("{who} · Finished · {}h {}m", minutes / 60, minutes % 60)
    }
}

impl Preparation {
    /// The meetings that are over and left something here, the last one first.
    pub(crate) fn followed(&self) -> Vec<Followed> {
        let over = self.meetings.iter().filter(|meeting| {
            let called = self
                .calls
                .iter()
                .any(|call| call.meeting == Some(meeting.id));
            !self.live.runs(meeting.id) && (meeting.holds().recap || called)
        });
        let mut all: Vec<_> = over
            .map(|meeting| Followed {
                meeting: meeting.id,
                title: meeting.title.clone(),
                at: meeting.starts_at,
            })
            .collect();
        all.sort_by_key(|one| std::cmp::Reverse((one.at, one.meeting)));
        all
    }

    /// Shows what this computer keeps of a meeting.
    pub(crate) fn open_record(&mut self, id: u64) {
        self.read(Some(id));
        self.dialog = Some(Dialog::Record(id));
    }

    pub(super) fn show_records(
        &mut self,
        ctx: &egui::Context,
        calendar: &mut ServicePanel,
    ) -> Option<Dialog> {
        let clock = calendar.calendars().clock;
        let all = self.followed();
        let rows: Vec<_> = all
            .iter()
            .map(|one| LiveSession {
                title: one.title.clone(),
                about: match one.at {
                    Some(at) => format!(
                        "{} · {}",
                        words::date(clock.day(at), &clock),
                        clock.time(at)
                    ),
                    None => "Without a time".into(),
                },
            })
            .collect();
        let p = palette(&ctx.style().visuals);
        let id = egui::Id::new("meeting-records");
        let seen = view::dialog(ctx, id, view::narrow(ctx), live_sessions(p, &rows));
        match seen.actions.first() {
            None => Some(Dialog::Records),
            Some(SessionsAction::Close) => None,
            Some(SessionsAction::Open(at)) => {
                let id = all.get(*at)?.meeting;
                self.read(Some(id));
                Some(Dialog::Record(id))
            }
        }
    }

    pub(super) fn show_record(
        &mut self,
        ctx: &egui::Context,
        id: u64,
    ) -> (Option<Dialog>, Option<ServiceDestination>) {
        let notes = self.notes.of(id).trim().to_owned();
        let Some(meeting) = self.meeting(id) else {
            return (None, None);
        };
        let audio = self.audio.as_ref().filter(|(of, _)| *of == id);
        let recap = meeting.recap.as_ref();
        let page = Record {
            title: meeting.title.clone(),
            about: about(audio.map(|(_, audio)| audio)),
            recap: recap.map_or_else(Vec::new, |recap| {
                let tasks = recap.follow_ups.iter();
                let tasks = tasks.chain(recap.added.iter().map(|row| &row.text));
                std::iter::once(&recap.text).chain(tasks).cloned().collect()
            }),
            questions: questions(meeting),
            notes: (!notes.is_empty()).then_some(notes),
            event: true,
        };
        match show_record(ctx, &page).actions.first() {
            None => (Some(Dialog::Record(id)), None),
            Some(RecordAction::Close) => (None, None),
            Some(RecordAction::All) => (Some(Dialog::Records), None),
            Some(RecordAction::Calendar) => {
                self.select(id);
                (None, Some(ServiceDestination::Calendar))
            }
        }
    }
}
