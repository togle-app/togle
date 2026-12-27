//! Plans a meeting or changes one. A calendar gets the change only after
//! someone has seen who hears about it and agreed.
use super::{
    Dialog, POLL, Preparation,
    agenda::{Entry, Key, busy},
    asked,
    finder::{self, Found, half_hours, moment},
    page::account,
    words,
};
use crate::{
    launcher::refresh::Errand,
    services::{Asked, ListedCalendar, Source},
};
use chrono::{Days, NaiveDate};
use eframe::egui;
use std::{io, time::Instant};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::calendar::{
        Guest, Invite, InviteAction, InviteCalendar, InviteEdit, InviteField, InviteReview,
        InviteStep, InviteText, Person, Time, invite,
        times::{self, AFTERNOON},
    },
    theme::palette,
    view::{self, face_of, initials},
};
use togle_session::{
    Action, Meeting, Reply,
    planner::{
        Busy, Change, Draft, Keeper, MOST_GUESTS, PlannerCommand, PlannerResult, TITLE_LIMIT,
        USUAL_MINUTES, addresses, agenda::Clock, conflicts, guest_review, is_address,
    },
};

/// How far ahead the list of days goes.
const DAYS: u64 = 31;
/// How many people stand there to pick from.
const PEOPLE: usize = 8;
const LENGTHS: [u32; 4] = finder::LENGTHS;

/// The meeting that changes, as it was when someone opened the dialog.
struct Original {
    id: u64,
    version: u64,
    draft: Draft,
    /// It is an event of a connected calendar and stays there.
    fixed: bool,
}

/// A change on its way. A calendar service has to confirm it.
struct Sending {
    /// Nothing until the host has the change.
    ticket: Option<u64>,
    /// The change itself, or a look for what came of it.
    errand: Option<Errand>,
    connection: u64,
    /// When the host last said something about it.
    asked: Instant,
}

impl Sending {
    fn start(client: &mut Client, action: Action) -> Self {
        Self {
            ticket: None,
            errand: Some(Errand::start(client, action)),
            connection: client.generation(),
            asked: Instant::now(),
        }
    }

    /// What the host says, once it is there. Only the change itself gives a
    /// quick host the time to answer in this frame.
    fn reply(&mut self, client: &mut Client) -> Option<io::Result<Reply>> {
        if let Some(errand) = &self.errand {
            let reply = match self.ticket {
                None => errand.take(client),
                Some(_) => errand.ready(client),
            }?;
            self.errand = None;
            self.asked = Instant::now();
            return Some(reply);
        }
        if self.connection != client.generation() {
            return Some(Err(io::ErrorKind::ConnectionReset.into()));
        }
        if self.asked.elapsed() >= POLL {
            let command = PlannerCommand::Outcome {
                ticket: self.ticket?,
            };
            self.errand = Some(Errand::look(client, Action::Planner { command }));
        }
        None
    }
}

pub(super) struct Plan {
    original: Option<Original>,
    typed: InviteText,
    keeper: Keeper,
    /// None for a meeting without a time, which only this computer keeps.
    day: Option<NaiveDate>,
    /// The start in minutes since midnight.
    at: u32,
    minutes: u32,
    guests: Vec<String>,
    /// The times of the day show.
    times: bool,
    review: bool,
    /// Why an address that someone typed is not taken.
    wrong: Option<String>,
    /// What the host said about the last try.
    problem: Option<String>,
    sending: Option<Sending>,
    /// The request of a message that this meeting answers.
    request: Option<String>,
    /// The dialog has the field for the agenda.
    agenda: bool,
}

impl Plan {
    /// A meeting on the first free time from ten on.
    pub fn new(
        title: String,
        day: NaiveDate,
        keeper: Keeper,
        taken: &[Busy<Key>],
        clock: &Clock,
    ) -> Self {
        let day = day.max(clock.today());
        let mut plan = Self {
            original: None,
            typed: InviteText {
                title,
                ..InviteText::default()
            },
            keeper,
            day: Some(day),
            at: 14 * 60,
            minutes: USUAL_MINUTES,
            guests: Vec::new(),
            times: true,
            review: false,
            wrong: None,
            problem: None,
            sending: None,
            request: None,
            agenda: false,
        };
        let mut free = half_hours(plan.minutes).filter(|at| *at >= 10 * 60);
        if let Some(at) = free.find(|at| plan.taken(day, *at, taken, clock).is_none()) {
            plan.at = at;
        }
        plan
    }

