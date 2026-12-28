//! The calendar of the phone: the page of the design with what paired
//! computers share. Only the selection and the filters stay here. Meetings,
//! briefs and permissions always come from the current report of a computer.
mod invite;

use super::projects::Sharing;
use eframe::egui::{self, Ui};
pub(super) use invite::{Offered, withheld};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};
use togle_native_reach::{ProjectEvent, ProjectPrepare};
use togle_native_terminal::{
    pages::calendar::{
        self as design, Account, Calendar as Shown, CalendarAction, CalendarField, CalendarText,
        Card, Connection, Connections, ConnectionsAction, Day, Fact, Form, Hours, Meeting,
        MeetingAction, Room, Row, Running, Section, SharedBrief, Trouble, connections, times,
    },
    pages::inbox::TimesAction,
    theme::palette,
    ui::{
        agenda::chrono::{self, Datelike, Days, Local, NaiveDate, Timelike},
        assistant::setup::Suggestion,
        group::{Calendar, CalendarKey, Event, EventKey},
    },
    view::{self, account_color, face_of, initials},
};
use togle_session::group_reports::{Page, Preparation};
use togle_session::planner::{
    Keeper, MeetingRequest,
    phone::{DeviceMeetingChange, DeviceMeetingChanged, calendar_number},
};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Effect {
    Setup(Suggestion),
    /// Shows when the calendars were checked.
    Status,
    Prepare(String, Preparation),
    /// Words for Geni.
    Ask(String),
    /// Opens Geni.
    Geni,
    /// Opens Geni on the whole calendar.
    Manage,
    /// A change that someone confirmed on its review, or a question about it.
    Change(String, DeviceMeetingChange),
    /// The letter on that computer that asked for this meeting.
    Source(String, String),
    /// Shows the Calendar.
    Calendar,
}

/// How long a request for a brief waits for the phone to be free.
const WAIT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct Agenda {
    requested: Option<(Preparation, Instant)>,
    notice: Option<String>,
    /// The week shows, not one day.
    week: bool,
    /// The chosen day. None is today.
    day: Option<NaiveDate>,
    search: bool,
    typed: CalendarText,
    /// The list of calendars to show or hide.
    calendars: bool,
    /// The one calendar that shows. None shows all of them.
    scope: Option<CalendarKey>,
    hidden: BTreeSet<CalendarKey>,
    selected: Option<EventKey>,
    /// The invitation that someone writes.
    writing: Option<Box<invite::Writing>>,
    /// A saved meeting to show once its computer lists it: the computer and
    /// the key.
    arriving: Option<(String, String)>,
    /// The meetings that this phone sent invitations for.
    sent: BTreeSet<(String, String)>,
    /// The time that someone chose on the card of a letter, by request.
    picked: BTreeMap<String, i64>,
}

fn name(event: &ProjectEvent) -> &str {
    event
        .source
        .strip_prefix("Calendar · ")
        .unwrap_or(&event.source)
}

fn day(event: &ProjectEvent) -> Option<NaiveDate> {
    event.day.parse().ok()
}

fn monday(day: NaiveDate) -> NaiveDate {
    let back = u64::from(day.weekday().num_days_from_monday());
    day.checked_sub_days(Days::new(back)).unwrap_or(day)
}

fn later(day: NaiveDate, days: u64) -> NaiveDate {
    day.checked_add_days(Days::new(days)).unwrap_or(day)
}

/// "11:00" and "AM".
fn halves(time: &str) -> [String; 2] {
    match time.split_once(' ') {
        Some((time, half)) => [time.to_owned(), half.to_owned()],
        None => [time.to_owned(), String::new()],
    }
}

/// "11:00 – 11:45 AM", from the start and the length of an event.
fn range(event: &ProjectEvent) -> Option<String> {
    let start = chrono::DateTime::from_timestamp(event.start?, 0)?.with_timezone(&Local);
    let time = |at: chrono::DateTime<Local>| {
        let (afternoon, hour) = at.hour12();
        let half = if afternoon { "PM" } else { "AM" };
        (format!("{hour}:{:02}", at.minute()), half)
    };
    let (from, half) = time(start);
    let Some(minutes) = event.minutes.filter(|minutes| *minutes > 0) else {
        return Some(format!("{from} {half}"));
    };
    let end = start + chrono::Duration::minutes(minutes.try_into().ok()?);
    let (to, other) = time(end);
    Some(if half == other {
        format!("{from} – {to} {half}")
    } else {
        format!("{from} {half} – {to} {other}")
    })
}

