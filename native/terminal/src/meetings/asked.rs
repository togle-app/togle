//! A meeting that a message asks for. The Inbox offers times for it from the
//! calendars, and the invitation starts from what the message says.
use super::{
    Around, Dialog, Preparation,
    agenda::{Entry, busy},
    detail::faces,
    finder::{Found, moment},
    plan::{self, Plan},
    words,
};
use crate::services::{Asked, ListedCalendar, Offered, ServicePanel, Source};
use chrono::Days;
use eframe::egui;
use togle_native_host::Client;
use togle_native_terminal::pages::{
    calendar::times::{free, heading},
    inbox::{Times, TimesState},
};
use togle_session::{
    AgentProfile, Meeting,
    planner::{USUAL_MINUTES, agenda::Clock},
};

/// The meeting on the calendar that answers a request.
pub(super) fn answer<'a>(meetings: &'a [Meeting], request: &str) -> Option<&'a Meeting> {
    meetings
        .iter()
        .find(|one| !one.cancelled && one.request.as_deref() == Some(request))
}

/// The card under the letter.
fn card(
    asked: &Asked,
    listed: &[ListedCalendar],
    all: &[Entry],
    meetings: &[Meeting],
    clock: &Clock,
) -> Offered {
    let direct: Vec<_> = listed
        .iter()
        .filter(|row| matches!(row.source, Source::Direct(_)))
        .collect();
    let request = &asked.request;
    let (mut starts, mut meeting) = (Vec::new(), None);
    let state = if let Some(one) = answer(meetings, &request.id) {
        meeting = Some(one.id);
        let when = one.starts_at.map(|start| {
            let day = words::short_date(clock.day(start));
            format!("{day} · {}", words::range(clock, start, one.length()))
        });
        TimesState::Sent {
            title: if one.guests.is_empty() {
                "Meeting saved".into()
            } else {
                "Invite sent".into()
            },
            words: when.unwrap_or_default(),
        }
    } else if direct.is_empty() {
        TimesState::Blocked {
            title: "Find a time for this meeting".into(),
            words: "Connect a Google or Outlook calendar to check availability and send the invitation. The request stays here.".into(),
            fix: "Connect calendar".into(),
        }
    } else if let Some(trouble) = direct[0]
        .trouble
        .clone()
        .filter(|_| direct.iter().all(|row| row.trouble.is_some()))
    {
        TimesState::Blocked {
            title: trouble,
            words: "Reconnect your calendar to check availability. The request stays here.".into(),
            fix: "Check calendar".into(),
        }
    } else {
        let minutes = request.minutes.unwrap_or(USUAL_MINUTES);
        let (day, free) = free(request, &busy(all, clock), clock);
        starts = free;
        let picked = starts.iter().position(|at| Some(*at) == asked.chosen);
        let own = direct.iter().find(|row| row.place.contains('@'));
        let missing = listed.iter().filter(|row| row.trouble.is_some());
        TimesState::Offered {
            title: heading(day, &starts, clock),
            when: vec![
                day.format("%A, %b %-d").to_string(),
                words::length(minutes),
                format!("{} time", words::place(clock)),
            ],
            problems: missing
                .map(|row| format!("{} availability is missing.", row.account))
                .collect(),
            slots: starts
                .iter()
                .map(|at| words::range(clock, *at, minutes))
                .collect(),
            chosen: picked.or((!starts.is_empty()).then_some(0)),
            people: faces(own.map(|row| row.place.as_str()), &request.guests),
        }
    };
    let hint = if direct.is_empty() {
        "From this email"
    } else {
        "Calendar"
    };
    Offered {
        times: Times {
            hint: hint.into(),
            state,
        },
        starts,
        meeting,
    }
}

impl Preparation {
    /// The card for the letter that is open. A host that can't make the
    /// invitation gets none.
    pub(crate) fn offer(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        calendar: &mut ServicePanel,
        workers: &[&AgentProfile],
        asked: &Asked,
    ) -> Option<Offered> {
        self.refresh(ctx, client);
        calendar.refresh_calendar(ctx, client);
        if !client.supports_meeting_requests() || !self.able.planner {
            return None;
        }
        let around = Around {
            workers,
            ..Around::default()
        };
        let board = self.board(calendar, &around);
        Some(card(
            asked,
            &board.listed,
            &board.all,
            &self.meetings,
            &board.clock,
        ))
    }

    /// Opens a new meeting at a time that is free: days from today, the start
    /// in minutes from midnight and the length.
    pub(crate) fn plan_at(
        &mut self,
        calendar: &mut ServicePanel,
        workers: &[&AgentProfile],
        (day, at, minutes): (u32, u32, u32),
        account: Option<&str>,
    ) {
        let around = Around {
            workers,
            ..Around::default()
        };
        let board = self.board(calendar, &around);
        let clock = &board.clock;
        let day = clock.today() + Days::new(u64::from(day));
        let Some(start) = moment(clock, day, at) else {
            return;
        };
        let found = Found {
            start,
            minutes,
            guests: Vec::new(),
        };
        let keeper = plan::home(&board.listed, account);
        let plan = Plan::found(found, keeper, clock);
        self.error = None;
        self.dialog = Some(Dialog::Invite(Box::new(plan)));
    }

    /// Opens the invitation with what the message says. `more` shows all the
    /// times of the day.
    pub(crate) fn invite(
        &mut self,
        calendar: &mut ServicePanel,
        workers: &[&AgentProfile],
        asked: &Asked,
        more: bool,
    ) {
        let around = Around {
            workers,
            ..Around::default()
        };
        let board = self.board(calendar, &around);
        let keeper = plan::home(&board.listed, None);
        let taken = busy(&board.all, &board.clock);
        let plan = Plan::asked(asked, keeper, &taken, more, &board.clock);
        self.error = None;
        self.dialog = Some(Dialog::Invite(Box::new(plan)));
    }
}