    /// The time that someone found, with its guests.
    pub fn found(found: Found, keeper: Keeper, clock: &Clock) -> Self {
        let day = clock.day(found.start);
        let mut plan = Self::new(String::new(), day, keeper, &[], clock);
        plan.typed.title = if found.guests.is_empty() {
            "New event".into()
        } else {
            format!("Meeting with {}", finder::names(&found.guests))
        };
        plan.day = Some(day);
        plan.at = words::minute(clock, found.start);
        plan.minutes = found.minutes;
        plan.guests = found.guests;
        plan.times = false;
        plan
    }

    /// The invitation that a message asks for: its subject, its guests, what
    /// to prepare and a time that is free.
    pub fn asked(
        asked: &Asked,
        keeper: Keeper,
        taken: &[Busy<Key>],
        more: bool,
        clock: &Clock,
    ) -> Self {
        let request = &asked.request;
        let (day, free) = times::free(request, taken, clock);
        let picked = asked.chosen.filter(|start| free.contains(start));
        let start = picked.or_else(|| free.first().copied());
        let mut units = 0;
        let title = asked.title.chars().take_while(|letter| {
            units += letter.len_utf16();
            units <= TITLE_LIMIT
        });
        let mut plan = Self::new(title.collect(), day, keeper, taken, clock);
        plan.at = start.map_or(AFTERNOON, |start| words::minute(clock, start));
        plan.day = Some(start.map_or(day, |start| clock.day(start)));
        plan.minutes = request.minutes.unwrap_or(USUAL_MINUTES);
        plan.guests = request.guests.clone();
        plan.typed.agenda = request.agenda.clone();
        plan.times = more || start.is_none();
        plan.request = Some(request.id.clone());
        plan
    }

    pub fn edit(meeting: &Meeting, clock: &Clock) -> Self {
        let draft = meeting.draft();
        let start = draft.start;
        Self {
            typed: InviteText {
                title: draft.title.clone(),
                agenda: draft.agenda.clone().unwrap_or_default(),
                ..InviteText::default()
            },
            keeper: draft.keeper,
            day: start.map(|start| clock.day(start)),
            at: start.map_or(14 * 60, |start| words::minute(clock, start)),
            minutes: draft.minutes,
            guests: draft.guests.clone(),
            times: true,
            review: false,
            wrong: None,
            problem: None,
            sending: None,
            request: None,
            agenda: false,
            original: Some(Original {
                id: meeting.id,
                version: meeting.version,
                fixed: meeting.direct.is_some(),
                draft,
            }),
        }
    }

    pub fn meeting(&self) -> Option<u64> {
        self.original.as_ref().map(|original| original.id)
    }

    fn start(&self, clock: &Clock) -> Option<i64> {
        moment(clock, self.day?, self.at)
    }

    fn draft(&self, clock: &Clock) -> Draft {
        Draft {
            title: self.typed.title.clone(),
            keeper: self.keeper,
            start: self.start(clock),
            minutes: self.minutes,
            guests: self.guests.clone(),
            agenda: self.agenda.then(|| self.typed.agenda.clone()),
            request: self.request.clone(),
        }
    }

    /// The meeting that answers the same request already.
    fn existing(&self, meetings: &[Meeting]) -> Option<u64> {
        let request = self.request.as_deref()?;
        let one = asked::answer(meetings, request)?;
        (self.sending.is_none() && Some(one.id) != self.meeting()).then_some(one.id)
    }

    /// Whether the time is the one that the meeting has now.
    fn unmoved(&self, clock: &Clock) -> bool {
        self.original.as_ref().is_some_and(|original| {
            original.draft.start == self.start(clock) && original.draft.minutes == self.minutes
        })
    }

    fn key(&self) -> Option<Key> {
        self.meeting().map(Key::Saved)
    }

    /// Why nobody can take this time.
    fn taken(&self, day: NaiveDate, at: u32, taken: &[Busy<Key>], clock: &Clock) -> Option<String> {
        let Some(start) = moment(clock, day, at) else {
            return Some("This time does not exist that day".into());
        };
        if start < clock.now {
            return Some("In the past".into());
        }
        let key = self.key();
        let clash = conflicts(start, self.minutes, taken, key.as_ref());
        let first = clash.first()?;
        Some(format!("Busy · {}", first.calendar))
    }

    /// Why the meeting can't take place then.
    fn conflict(&self, taken: &[Busy<Key>], clock: &Clock) -> Option<String> {
        let day = self.day?;
        if self.unmoved(clock) {
            return None;
        }
        if self.at < finder::FROM || self.at + self.minutes > finder::TO {
            return Some("Outside meeting hours".into());
        }
        self.taken(day, self.at, taken, clock)
    }