/// What someone reads about an event below its title.
fn state(event: &ProjectEvent) -> Option<&'static str> {
    if event.preparation.is_some() {
        Some("Brief ready")
    } else if event.prepare.as_ref().is_some_and(|state| state.working) {
        Some("Preparing…")
    } else {
        None
    }
}

/// A phone learns that its computer listens to a meeting and nothing else.
fn running(event: &ProjectEvent, host: &str) -> Running {
    if event.live {
        Running::Elsewhere(format!("Meeting in progress on {host}."))
    } else {
        Running::Nothing
    }
}

/// The brief of a meeting as this phone sees it, and how to ask for one.
fn brief(
    event: &ProjectEvent,
    owner: &str,
    can_prepare: bool,
    asking: bool,
    notice: Option<&str>,
) -> SharedBrief {
    let action = event.prepare.as_ref();
    let (title, text) = if let Some(text) = &event.preparation {
        ("Shared brief".to_owned(), text.clone())
    } else if action.is_some_and(|action| action.ready_for_review) {
        (
            format!("Brief ready on {owner}"),
            format!("The owner can review and share an excerpt from {owner}."),
        )
    } else {
        (
            "Meeting prep".to_owned(),
            format!("The saved meeting and its sources stay on {owner}."),
        )
    };
    let busy = asking || action.is_some_and(|action| action.working);
    let asks = action.and_then(ProjectPrepare::target).is_some();
    let request = if busy {
        Some("Preparing…")
    } else if asks && title != "Meeting prep" {
        Some("Request new brief")
    } else {
        asks.then_some("Request brief")
    };
    let failed = action.is_some_and(|action| action.failed);
    let note = if let Some(words) = notice {
        Some(words.to_owned())
    } else if busy {
        Some(format!("Preparing on {owner}."))
    } else if failed {
        Some(format!("{owner} couldn’t finish preparation."))
    } else if !can_prepare {
        Some(format!(
            "Enable brief requests on {owner} to prepare this meeting from your phone."
        ))
    } else if event.preparation.is_some() && request.is_some() {
        Some("A new request hides this excerpt until the owner shares again.".to_owned())
    } else {
        None
    };
    SharedBrief {
        title,
        text,
        request: request.map(str::to_owned),
        ready: can_prepare && !busy,
        note,
    }
}

impl Agenda {
    pub(super) fn clear_selection(&mut self) {
        self.selected = None;
        self.notice = None;
        self.requested = None;
    }

    /// Someone went to another page or another app. The invitation that they
    /// write waits for them, also while its computer still has to answer.
    pub(super) fn leave(&mut self) {
        *self = Self {
            writing: self.writing.take(),
            picked: std::mem::take(&mut self.picked),
            sent: std::mem::take(&mut self.sent),
            ..Self::default()
        };
    }

    pub(super) fn has_selection(&self) -> bool {
        self.selected.is_some()
    }

    /// Shows a meeting that another page names, while a computer reports it.
    pub(super) fn open(&mut self, meeting: EventKey) {
        self.clear_selection();
        self.calendars = false;
        self.selected = Some(meeting);
    }

    pub(super) fn preparation_error(&mut self, error: String) {
        self.notice = Some(error);
    }

    #[cfg(any(target_os = "android", test))]
    pub(super) fn has_input(&self) -> bool {
        !self.typed.query.is_empty() || self.requested.is_some() || self.writing.is_some()
    }

    /// The back key leaves the review first, then the invitation. That asks
    /// before typed words are lost.
    pub(super) fn takes_back(&mut self, ctx: &egui::Context) {
        if let Some(writing) = &mut self.writing
            && togle_native_terminal::ui::take_back(ctx)
            && !writing.back()
        {
            self.writing = None;
        }
    }