    /// Why nobody can go on with the dialog.
    fn stopped(&self, meetings: &[Meeting], runs: bool) -> Option<&'static str> {
        let original = self.original.as_ref()?;
        let meeting = meetings.iter().find(|meeting| meeting.id == original.id);
        if runs {
            Some("This meeting is in progress. Finish it before editing.")
        } else if meeting.is_none_or(|meeting| meeting.version != original.version) {
            Some("This invitation changed. Reopen the meeting before editing.")
        } else {
            None
        }
    }

    fn add(&mut self) {
        let typed = addresses(&self.typed.address);
        let bad = typed.iter().find(|one| !is_address(one));
        self.wrong = if typed.is_empty() {
            None
        } else if let Some(bad) = bad {
            Some(format!("“{bad}” is not a complete email address."))
        } else if self.guests.len() + typed.len() > MOST_GUESTS {
            Some(format!("Invite up to {MOST_GUESTS} people."))
        } else {
            for one in typed {
                if !self.guests.contains(&one) {
                    self.guests.push(one);
                }
            }
            self.typed.address.clear();
            None
        };
    }

    /// The people to pick from: the ones who are in, then the ones that this
    /// computer meets with.
    fn people(&self, known: &[String]) -> Vec<String> {
        let mut people = self.guests.clone();
        let others = known.iter().filter(|one| !self.guests.contains(one));
        people.extend(others.take(PEOPLE).cloned());
        people
    }

    /// Someone hears about the change.
    fn notifies(&self) -> bool {
        let before = self.original.as_ref();
        !self.guests.is_empty() || before.is_some_and(|one| !one.draft.guests.is_empty())
    }

    fn verb(&self) -> &'static str {
        match (&self.original, self.notifies()) {
            (_, false) => "Save event",
            (Some(_), true) => "Send update",
            (None, true) => "Send invite",
        }
    }

    fn receivers(&self) -> Vec<Person> {
        let none = Vec::new();
        let before = self.original.as_ref();
        let before = before.map_or(&none, |original| &original.draft.guests);
        let who = guest_review(before, &self.guests);
        let person = |address: &String, gets: &str| Person {
            name: words::first_name(address),
            letters: letters(address),
            tone: face_of(address),
            address: format!("{address} · {gets}"),
        };
        let invited = who.invite.iter().map(|one| person(one, "Invitation"));
        let told = who.update.iter().map(|one| person(one, "Update"));
        let gone = who.remove.iter().map(|one| person(one, "Cancellation"));
        invited.chain(told).chain(gone).collect()
    }

    fn change(&self, clock: &Clock) -> Change {
        let draft = self.draft(clock);
        match &self.original {
            Some(original) => Change::Edit {
                id: original.id,
                version: original.version,
                draft,
            },
            None => Change::Create { draft },
        }
    }
}

fn letters(address: &str) -> String {
    let name = address.split('@').next().unwrap_or(address);
    let letters = initials(name);
    if letters.is_empty() {
        "?".into()
    } else {
        letters
    }
}

/// The calendars that take a new meeting: the ones that this computer is
/// signed in to, and its own.
fn calendars(listed: &[ListedCalendar]) -> Vec<(Keeper, String)> {
    let mut all: Vec<_> = listed
        .iter()
        .filter_map(|row| match row.source {
            Source::Direct(keeper) => Some((keeper, format!("{} · {}", row.account, row.place))),
            _ => None,
        })
        .collect();
    all.push((Keeper::Togle, "Togle · This device".into()));
    all
}

/// Where a new meeting goes when nobody says so: into the chosen calendar,
/// or the first one that can send invitations.
pub(super) fn home(listed: &[ListedCalendar], scope: Option<&str>) -> Keeper {
    let direct = |row: &&ListedCalendar| matches!(row.source, Source::Direct(_));
    let mut rows = listed.iter().filter(direct);
    let chosen = rows
        .clone()
        .find(|row| Some(row.account.as_str()) == scope)
        .or_else(|| rows.next());
    match chosen.map(|row| &row.source) {
        Some(Source::Direct(keeper)) => *keeper,
        _ => Keeper::Togle,
    }
}

/// What the dialog knows of the calendars.
pub(super) struct Known<'a> {
    pub clock: Clock,
    /// All meetings, also of hidden calendars.
    pub all: &'a [Entry],
    pub listed: &'a [ListedCalendar],
    /// The name of this computer.
    pub computer: &'a str,
}