    /// Shows the invitation over the page. `ready` says that the phone is free
    /// and what it knows of the calendars is current.
    pub(super) fn dialog(
        &mut self,
        ctx: &egui::Context,
        report: &Calendar<'_>,
        ready: bool,
    ) -> Option<Effect> {
        let writing = self.writing.as_mut()?;
        let clock = times::here();
        match writing.show(ctx, report, &clock) {
            invite::Seen::Stays => {}
            invite::Seen::Closes => {
                self.writing = None;
                return None;
            }
            invite::Seen::Shows(host, key) => {
                self.writing = None;
                self.arriving = Some((host, key));
                return Some(Effect::Calendar);
            }
        }
        if writing.waits() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        let due = writing.due(report, ready, &clock);
        due.map(|(host, change)| Effect::Change(host, change))
    }

    /// What a computer said about a change.
    pub(super) fn answered(&mut self, host: &str, result: DeviceMeetingChanged) -> Option<Effect> {
        let writing = self.writing.as_mut()?;
        let key = writing.answered(host, result)?;
        let meeting = (writing.host().to_owned(), key);
        if writing.invites() {
            self.sent.insert(meeting.clone());
        }
        let letter = writing.answers_letter();
        self.writing = None;
        self.arriving = Some(meeting);
        letter.then_some(Effect::Calendar)
    }

    /// The connection closed while a change was on its way.
    pub(super) fn change_lost(&mut self) {
        if let Some(writing) = &mut self.writing {
            writing.lost();
        }
    }

    /// The card for a letter that asks for a meeting.
    pub(super) fn offer(
        &self,
        report: &Calendar<'_>,
        host: &str,
        request: &MeetingRequest,
    ) -> Option<Offered> {
        let picked = self.picked.get(&request.id).copied();
        invite::card(report, host, request, picked, &times::here())
    }

    /// Takes what someone did on the card of a letter. True when the Calendar
    /// has to show.
    pub(super) fn letter(
        &mut self,
        report: &Calendar<'_>,
        host: &str,
        subject: &str,
        request: &MeetingRequest,
        action: TimesAction,
    ) -> bool {
        let Some(card) = self.offer(report, host, request) else {
            return false;
        };
        let more = matches!(action, TimesAction::More) || card.starts.is_empty();
        match action {
            TimesAction::Slot(at) => {
                if let Some(start) = card.starts.get(at) {
                    self.picked.insert(request.id.clone(), *start);
                }
            }
            TimesAction::Review | TimesAction::More => {
                let chosen = self.picked.get(&request.id).copied();
                let clock = times::here();
                let writing =
                    invite::Writing::asked(report, host, subject, request, chosen, more, &clock);
                self.writing = writing.map(Box::new);
            }
            TimesAction::Fix => return true,
            TimesAction::Open => {
                if let Some(key) = card.meeting {
                    self.arriving = Some((host.to_owned(), key));
                    return true;
                }
            }
        }
        false
    }

    /// Opens the form of a new meeting about a letter with this subject.
    pub(super) fn write_about(&mut self, report: &Calendar<'_>, subject: &str) {
        let writing = invite::Writing::about(report, subject, &times::here());
        self.writing = writing.map(Box::new);
    }

    fn visible(&self, row: &Event<'_>) -> bool {
        let id = row.calendar();
        !id.as_ref().is_some_and(|id| self.hidden.contains(id))
            && self
                .scope
                .as_ref()
                .is_none_or(|one| id.as_ref() == Some(one))
    }

    /// The events that show, around this day. A search looks through all of
    /// them.
    fn rows<'a, 'b>(&self, report: &'a Calendar<'b>, today: NaiveDate) -> Vec<&'a Event<'b>> {
        let query = self.typed.query.trim().to_lowercase();
        let chosen = self.day.unwrap_or(today);
        let week = monday(chosen);
        report
            .items
            .iter()
            .filter(|row| {
                let event = &row.data;
                if !self.visible(row) {
                    return false;
                }
                if query.is_empty() {
                    // An event without a day stays in every view.
                    return day(event).is_none_or(|day| {
                        if self.week {
                            monday(day) == week
                        } else {
                            day == chosen
                        }
                    });
                }
                [
                    event.title.as_str(),
                    event.source.as_str(),
                    event.when.as_str(),
                    row.host.name,
                ]
                .into_iter()
                .any(|value| value.to_lowercase().contains(&query))
                    || event
                        .preparation
                        .as_ref()
                        .is_some_and(|text| text.to_lowercase().contains(&query))
            })
            .collect()
    }

    /// The calendars of the report, with their names.
    fn sources(report: &Calendar<'_>) -> BTreeMap<CalendarKey, String> {
        report
            .items
            .iter()
            .filter_map(|row| {
                let label = if report.sources > 1 {
                    format!("{} · {}", name(&row.data), row.host.name)
                } else {
                    name(&row.data).to_owned()
                };
                Some((row.calendar()?, label))
            })
            .collect()
    }

    fn account(ui: &Ui, row: &Event<'_>, sources: &BTreeMap<CalendarKey, String>) -> Account {
        let id = row.calendar();
        let words = id.as_ref().and_then(|id| sources.get(id));
        Account {
            name: words.map_or_else(|| name(&row.data).to_owned(), Clone::clone),
            color: account_color(palette(ui.visuals()), name(&row.data)),
        }
    }

    fn meeting(
        &self,
        ui: &Ui,
        row: &Event<'_>,
        zone: &str,
        sources: &BTreeMap<CalendarKey, String>,
    ) -> Meeting {
        let event = &row.data;
        let date = day(event);
        let change = event.change.as_ref();
        let when = match range(event) {
            Some(range) if zone.is_empty() => range,
            Some(range) => format!("{range} · {zone}"),
            None => event.when.clone(),
        };
        Meeting {
            account: Self::account(ui, row, sources),
            stamp: date.map_or_else(Default::default, |date| {
                [date.format("%b").to_string(), date.day().to_string()]
            }),
            title: event.title.clone(),
            date: date.map_or_else(
                || event.when.clone(),
                |date| date.format("%A, %B %-d").to_string(),
            ),
            facts: [
                Fact::When(when),
                Fact::Calendar(format!("{} · {}", name(event), row.host.name)),
            ]
            .into_iter()
            .chain(change.and_then(|change| people(&change.guests)))
            .collect(),
            sent: self.sent_to(row).then(|| "Invite sent".to_owned()),
            note: change
                .and_then(|change| change.agenda.as_deref())
                .map(|agenda| match agenda.trim() {
                    "" => "No agenda added.".to_owned(),
                    words => words.to_owned(),
                }),
            edit: change.map(|_| Ok(())),
            start: None,
            source: change
                .filter(|change| change.request.is_some())
                .map(|_| "Source email".to_owned()),
            running: running(event, row.host.name),
            // A computer prepares only the meetings of the calendars that its
            // agents read.
            cards: (!connected(event))
                .then(|| {
                    Card::Shared(brief(
                        event,
                        row.host.name,
                        row.host.preparation,
                        self.requested.is_some(),
                        self.notice.as_deref(),
                    ))
                })
                .into_iter()
                .collect(),
            shared: None,
            notes: None,
            more: Vec::new(),
            offers: Vec::new(),
        }
    }

    fn sent_to(&self, row: &Event<'_>) -> bool {
        let key = row.data.key.clone().unwrap_or_default();
        self.sent.contains(&(row.host.id.to_owned(), key))
    }