impl Preparation {
    /// Returns whether the dialog stays.
    pub(super) fn show_plan(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        known: &Known<'_>,
        plan: &mut Plan,
    ) -> bool {
        let p = palette(&ctx.style().visuals);
        let clock = &known.clock;
        let taken = busy(known.all, clock);
        let calendars = calendars(known.listed);
        let days = days(plan, clock);
        let lengths = lengths(plan);
        let own = own(known.listed);
        let people = finder::groups(known.all, &own).into_iter().flatten();
        let mut all: Vec<String> = Vec::new();
        for one in people {
            if !all.contains(&one) {
                all.push(one);
            }
        }
        let people = plan.people(&all);
        let runs = plan.meeting().is_some_and(|id| self.live.runs(id));
        // An event of a connected calendar keeps the text that it has there.
        plan.agenda = client.supports_meeting_requests()
            && plan.original.as_ref().is_none_or(|one| !one.fixed);
        let page = plan.page(p, &self.meetings, known, &taken, &calendars, &people, runs);
        let focused = ctx.memory(egui::Memory::focused);
        let fields = [
            InviteField::Title,
            InviteField::Address,
            InviteField::Agenda,
        ];
        let focused = fields.into_iter().find(|one| Some(one.id()) == focused);
        let (app, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let id = egui::Id::new("meeting-plan");
        let dialog = invite(p, &page, &mut plan.typed, focused, app);
        let seen = view::dialog(ctx, id, narrow, dialog);
        view::starts_in(ctx, id, InviteField::Title.id());

        let names: Vec<_> = calendars.iter().map(|(_, name)| name).collect();
        let place = calendars
            .iter()
            .position(|(keeper, _)| *keeper == plan.keeper);
        if let Some(at) = view::pick(seen.answer("calendar"), &names, place) {
            plan.take_keeper(calendars[at].0, clock);
        }
        let names: Vec<_> = days.iter().map(|day| day_name(*day)).collect();
        let place = days.iter().position(|day| *day == plan.day);
        if let Some(at) = view::pick(seen.answer("date"), &names, place) {
            plan.day = days[at];
        }
        let names: Vec<_> = lengths.iter().map(|one| words::length(*one)).collect();
        let place = lengths.iter().position(|one| *one == plan.minutes);
        if let Some(at) = view::pick(seen.answer("length"), &names, place) {
            plan.minutes = lengths[at];
        }
        for action in seen.actions {
            ctx.request_repaint();
            match action {
                InviteAction::Close if plan.sending.is_none() => return false,
                InviteAction::Back if plan.sending.is_none() => {
                    plan.review = false;
                    plan.problem = None;
                }
                InviteAction::Close | InviteAction::Back => {}
                InviteAction::Guest(at) => {
                    let Some(one) = people.get(at) else { continue };
                    if plan.guests.contains(one) {
                        plan.guests.retain(|guest| guest != one);
                    } else {
                        plan.guests.push(one.clone());
                    }
                }
                InviteAction::Add => plan.add(),
                InviteAction::Times => plan.times = !plan.times,
                InviteAction::Time(at) => {
                    let mut times = half_hours(plan.minutes);
                    plan.at = times.nth(at).unwrap_or(plan.at);
                }
                InviteAction::Next if plan.existing(&self.meetings).is_some() => {
                    if let Some(id) = plan.existing(&self.meetings) {
                        self.finding.close();
                        self.select(id);
                        self.arrived = true;
                        return false;
                    }
                }
                InviteAction::Next if plan.review => self.send(client, plan, clock),
                InviteAction::Next => {
                    // An address that nobody added yet is part of what
                    // someone typed.
                    if !plan.typed.address.trim().is_empty() {
                        plan.add();
                    }
                    if plan.wrong.is_none() {
                        plan.review = true;
                        plan.problem = None;
                    }
                }
            }
        }
        true
    }

    /// Hands the reviewed change to the host, once. `collect_plan` takes the
    /// answer.
    fn send(&self, client: &mut Client, plan: &mut Plan, clock: &Clock) {
        if plan.sending.is_some() {
            return;
        }
        plan.problem = None;
        let action = if self.able.planner {
            let command = PlannerCommand::Change {
                change: plan.change(clock),
                // The review named everyone who hears about it.
                notify: plan.notifies(),
            };
            Action::Planner { command }
        } else {
            // An older host keeps a title and a start.
            Action::SaveMeeting {
                id: None,
                version: None,
                title: plan.typed.title.clone(),
                starts_at: plan.start(clock),
                calendar: None,
            }
        };
        plan.sending = Some(Sending::start(client, action));
    }

    /// The change is in its calendar. Its meeting shows.
    fn planned(&mut self, plan: &Plan, meeting: Option<Box<Meeting>>) {
        self.refreshed = None;
        let Some(meeting) = meeting else { return };
        let id = meeting.id;
        if plan.notifies() {
            self.sent.insert(id);
        }
        let said = match plan.keeper {
            Keeper::Togle => "Meeting saved",
            _ => "Calendar updated",
        };
        self.tell(said.to_owned());
        if plan.request.is_some() {
            self.arrived = true;
        }
        self.keep(*meeting);
        self.finding.close();
        self.select(id);
    }

    /// Asks what came of a change that waits. This runs on every frame,
    /// whichever page shows.
    pub(super) fn collect_plan(&mut self, ctx: &egui::Context, client: &mut Client) {
        let Some(Dialog::Invite(plan)) = &mut self.dialog else {
            return;
        };
        let Some(sending) = &mut plan.sending else {
            return;
        };
        ctx.request_repaint_after(POLL);
        let Some(reply) = sending.reply(client) else {
            return;
        };
        let first = sending.ticket.is_none();
        let meeting = match reply {
            Ok(Reply::Planner(PlannerResult::Working { ticket })) if first => {
                sending.ticket = Some(ticket);
                return;
            }
            Ok(Reply::Planner(PlannerResult::Pending)) if !first => return,
            Ok(Reply::Planner(PlannerResult::Saved(meeting))) => meeting,
            // An older host has it at once.
            Ok(Reply::Meeting(meeting)) if first => Some(Box::new(meeting)),
            other => {
                plan.sending = None;
                plan.problem = Some(match other {
                    Ok(Reply::Error(error)) => error,
                    Ok(_) if first => NOTHING.into(),
                    _ => LOST.into(),
                });
                ctx.request_repaint();
                return;
            }
        };
        // A list that was read meanwhile can be from before it.
        client.changed();
        ctx.request_repaint();
        if let Some(Dialog::Invite(plan)) = self.dialog.take() {
            self.planned(&plan, meeting);
        }
    }

    /// Opens the dialog for a new meeting.
    pub(super) fn plan_meeting(&mut self, title: String, known: &Known<'_>) {
        let clock = &known.clock;
        let keeper = home(known.listed, self.view.scope());
        let taken = busy(known.all, clock);
        let day = self.view.day(clock);
        let mut plan = Plan::new(title, day, keeper, &taken, clock);
        if !self.able.planner {
            plan.keeper = Keeper::Togle;
        }
        self.error = None;
        self.dialog = Some(Dialog::Invite(Box::new(plan)));
    }
}

const NOTHING: &str = "Nothing was saved. Close and reopen the meeting to review again.";
const LOST: &str = "Togle lost its connection before the calendar answered. Check the calendar before you send it again.";

/// The addresses that belong to this computer's accounts.
pub(super) fn own(listed: &[ListedCalendar]) -> Vec<String> {
    let places = listed.iter().map(|row| row.place.clone());
    places.filter(|place| place.contains('@')).collect()
}

fn days(plan: &Plan, clock: &Clock) -> Vec<Option<NaiveDate>> {
    let today = clock.today();
    let ahead = (0..DAYS).filter_map(|day| today.checked_add_days(Days::new(day)));
    let mut days: Vec<_> = ahead.collect();
    let before = plan.original.as_ref().and_then(|one| one.draft.start);
    let before = before.map(|start| clock.day(start));
    for day in [plan.day, before].into_iter().flatten() {
        if !days.contains(&day) {
            days.push(day);
        }
    }
    days.sort();
    let mut days: Vec<_> = days.into_iter().map(Some).collect();
    if plan.keeper == Keeper::Togle {
        days.insert(0, None);
    }
    days
}

fn day_name(day: Option<NaiveDate>) -> String {
    day.map_or_else(|| "No date".into(), words::short_date)
}

fn lengths(plan: &Plan) -> Vec<u32> {
    let mut lengths = LENGTHS.to_vec();
    let before = plan.original.as_ref().map(|one| one.draft.minutes);
    for one in [Some(plan.minutes), before].into_iter().flatten() {
        if !lengths.contains(&one) {
            lengths.push(one);
        }
    }
    lengths.sort_unstable();
    lengths
}

impl Plan {
    fn take_keeper(&mut self, keeper: Keeper, clock: &Clock) {
        if self.keeper == keeper {
            return;
        }
        self.keeper = keeper;
        self.guests.clear();
        self.wrong = None;
        if keeper != Keeper::Togle && self.day.is_none() {
            self.day = Some(clock.today());
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn page(
        &self,
        p: &'static togle_native_terminal::theme::Palette,
        meetings: &[Meeting],
        known: &Known<'_>,
        taken: &[Busy<Key>],
        calendars: &[(Keeper, String)],
        people: &[String],
        runs: bool,
    ) -> Invite {
        let mut page = self.step(p, meetings, known, taken, calendars, people, runs);
        // One request gets one meeting.
        if self.existing(meetings).is_some() {
            page.next = "Open existing meeting".into();
            page.ready = true;
        }
        page
    }

    #[allow(clippy::too_many_arguments)]
    fn step(
        &self,
        p: &'static togle_native_terminal::theme::Palette,
        meetings: &[Meeting],
        known: &Known<'_>,
        taken: &[Busy<Key>],
        calendars: &[(Keeper, String)],
        people: &[String],
        runs: bool,
    ) -> Invite {
        let clock = &known.clock;
        let title = match (&self.original, self.review) {
            (_, true) => "Confirm calendar change",
            (Some(_), false) => "Edit meeting",
            (None, false) if self.request.is_some() => "Review invite",
            (None, false) => "New meeting",
        };
        let stopped = self.sending.is_none();
        let stopped = stopped.then(|| self.stopped(meetings, runs)).flatten();
        if let Some(why) = stopped {
            return Invite {
                title: title.into(),
                next: self.verb().into(),
                ready: false,
                step: InviteStep::Stop(why.into()),
            };
        }
        let conflict = self.conflict(taken, clock);
        let problem = self.draft(clock).problem(clock.now);
        let ready = conflict.is_none() && problem.is_none() && self.sending.is_none();
        let zone = words::place(clock);
        let start = self.start(clock);
        let range = start.map_or_else(
            || "No time yet".into(),
            |start| words::range(clock, start, self.minutes),
        );
        if self.review {
            let row = calendars.iter().find(|(keeper, _)| *keeper == self.keeper);
            let name = crate::services::short_label(self.keeper);
            let place = row.map_or("", |(_, words)| words.as_str());
            let place = place.split_once(" · ").map_or(place, |(_, place)| place);
            let when = match self.day {
                Some(day) => format!("{} · {range} · {zone}", words::date(day, clock)),
                None => range,
            };
            let people = self.receivers();
            let problems = conflict.map(|why| format!("{why}. Go back and choose another time."));
            let problems = problems.into_iter().chain(self.problem.clone());
            return Invite {
                title: title.into(),
                next: if self.sending.is_some() {
                    "Sending…".into()
                } else {
                    self.verb().into()
                },
                ready,
                step: InviteStep::Review(Box::new(InviteReview {
                    from: format!("From {name}"),
                    address: place.to_owned(),
                    via: (self.keeper != Keeper::Togle).then(|| {
                        let computer = known.computer;
                        let detail = format!("{computer} · Confirm once for this action");
                        (self.keeper.label().to_owned(), detail)
                    }),
                    title: self.typed.title.trim().to_owned(),
                    when,
                    agenda: if self.agenda {
                        self.typed.agenda.trim().to_owned()
                    } else {
                        let before = self.original.as_ref();
                        let before = before.and_then(|one| one.draft.agenda.clone());
                        before.unwrap_or_default()
                    },
                    heading: if people.is_empty() {
                        "Only on your calendar".into()
                    } else {
                        "Recipients".into()
                    },
                    people,
                    problems: problems.collect(),
                    note: "This approval covers one calendar change.".into(),
                })),
            };
        }
        let fixed = self.original.as_ref().is_some_and(|one| one.fixed);
        let calendar = if fixed || calendars.len() == 1 {
            let row = known.listed.iter().find(|row| match row.source {
                Source::Direct(keeper) => keeper == self.keeper,
                Source::Local => self.keeper == Keeper::Togle,
                _ => false,
            });
            let name = crate::services::short_label(self.keeper);
            let mut shown = account(p, name);
            if let Some(row) = row.filter(|row| row.place.contains('@')) {
                shown.name = row.place.clone();
            }
            InviteCalendar::Fixed(shown)
        } else {
            let name = calendars.iter().find(|(keeper, _)| *keeper == self.keeper);
            let name = name.map_or_else(String::new, |(_, name)| name.clone());
            let note = if self.keeper == Keeper::Togle {
                Some("This calendar sends no invitations.")
            } else if self.guests.is_empty() {
                None
            } else {
                Some("Switching calendars clears the guest list.")
            };
            InviteCalendar::Choice(name, note.map(str::to_owned))
        };
        let invites = self.keeper != Keeper::Togle;
        let guests = people.iter().filter(|_| invites).map(|address| Guest {
            name: words::first_name(address),
            letters: letters(address),
            tone: face_of(address),
            added: self.guests.contains(address),
        });
        let gone = known.listed.iter().filter(|row| row.trouble.is_some());
        let unknown = gone.map(|row| {
            let account = &row.account;
            format!("I couldn’t check availability on the {account} calendar.")
        });
        let times = self.day.filter(|_| self.times || conflict.is_some());
        let times = times.map(|day| {
            let times = half_hours(self.minutes).map(|at| Time {
                label: moment(clock, day, at).map_or_else(String::new, |at| clock.time(at)),
                taken: self.taken(day, at, taken, clock),
                chosen: at == self.at,
            });
            times.collect()
        });
        Invite {
            title: title.into(),
            next: if self.notifies() {
                "Review recipients".into()
            } else {
                "Review event".into()
            },
            ready,
            step: InviteStep::Edit(Box::new(InviteEdit {
                calendar,
                problem: self.problem.clone(),
                guests: guests.collect(),
                address: invites.then(|| self.wrong.clone()),
                date: day_name(self.day),
                length: words::length(self.minutes),
                range,
                zone,
                free: match conflict {
                    Some(why) => Err(format!("{why}. Choose a different time.")),
                    None if self.day.is_none() => Ok("You can add a time later".into()),
                    None => Ok(free(known.listed, !self.guests.is_empty())),
                },
                unknown: unknown.collect(),
                times,
                agenda: self.agenda,
            })),
        }
    }
}

/// Which calendars have nothing at that time. Nobody here can see the ones of
/// the guests.
fn free(listed: &[ListedCalendar], guests: bool) -> String {
    let count = listed.iter().filter(|row| row.source != Source::Local);
    let mut words = match count.count() {
        0 => "Free on this device".to_owned(),
        1 => "Free on the connected calendar".into(),
        2 => "Free on both calendars".into(),
        _ => "Free on all of your calendars".into(),
    };
    if guests {
        words.push_str(". Togle can’t see the calendars of your guests.");
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tuesday, 2026-09-15, 9:15 in Berlin.
    fn clock() -> Clock {
        Clock {
            now: 1_789_456_500,
            zone: chrono_tz::Europe::Berlin,
        }
    }

    fn taken(after: i64, minutes: u32) -> Busy<Key> {
        Busy {
            key: Key::Saved(1),
            title: "Private title".into(),
            start: clock().now + after * 60,
            minutes,
            calendar: "Work".into(),
        }
    }

    #[test]
    fn a_new_meeting_takes_the_first_free_time_from_ten_on() {
        let clock = clock();
        let today = clock.today();
        // 10:00 to 11:15 is taken.
        let busy = [taken(45, 75)];
        let plan = Plan::new(String::new(), today, Keeper::Google, &busy, &clock);
        assert_eq!(plan.at, 11 * 60 + 30);
        assert_eq!(plan.conflict(&busy, &clock), None);
        let at = |hour: u32| plan.taken(today, hour * 60, &busy, &clock);
        assert_eq!(at(9).as_deref(), Some("In the past"));
        // The title of the other meeting stays out of the reason.
        assert_eq!(at(10).as_deref(), Some("Busy · Work"));
        assert_eq!(at(14), None);
        // A day that is over leads to today.
        let plan = Plan::new(
            String::new(),
            today - Days::new(9),
            Keeper::Togle,
            &[],
            &clock,
        );
        assert_eq!(plan.day, Some(today));
    }

    #[test]
    fn an_invitation_goes_out_once_and_a_refusal_keeps_it() {
        use crate::made_up_host::Held;
        let host = Held::start(|_| Some(Reply::Error("The calendar is offline.".into())));
        let (mut client, _window) = host.client();
        let ctx = egui::Context::default();
        let clock = clock();
        let mut page = Preparation::default();
        page.able.planner = true;
        let mut plan = Plan::new("Ideas".into(), clock.today(), Keeper::Google, &[], &clock);
        plan.review = true;
        page.send(&mut client, &mut plan, &clock);
        page.send(&mut client, &mut plan, &clock);
        page.dialog = Some(Dialog::Invite(Box::new(plan)));
        let sending = |page: &Preparation| match &page.dialog {
            Some(Dialog::Invite(plan)) => plan.sending.is_some(),
            _ => panic!("the invitation is gone"),
        };
        for _ in 0..20 {
            page.collect_plan(&ctx, &mut client);
            assert!(sending(&page));
        }
        host.hold(false);
        Held::until(|| {
            page.collect_plan(&ctx, &mut client);
            (!sending(&page)).then_some(())
        });
        let Some(Dialog::Invite(plan)) = page.dialog.take() else {
            panic!("the invitation is gone");
        };
        assert_eq!(plan.problem.as_deref(), Some("The calendar is offline."));
        assert_eq!(plan.typed.title, "Ideas");
        assert_eq!(host.asked(), ["Planner"]);
    }

    #[test]
    fn a_change_names_everyone_who_hears_about_it() {
        let clock = clock();
        let mut meeting = Meeting::new(7, "Planning".into(), Some(clock.now + 3_600));
        meeting.guests = vec!["maya@example.com".into(), "leo@example.com".into()];
        let mut plan = Plan::edit(&meeting, &clock);
        assert_eq!(plan.verb(), "Send update");
        plan.guests = vec!["leo@example.com".into(), "jo@example.com".into()];
        let people = plan.receivers();
        let people: Vec<_> = people.iter().map(|one| one.address.as_str()).collect();
        assert_eq!(
            people,
            [
                "jo@example.com · Invitation",
                "leo@example.com · Update",
                "maya@example.com · Cancellation"
            ]
        );
        // Whoever leaves the list still hears about it.
        plan.guests.clear();
        assert!(plan.notifies());
        let alone = Plan::new("Ideas".into(), clock.today(), Keeper::Google, &[], &clock);
        assert_eq!((alone.verb(), alone.notifies()), ("Save event", false));
        assert!(alone.receivers().is_empty());
    }

    #[test]
    fn a_meeting_keeps_its_time_but_takes_no_other_one_that_is_taken() {
        let clock = clock();
        // It runs from 7 PM on, and something else is there too.
        let mut meeting = Meeting::new(7, "Dinner".into(), Some(clock.now + 585 * 60));
        meeting.minutes = Some(50);
        let busy = [taken(590, 30), taken(285, 30)];
        let mut plan = Plan::edit(&meeting, &clock);
        assert_eq!(plan.conflict(&busy, &clock), None);
        assert_eq!(lengths(&plan), [15, 30, 45, 50, 60]);
        plan.minutes = 30;
        let outside = plan.conflict(&busy, &clock);
        assert_eq!(outside.as_deref(), Some("Outside meeting hours"));
        plan.at = 14 * 60;
        assert_eq!(plan.conflict(&busy, &clock).as_deref(), Some("Busy · Work"));
        plan.at = 15 * 60;
        assert_eq!(plan.conflict(&busy, &clock), None);
    }

    #[test]
    fn a_meeting_that_changed_or_runs_stops_the_dialog() {
        let clock = clock();
        let mut meeting = Meeting::new(7, "Planning".into(), None);
        let plan = Plan::edit(&meeting, &clock);
        assert_eq!(plan.day, None);
        let all = std::slice::from_ref(&meeting);
        assert_eq!(plan.stopped(all, false), None);
        assert!(plan.stopped(all, true).unwrap().contains("in progress"));
        meeting.version = 2;
        let all = std::slice::from_ref(&meeting);
        assert!(plan.stopped(all, false).unwrap().contains("changed"));
        assert!(plan.stopped(&[], false).is_some());
    }

    #[test]
    fn only_complete_addresses_become_guests() {
        let clock = clock();
        let mut plan = Plan::new(String::new(), clock.today(), Keeper::Google, &[], &clock);
        plan.typed.address = "Leo@example.com, maya".into();
        plan.add();
        assert!(plan.guests.is_empty() && plan.wrong.as_ref().unwrap().contains("maya"));
        plan.typed.address = "Leo@example.com; maya@example.com leo@example.com".into();
        plan.add();
        assert_eq!(plan.guests, ["leo@example.com", "maya@example.com"]);
        assert!(plan.wrong.is_none() && plan.typed.address.is_empty());
        // Another calendar has other guests, and one without invitations none.
        plan.take_keeper(Keeper::Togle, &clock);
        assert!(plan.guests.is_empty());
        plan.day = None;
        plan.take_keeper(Keeper::Outlook, &clock);
        assert_eq!(plan.day, Some(clock.today()));
    }
}