    /// The page as this phone shows it now. `keys` get the events that a row
    /// opens, by the number of the row.
    fn page(
        &self,
        ui: &Ui,
        report: &Calendar<'_>,
        today: NaiveDate,
        shared: Sharing,
        offer_setup: bool,
        keys: &mut Vec<EventKey>,
    ) -> Shown {
        let sources = Self::sources(report);
        let chosen = self.day.unwrap_or(today);
        let week = monday(chosen);
        let days: Vec<_> = (0..7).map(|at| later(week, at)).collect();
        let selected = self.selected.as_ref().and_then(|key| key.resolve(report));
        let mut sections: Vec<Section> = Vec::new();
        let mut last = None;
        for row in self.rows(report, today) {
            let date = day(&row.data);
            let title = match date {
                None => "Upcoming".to_owned(),
                Some(date) if date == today => "Today".to_owned(),
                Some(date) if date == later(today, 1) => "Tomorrow".to_owned(),
                Some(date) => date.format("%a, %b %-d").to_string(),
            };
            if last.as_ref() != Some(&title) {
                last = Some(title.clone());
                sections.push(Section {
                    title,
                    rows: Vec::new(),
                });
            }
            let at = keys.len();
            keys.push(EventKey::for_event(row.host.id, &row.data));
            let account = Self::account(ui, row, &sources);
            let minutes = row.data.minutes.filter(|minutes| *minutes > 0);
            let section = sections.last_mut().expect("it was just added");
            section.rows.push(Row {
                at,
                time: halves(&row.data.time),
                title: row.data.title.clone(),
                rule: account.color,
                account,
                length: minutes.map_or_else(String::new, |minutes| format!("{minutes} min")),
                state: state(&row.data).map(|words| (palette(ui.visuals()).ok, words.to_owned())),
                chosen: false,
            });
        }
        let all = |date: NaiveDate| {
            let mut items = report.items.iter().filter(|row| self.visible(row));
            items.any(|row| day(&row.data) == Some(date))
        };
        let scope = self.scope.as_ref().and_then(|id| sources.get(id));
        let searching = !self.typed.query.trim().is_empty();
        let empty = report.items.is_empty() && report.checks.is_empty();
        let shown = sources.iter().filter(|(id, _)| !self.hidden.contains(id));
        let troubles = report
            .checks
            .troubles()
            .into_iter()
            .map(|words| Trouble {
                missing: words.clone(),
                words,
                // A phone has no profile or folder of a computer's check.
                recover: None,
            })
            .collect();
        let dates = |form: &str| format!("{} – {}", days[0].format(form), days[6].format(form));
        let meeting = selected.map(|row| self.meeting(ui, row, &report.timezone, &sources));
        Shown {
            room: Room {
                width: ui.max_rect().width(),
                window: ui.ctx().content_rect().size().into(),
                narrow: true,
                geni: false,
            },
            form: if self.week { Form::Week } else { Form::Agenda },
            scope: scope.map_or_else(|| "All accounts".to_owned(), Clone::clone),
            connected: report.sources > 0 || shared == Sharing::Checking,
            problem: None,
            phone: true,
            add: !report.planners.is_empty(),
            setup: offer_setup && empty && !self.search,
            search: Some(self.search),
            status: !report.checks.is_empty(),
            manage: Some(false),
            plan: (report.sources > 0).then(|| {
                match chosen.cmp(&today) {
                    std::cmp::Ordering::Equal => "Plan my day",
                    std::cmp::Ordering::Less => "Review this day",
                    std::cmp::Ordering::Greater => "Plan this day",
                }
                .to_owned()
            }),
            month: chosen.format("%B %Y").to_string(),
            span: dates("%a, %b %-d"),
            dates: dates("%b %-d"),
            zone: report.timezone.clone(),
            days: days
                .iter()
                .map(|one| Day {
                    day: one.num_days_from_ce().into(),
                    short: one.format("%a").to_string().chars().take(2).collect(),
                    name: one.format("%a").to_string(),
                    number: one.day().to_string(),
                    label: one.format("%a, %b %-d").to_string(),
                    busy: all(*one),
                    chosen: *one == chosen,
                    today: *one == today,
                })
                .collect(),
            back: true,
            forth: true,
            calendars: shown
                .map(|(id, label)| {
                    let mut rows = report.items.iter();
                    let row = rows.find(|row| row.calendar().as_ref() == Some(id));
                    let account = row.map_or(label.as_str(), |row| name(&row.data));
                    Account {
                        name: label.clone(),
                        color: account_color(palette(ui.visuals()), account),
                    }
                })
                .collect(),
            troubles,
            sections,
            none: if searching {
                "No matching meetings.".to_owned()
            } else if shared == Sharing::Checking {
                "Checking your calendars…".to_owned()
            } else if report.items.is_empty() {
                "No upcoming events on the shared calendars.".to_owned()
            } else if !sources.is_empty() && sources.keys().all(|id| self.hidden.contains(id)) {
                "Show a calendar to see its meetings.".to_owned()
            } else if self.week {
                "No events this week".to_owned()
            } else if chosen == today {
                "No events today".to_owned()
            } else {
                "No events on this day".to_owned()
            },
            open: meeting.is_some(),
            meeting,
            date: chosen.format("%A, %B %-d").to_string(),
            hours: Hours {
                first: 8,
                names: Vec::new(),
                now: None,
            },
            tiles: Vec::new(),
            finder: None,
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        report: &Calendar<'_>,
        ready: bool,
        shared: Sharing,
        offer_setup: bool,
    ) -> Option<Effect> {
        if self
            .selected
            .as_ref()
            .is_some_and(|key| key.resolve(report).is_none())
        {
            self.clear_selection();
        }
        if let Some((host, key)) = &self.arriving {
            let found = report
                .items
                .iter()
                .find(|row| row.host.id == host && row.data.key.as_deref() == Some(key));
            if let Some(row) = found {
                self.day = day(&row.data);
                self.selected = Some(EventKey::for_event(row.host.id, &row.data));
                self.arriving = None;
            }
        }
        if self.selected.is_none() {
            self.requested = None;
        }
        if self.calendars {
            self.show_sources(ui.ctx(), report);
        }
        let mut effect = None;
        let today = report
            .today
            .parse()
            .unwrap_or_else(|_| Local::now().date_naive());
        if self.writing.is_none() && !self.calendars && view::goes_back(ui.ctx()) {
            self.clear_selection();
        }
        let mut keys = Vec::new();
        let page = self.page(ui, report, today, shared, offer_setup, &mut keys);
        let p = view::colors(ui);
        let room = ui.available_rect_before_wrap();
        let focused = ui.memory(egui::Memory::focused);
        let focused = Some(CalendarField::Search).filter(|one| Some(one.id()) == focused);
        let typed = &mut self.typed;
        let seen = view::show(ui, room, design::calendar(p, &page, typed, focused));
        let sources = Self::sources(report);
        let mut names = vec!["All accounts".to_owned()];
        names.extend(sources.values().cloned());
        let chosen = sources
            .keys()
            .position(|id| Some(id) == self.scope.as_ref())
            .map_or(0, |at| at + 1);
        if let Some(at) = view::pick(seen.answer("scope"), &names, Some(chosen)) {
            self.scope = at
                .checked_sub(1)
                .and_then(|at| sources.keys().nth(at).cloned());
            ui.ctx().request_repaint();
        }
        let day = self.day.unwrap_or(today);
        for action in seen.actions {
            ui.ctx().request_repaint();
            match action {
                CalendarAction::Form(form) => self.week = form == Form::Week,
                CalendarAction::Today => self.day = None,
                CalendarAction::Week(by) => {
                    let by = by.saturating_mul(7);
                    let moved = day.checked_add_signed(chrono::Duration::days(by));
                    self.day = moved.or(self.day);
                }
                CalendarAction::Day(number) => self.day = date_of(number),
                CalendarAction::OpenDay(number) => {
                    self.day = date_of(number);
                    self.week = false;
                }
                CalendarAction::Search => {
                    self.search = !self.search;
                    self.typed.query.clear();
                    if self.search {
                        ui.memory_mut(|memory| memory.request_focus(CalendarField::Search.id()));
                    }
                }
                CalendarAction::Status | CalendarAction::Trouble(_) => {
                    effect = Some(Effect::Status);
                }
                CalendarAction::Connections => self.calendars = true,
                CalendarAction::Open(at) => {
                    self.notice = None;
                    self.arriving = None;
                    self.selected = keys.get(at).cloned();
                }
                CalendarAction::Back => {
                    self.arriving = None;
                    self.clear_selection();
                }
                CalendarAction::New => {
                    let writing = invite::Writing::new(report, day, &times::here());
                    self.writing = writing.map(Box::new);
                }
                CalendarAction::Meeting(MeetingAction::Edit) => {
                    let row = self.selected.as_ref().and_then(|key| key.resolve(report));
                    let writing =
                        row.and_then(|row| invite::Writing::edit(report, row, &times::here()));
                    self.writing = writing.map(Box::new);
                }
                CalendarAction::Meeting(MeetingAction::Source) => {
                    let row = self.selected.as_ref().and_then(|key| key.resolve(report));
                    effect = row.and_then(|row| {
                        let request = row.data.change.as_ref()?.request.clone()?;
                        Some(Effect::Source(row.host.id.to_owned(), request))
                    });
                }
                CalendarAction::Meeting(MeetingAction::Request) => {
                    let target = self.selected.as_ref().and_then(|key| key.resolve(report));
                    let target = target.and_then(|row| row.data.prepare.as_ref()?.target());
                    if let Some(target) = target {
                        self.notice = None;
                        self.requested = Some((target, Instant::now()));
                    }
                }
                CalendarAction::Plan => {
                    let words = format!("What’s on my calendar {}?", on_day(day, today));
                    effect = Some(Effect::Ask(words));
                }
                CalendarAction::FindTime => {
                    let words = format!("Find 30 free minutes {}", on_day(day.max(today), today));
                    effect = Some(Effect::Ask(words));
                }
                CalendarAction::FindAgent => {
                    effect = Some(Effect::Setup(Page::Meetings.into()));
                }
                CalendarAction::Geni => effect = Some(Effect::Geni),
                CalendarAction::Manage => effect = Some(Effect::Manage),
                _ => {}
            }
        }
        effect.or_else(|| self.send(report, ready))
    }

    /// A five-second refresh can fall between touch-down and touch-up, so a
    /// request goes out once after it, and only for the same granted event.
    fn send(&mut self, report: &Calendar<'_>, ready: bool) -> Option<Effect> {
        let (target, at) = self.requested.as_ref()?;
        let row = self.selected.as_ref().and_then(|key| key.resolve(report));
        let asks = row.is_some_and(|row| {
            row.host.preparation
                && row
                    .data
                    .prepare
                    .as_ref()
                    .is_some_and(|one| one.target().as_ref() == Some(target) && !one.working)
        });
        if !asks || at.elapsed() >= WAIT {
            self.requested = None;
            return None;
        }
        if !ready {
            return None;
        }
        let host = row?.host.id.to_owned();
        self.requested
            .take()
            .map(|(id, _)| Effect::Prepare(host, id))
    }

    /// The calendars, to show or hide each of them.
    fn show_sources(&mut self, ctx: &egui::Context, report: &Calendar<'_>) {
        let p = palette(&ctx.style().visuals);
        let rows = report.items.iter();
        let found: BTreeMap<_, _> = rows
            .filter_map(|row| Some((row.calendar()?, (name(&row.data), row.host.name))))
            .collect();
        let calendars = found.iter().map(|(id, (name, host))| Connection {
            account: Account {
                name: (*name).to_owned(),
                color: account_color(p, name),
            },
            shown: Some(!self.hidden.contains(id)),
            detail: format!("From {host}"),
            trouble: None,
            route: None,
            geni: false,
        });
        let page = Connections {
            calendars: calendars.collect(),
            adding: None,
            ready: None,
            problem: found
                .is_empty()
                .then(|| "No upcoming events on the shared calendars.".to_owned()),
        };
        let width = ctx.content_rect().width();
        let dialog = connections(p, &page, width);
        let seen = view::dialog(ctx, egui::Id::new("phone-calendars"), true, dialog);
        for action in seen.actions {
            ctx.request_repaint();
            match action {
                ConnectionsAction::Show(at) => {
                    let Some(id) = found.keys().nth(at) else {
                        continue;
                    };
                    if !self.hidden.remove(id) {
                        self.hidden.insert(id.clone());
                    }
                }
                ConnectionsAction::Close => self.calendars = false,
                _ => {}
            }
        }
    }
}

/// Whether the event is of a calendar that its computer is signed in to, or
/// of the computer itself.
fn connected(event: &ProjectEvent) -> bool {
    let lowest = calendar_number(Keeper::Outlook);
    event.calendar.is_some_and(|id| id >= lowest)
}

/// The faces of the first ones and the names of the guests.
fn people(guests: &[String]) -> Option<Fact> {
    if guests.is_empty() {
        return None;
    }
    let short = |address: &str| address.split('@').next().unwrap_or(address).to_owned();
    let all = std::iter::once("You").chain(guests.iter().map(String::as_str));
    let faces = all
        .take(4)
        .map(|name| (initials(&short(name)), face_of(name)))
        .collect();
    let names = guests
        .iter()
        .take(3)
        .map(|guest| togle_native_terminal::pages::calendar::words::first_name(guest));
    let mut names: Vec<_> = std::iter::once("You".to_owned()).chain(names).collect();
    if guests.len() > 3 {
        names.push(format!("{} more", guests.len() - 3));
    }
    Some(Fact::People(faces, names.join(", ")))
}

fn date_of(number: i64) -> Option<NaiveDate> {
    let number = i32::try_from(number).ok()?;
    NaiveDate::from_num_days_from_ce_opt(number)
}

/// "today", or "on Wed, Sep 16".
fn on_day(day: NaiveDate, today: NaiveDate) -> String {
    if day == today {
        "today".to_owned()
    } else {
        format!("on {}", day.format("%a, %b %-d"))
    }
}

#[cfg(test)]
mod tests;
