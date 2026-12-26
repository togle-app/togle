//! The invitation that someone writes on the phone, and the card of a letter
//! that asks for one. Nothing leaves the phone before a press on the review.
use eframe::egui::{self, Color32};
use std::time::{Duration, Instant};
use togle_native_terminal::{
    pages::{
        calendar::{
            Account, Guest, Invite, InviteAction, InviteCalendar, InviteEdit, InviteField,
            InviteReview, InviteStep, InviteText, Person, Time, invite, times, words,
        },
        inbox::{Times, TimesState},
    },
    theme::{Palette, palette},
    ui::{
        agenda::chrono::{Days, NaiveDate},
        group::{Calendar, Event, EventKey},
    },
    view::{self, Dialog, Look, account_color, block, btn, face_of, initials, para},
};
use togle_session::planner::{
    Busy, Draft, Keeper, MOST_GUESTS, MeetingRequest, TITLE_LIMIT, USUAL_MINUTES, addresses,
    agenda::Clock,
    conflicts, guest_review, is_address,
    phone::{DeviceMeetingChange, DeviceMeetingChanged, PhoneTarget},
};

/// How many days the list of dates has.
const DAYS: u64 = 31;
/// How many people the dialog offers to add.
const PEOPLE: usize = 8;
/// How long a reviewed change waits for the phone to be free.
const WAIT: Duration = Duration::from_secs(10);
/// How often a change that a calendar service has to confirm is asked about.
const POLL: Duration = Duration::from_secs(1);
/// After this long without an answer, the request is lost. The reader gives up
/// before: it takes 22 seconds to connect, 15 for the first report, 10 to send
/// and 15 for the answer.
const LOSES: Duration = Duration::from_secs(75);

const CHANGED: &str = "This invitation changed. Reopen the meeting before editing.";
const ACCESS: &str = "The connection or phone access changed. Go back to review again.";
const NOTHING: &str = "Nothing was sent. Go back and review again.";

fn lost(computer: &str) -> String {
    format!(
        "The connection to {computer} closed before the calendar answered. Check the calendar before you send it again."
    )
}

/// A calendar that can take the meeting.
struct Choice {
    host: String,
    computer: String,
    /// The permission of this phone on that computer.
    grant: String,
    keeper: Keeper,
    account: String,
}

/// The meeting as it was when someone opened it.
struct Before {
    /// Its row, which does not stand in its own way.
    key: EventKey,
    target: PhoneTarget,
    start: i64,
    minutes: u32,
    guests: Vec<String>,
    agenda: Option<String>,
}

#[derive(Clone, Copy)]
enum Sending {
    No,
    /// Someone confirmed the review. It goes out once the phone is free.
    Queued(Instant),
    Sent(Instant),
    /// A calendar service has to confirm it.
    Waiting {
        ticket: u64,
        looked: Instant,
        asked: bool,
    },
}

pub(super) struct Writing {
    choices: Vec<Choice>,
    chosen: usize,
    before: Option<Before>,
    request: Option<String>,
    text: InviteText,
    guests: Vec<String>,
    day: NaiveDate,
    /// The minute of the day that it starts.
    at: u32,
    minutes: u32,
    times: bool,
    review: bool,
    wrong: Option<String>,
    problem: Option<String>,
    sending: Sending,
    /// A change went out, so a late answer can still say that it was saved.
    went: bool,
    /// The words and the guests at the start.
    began: (InviteText, Vec<String>),
    /// Asks whether the typed words may be lost.
    leaves: bool,
}

/// The answer to that question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leaving {
    Stay,
    Discard,
}

/// What the dialog leads to.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Seen {
    Stays,
    Closes,
    /// The meeting that answers the request, on its computer.
    Shows(String, String),
}

/// The calendars of the computers that this phone may change. The first of a
/// computer is the one that new meetings go into.
fn choices(report: &Calendar<'_>, host: Option<&str>) -> Vec<Choice> {
    let mut all = Vec::new();
    for (origin, planner) in &report.planners {
        if host.is_some_and(|host| host != origin.id) {
            continue;
        }
        all.extend(planner.calendars.iter().map(|one| Choice {
            host: origin.id.to_owned(),
            computer: origin.name.to_owned(),
            grant: planner.grant.clone(),
            keeper: one.keeper,
            account: one.account.clone(),
        }));
    }
    all
}

/// The first calendar that can send invitations.
fn home(choices: &[Choice]) -> usize {
    let sends = |one: &Choice| one.keeper != Keeper::Togle;
    choices.iter().position(sends).unwrap_or_default()
}

/// When the computers have something else.
fn busy(report: &Calendar<'_>) -> Vec<Busy<EventKey>> {
    let timed = report.items.iter().filter_map(|row| {
        let event = &row.data;
        let start = event.start?;
        let minutes = u32::try_from(event.minutes?).ok()?;
        let calendar = event.source.strip_prefix("Calendar · ");
        Some(Busy {
            key: EventKey::for_event(row.host.id, event),
            title: event.title.clone(),
            start,
            minutes,
            calendar: calendar.unwrap_or(&event.source).to_owned(),
        })
    });
    timed.collect()
}

/// The meeting that answers a request, on the computer of its letter.
fn answer<'a, 'b>(report: &'a Calendar<'b>, host: &str, request: &str) -> Option<&'a Event<'b>> {
    report.items.iter().find(|row| {
        let asked = row
            .data
            .change
            .as_ref()
            .and_then(|one| one.request.as_deref());
        row.host.id == host && asked == Some(request)
    })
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

/// The people that the shared meetings had, the most frequent ones first.
fn known(report: &Calendar<'_>, own: &[Choice]) -> Vec<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for row in &report.items {
        let Some(change) = &row.data.change else {
            continue;
        };
        for guest in &change.guests {
            let guest = guest.to_lowercase();
            if own
                .iter()
                .any(|one| one.account.eq_ignore_ascii_case(&guest))
            {
                continue;
            }
            match counts.iter_mut().find(|(one, _)| *one == guest) {
                Some((_, times)) => *times += 1,
                None => counts.push((guest, 1)),
            }
        }
    }
    counts.sort_by(|(a, times), (b, others)| others.cmp(times).then_with(|| a.cmp(b)));
    counts.into_iter().map(|(one, _)| one).collect()
}

/// The card under a letter that asks for a meeting, with the start of each
/// time on it and the meeting that answers it.
pub(in crate::phone) struct Offered {
    pub times: Times,
    pub starts: Vec<i64>,
    /// The key of the meeting that answers the request.
    pub meeting: Option<String>,
}

/// What the card says while the computer keeps its calendars from this phone.
pub(in crate::phone) fn withheld(computer: &str) -> Offered {
    let state = TimesState::Blocked {
        title: "Calendar access needed".into(),
        words: format!("Enable calendar sharing on {computer} before checking availability."),
        fix: String::new(),
    };
    let hint = "From this email".into();
    Offered {
        times: Times { hint, state },
        starts: Vec::new(),
        meeting: None,
    }
}

/// None while this phone may not change the calendars of that computer.
pub(in crate::phone) fn card(
    report: &Calendar<'_>,
    host: &str,
    request: &MeetingRequest,
    chosen: Option<i64>,
    clock: &Clock,
) -> Option<Offered> {
    let calendars = choices(report, Some(host));
    let computer = calendars.first()?.computer.clone();
    let connected: Vec<_> = calendars
        .iter()
        .filter(|one| one.keeper != Keeper::Togle)
        .collect();
    let (mut starts, mut meeting) = (Vec::new(), None);
    let state = if let Some(row) = answer(report, host, &request.id) {
        meeting = row.data.key.clone();
        let when = row.data.start.map(|start| {
            let minutes = row.data.minutes.and_then(|one| u32::try_from(one).ok());
            let range = words::range(clock, start, minutes.unwrap_or(USUAL_MINUTES));
            format!("{} · {range}", words::short_date(clock.day(start)))
        });
        let invited = row.data.change.as_ref();
        let invited = invited.is_some_and(|one| !one.guests.is_empty());
        TimesState::Sent {
            title: if invited {
                "Invite sent".into()
            } else {
                "Meeting saved".into()
            },
            words: when.unwrap_or_default(),
        }
    } else if connected.is_empty() {
        TimesState::Blocked {
            title: "Find a time for this meeting".into(),
            words: format!(
                "Connect a Google or Outlook calendar on {computer} to send the invitation. The request stays here."
            ),
            fix: "Open Calendar".into(),
        }
    } else {
        let minutes = request.minutes.unwrap_or(USUAL_MINUTES);
        let (day, free) = times::free(request, &busy(report), clock);
        starts = free;
        let picked = starts.iter().position(|at| Some(*at) == chosen);
        let own = connected[0].account.as_str();
        let own = if own.contains('@') { own } else { "You" };
        let people = std::iter::once(own)
            .chain(request.guests.iter().map(String::as_str))
            .take(4)
            .map(|name| (letters(name), face_of(name)));
        TimesState::Offered {
            title: times::heading(day, &starts, clock),
            when: vec![
                day.format("%A, %b %-d").to_string(),
                words::length(minutes),
                format!("{} time", words::place(clock)),
            ],
            problems: report.checks.troubles(),
            slots: starts
                .iter()
                .map(|at| words::range(clock, *at, minutes))
                .collect(),
            chosen: picked.or((!starts.is_empty()).then_some(0)),
            people: people.collect(),
        }
    };
    let hint = if connected.is_empty() {
        "From this email"
    } else {
        "Calendar"
    };
    Some(Offered {
        times: Times {
            hint: hint.into(),
            state,
        },
        starts,
        meeting,
    })
}

impl Writing {
    fn open(choices: Vec<Choice>, chosen: usize, day: NaiveDate) -> Option<Self> {
        choices.get(chosen)?;
        Some(Self {
            choices,
            chosen,
            before: None,
            request: None,
            text: InviteText::default(),
            guests: Vec::new(),
            day,
            at: 14 * 60,
            minutes: USUAL_MINUTES,
            times: true,
            review: false,
            wrong: None,
            problem: None,
            sending: Sending::No,
            went: false,
            began: Default::default(),
            leaves: false,
        })
    }

    /// What stands there now is not what someone typed.
    fn begins(mut self) -> Self {
        self.began = (self.text.clone(), self.guests.clone());
        self
    }

    fn typed(&self) -> bool {
        self.began.0 != self.text || self.began.1 != self.guests
    }

    /// A new meeting on a day, at the first free time from ten on.
    pub(super) fn new(report: &Calendar<'_>, day: NaiveDate, clock: &Clock) -> Option<Self> {
        let choices = choices(report, None);
        let chosen = home(&choices);
        let mut writing = Self::open(choices, chosen, day.max(clock.today()))?;
        let taken = busy(report);
        let mut free = times::half_hours(writing.minutes).filter(|at| *at >= 10 * 60);
        if let Some(at) = free.find(|at| writing.taken(*at, &taken, clock).is_none()) {
            writing.at = at;
        }
        Some(writing.begins())
    }

    /// A new meeting about a letter that asks for none. Someone adds the
    /// guests.
    pub(super) fn about(report: &Calendar<'_>, subject: &str, clock: &Clock) -> Option<Self> {
        let mut writing = Self::new(report, clock.today(), clock)?;
        writing.text.title = subject.chars().take(TITLE_LIMIT).collect();
        Some(writing.begins())
    }

    /// The invitation that a message asks for: its subject, its guests, what
    /// to prepare and a time that is free.
    pub(super) fn asked(
        report: &Calendar<'_>,
        host: &str,
        subject: &str,
        request: &MeetingRequest,
        chosen: Option<i64>,
        more: bool,
        clock: &Clock,
    ) -> Option<Self> {
        let choices = choices(report, Some(host));
        let calendar = home(&choices);
        let (day, free) = times::free(request, &busy(report), clock);
        let start = chosen.or_else(|| free.first().copied());
        let day = start.map_or(day, |start| clock.day(start));
        let mut writing = Self::open(choices, calendar, day)?;
        writing.request = Some(request.id.clone());
        writing.text.title = subject.chars().take(TITLE_LIMIT).collect();
        writing.text.agenda.clone_from(&request.agenda);
        writing.guests.clone_from(&request.guests);
        writing.minutes = request.minutes.unwrap_or(USUAL_MINUTES);
        writing.at = start.map_or(times::AFTERNOON, |start| words::minute(clock, start));
        writing.times = more || start.is_none();
        Some(writing.begins())
    }

    /// The meeting of a row, to change it.
    pub(super) fn edit(report: &Calendar<'_>, row: &Event<'_>, clock: &Clock) -> Option<Self> {
        let change = row.data.change.as_ref()?;
        let start = row.data.start?;
        let minutes = u32::try_from(row.data.minutes?).ok()?;
        let mut choices = choices(report, Some(row.host.id));
        choices.retain(|one| one.keeper == change.keeper);
        choices.truncate(1);
        let mut writing = Self::open(choices, 0, clock.day(start))?;
        writing.text.title.clone_from(&row.data.title);
        writing.text.agenda = change.agenda.clone().unwrap_or_default();
        writing.guests.clone_from(&change.guests);
        writing.at = words::minute(clock, start);
        writing.minutes = minutes;
        writing.times = false;
        writing.before = Some(Before {
            key: EventKey::for_event(row.host.id, &row.data),
            target: change.target.clone(),
            start,
            minutes,
            guests: change.guests.clone(),
            agenda: change.agenda.clone(),
        });
        Some(writing.begins())
    }

    fn calendar(&self) -> &Choice {
        &self.choices[self.chosen]
    }

    fn start(&self, clock: &Clock) -> Option<i64> {
        times::moment(clock, self.day, self.at)
    }

    fn draft(&self, clock: &Clock) -> Draft {
        let agenda = self.keeps_agenda().then(|| self.text.agenda.clone());
        Draft {
            title: self.text.title.clone(),
            keeper: self.calendar().keeper,
            start: self.start(clock),
            minutes: self.minutes,
            guests: self.guests.clone(),
            agenda,
            request: self.request.clone(),
        }
    }

    /// An event of a connected calendar keeps the text that it has there.
    fn keeps_agenda(&self) -> bool {
        self.before.as_ref().is_none_or(|one| one.agenda.is_some())
    }

    /// Whether the time is the one that the meeting has now.
    fn unmoved(&self, clock: &Clock) -> bool {
        self.before.as_ref().is_some_and(|before| {
            Some(before.start) == self.start(clock) && before.minutes == self.minutes
        })
    }

    /// Why nobody can take this time of the chosen day.
    fn taken(&self, at: u32, busy: &[Busy<EventKey>], clock: &Clock) -> Option<String> {
        let Some(start) = times::moment(clock, self.day, at) else {
            return Some("This time does not exist that day".into());
        };
        if start < clock.now {
            return Some("In the past".into());
        }
        let own = self.before.as_ref().map(|one| &one.key);
        let clash = conflicts(start, self.minutes, busy, own);
        clash.first().map(|one| format!("Busy · {}", one.calendar))
    }

    fn conflict(&self, busy: &[Busy<EventKey>], clock: &Clock) -> Option<String> {
        if self.unmoved(clock) {
            return None;
        }
        if self.at < times::FROM || self.at + self.minutes > times::TO {
            return Some("Outside meeting hours".into());
        }
        self.taken(self.at, busy, clock)
    }

    /// Why nobody can go on with the dialog.
    fn stopped(&self, report: &Calendar<'_>) -> Option<&'static str> {
        let calendar = self.calendar();
        let allowed = report
            .planners
            .iter()
            .any(|(origin, planner)| origin.id == calendar.host && planner.grant == calendar.grant);
        if !allowed {
            return Some(ACCESS);
        }
        let before = self.before.as_ref()?;
        let same = report.items.iter().any(|row| {
            let target = row.data.change.as_ref().map(|one| &one.target);
            row.host.id == calendar.host && target == Some(&before.target)
        });
        (!same).then_some(CHANGED)
    }

    /// The key of the meeting that answers the same request already.
    fn existing(&self, report: &Calendar<'_>) -> Option<String> {
        let request = self.request.as_deref()?;
        let row = answer(report, &self.calendar().host, request)?;
        matches!(self.sending, Sending::No)
            .then(|| row.data.key.clone())
            .flatten()
    }

    /// Someone hears about the change.
    fn notifies(&self) -> bool {
        let before = self.before.as_ref();
        !self.guests.is_empty() || before.is_some_and(|one| !one.guests.is_empty())
    }

    fn verb(&self) -> &'static str {
        match (&self.before, self.notifies()) {
            (_, false) => "Save event",
            (Some(_), true) => "Send update",
            (None, true) => "Send invite",
        }
    }

    fn receivers(&self) -> Vec<Person> {
        let none = Vec::new();
        let before = self.before.as_ref();
        let before = before.map_or(&none, |one| &one.guests);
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

    fn add(&mut self) {
        let typed = addresses(&self.text.address);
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
            self.text.address.clear();
            None
        };
    }

    fn people(&self, report: &Calendar<'_>) -> Vec<String> {
        let mut people = self.guests.clone();
        let known = known(report, &self.choices);
        let others = known.into_iter().filter(|one| !self.guests.contains(one));
        people.extend(others.take(PEOPLE));
        people
    }

    fn days(&self, clock: &Clock) -> Vec<NaiveDate> {
        let today = clock.today();
        let ahead = (0..DAYS).filter_map(|day| today.checked_add_days(Days::new(day)));
        let mut days: Vec<_> = ahead.collect();
        let before = self.before.as_ref().map(|one| clock.day(one.start));
        for day in [Some(self.day), before].into_iter().flatten() {
            if !days.contains(&day) {
                days.push(day);
            }
        }
        days.sort();
        days
    }

    fn lengths(&self) -> Vec<u32> {
        let mut lengths = times::LENGTHS.to_vec();
        let before = self.before.as_ref().map(|one| one.minutes);
        for one in [Some(self.minutes), before].into_iter().flatten() {
            if !lengths.contains(&one) {
                lengths.push(one);
            }
        }
        lengths.sort_unstable();
        lengths
    }

    fn color(&self, p: &Palette) -> Color32 {
        account_color(p, &self.calendar().account)
    }

    /// The name of a calendar in the list of calendars.
    fn label(&self, choice: &Choice) -> String {
        let several = self
            .choices
            .iter()
            .any(|one| one.host != self.choices[0].host);
        match (several, choice.keeper) {
            (true, _) => format!("{} · {}", choice.account, choice.computer),
            (false, Keeper::Togle) => format!("Togle · {}", choice.computer),
            (false, _) => choice.account.clone(),
        }
    }

    /// Whether someone can go on with what the dialog shows.
    fn ready(&self, report: &Calendar<'_>, clock: &Clock) -> bool {
        matches!(self.sending, Sending::No)
            && self.stopped(report).is_none()
            && self.conflict(&busy(report), clock).is_none()
            && self.draft(clock).problem(clock.now).is_none()
    }

    pub(super) fn page(&self, p: &Palette, report: &Calendar<'_>, clock: &Clock) -> Invite {
        let mut page = self.step(p, report, clock);
        // One request gets one meeting.
        if self.existing(report).is_some() {
            page.next = "Open existing meeting".into();
            page.ready = true;
        }
        page
    }

    fn step(&self, p: &Palette, report: &Calendar<'_>, clock: &Clock) -> Invite {
        let title = match (&self.before, self.review) {
            (_, true) => "Confirm calendar change",
            (Some(_), false) => "Edit meeting",
            (None, false) if self.request.is_some() => "Review invite",
            (None, false) => "New meeting",
        };
        let idle = matches!(self.sending, Sending::No);
        if let Some(why) = idle.then(|| self.stopped(report)).flatten() {
            return Invite {
                title: title.into(),
                next: self.verb().into(),
                ready: false,
                step: InviteStep::Stop(why.into()),
            };
        }
        let busy = busy(report);
        let conflict = self.conflict(&busy, clock);
        let ready = self.ready(report, clock);
        let zone = words::place(clock);
        let range = self.start(clock).map_or_else(
            || "No time yet".into(),
            |start| words::range(clock, start, self.minutes),
        );
        let calendar = self.calendar();
        let invites = calendar.keeper != Keeper::Togle;
        if self.review {
            let people = self.receivers();
            let problems = conflict.map(|why| format!("{why}. Go back and choose another time."));
            let problems = problems.into_iter().chain(self.problem.clone());
            let agenda = if self.keeps_agenda() {
                self.text.agenda.trim().to_owned()
            } else {
                String::new()
            };
            return Invite {
                title: title.into(),
                next: if idle {
                    self.verb().into()
                } else {
                    "Sending…".into()
                },
                ready,
                step: InviteStep::Review(Box::new(InviteReview {
                    from: format!("From {}", calendar.keeper.label()),
                    address: self.label(calendar),
                    via: invites.then(|| {
                        let computer = &calendar.computer;
                        let detail = format!("{computer} · Confirm once for this action");
                        (calendar.keeper.label().to_owned(), detail)
                    }),
                    title: self.text.title.trim().to_owned(),
                    when: format!("{} · {range} · {zone}", words::date(self.day, clock)),
                    agenda,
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
        let calendar_field = if self.choices.len() == 1 {
            InviteCalendar::Fixed(Account {
                name: self.label(calendar),
                color: self.color(p),
            })
        } else {
            let note = if !invites {
                Some("This calendar sends no invitations.")
            } else if self.guests.is_empty() {
                None
            } else {
                Some("Switching calendars clears the guest list.")
            };
            InviteCalendar::Choice(self.label(calendar), note.map(str::to_owned))
        };
        let people = self.people(report);
        let guests = people.iter().filter(|_| invites).map(|address| Guest {
            name: words::first_name(address),
            letters: letters(address),
            tone: face_of(address),
            added: self.guests.contains(address),
        });
        let unknown = report.checks.troubles();
        let times = (self.times || conflict.is_some()).then(|| {
            let times = times::half_hours(self.minutes).map(|at| Time {
                label: times::moment(clock, self.day, at)
                    .map_or_else(String::new, |at| clock.time(at)),
                taken: self.taken(at, &busy, clock),
                chosen: at == self.at,
            });
            times.collect()
        });
        let connected = self
            .choices
            .iter()
            .filter(|one| one.host == calendar.host && one.keeper != Keeper::Togle);
        let mut free = match connected.count() {
            0 => format!("Free on {}", calendar.computer),
            1 => "Free on the connected calendar".into(),
            2 => "Free on both calendars".into(),
            _ => "Free on all of your calendars".into(),
        };
        if !self.guests.is_empty() {
            free.push_str(". Togle can’t see the calendars of your guests.");
        }
        Invite {
            title: title.into(),
            next: if self.notifies() {
                "Review recipients".into()
            } else {
                "Review event".into()
            },
            ready,
            step: InviteStep::Edit(Box::new(InviteEdit {
                calendar: calendar_field,
                problem: self.problem.clone(),
                guests: guests.collect(),
                address: invites.then(|| self.wrong.clone()),
                date: words::short_date(self.day),
                length: words::length(self.minutes),
                range,
                zone,
                free: match conflict {
                    Some(why) => Err(format!("{why}. Choose a different time.")),
                    None => Ok(free),
                },
                unknown,
                times,
                agenda: self.keeps_agenda(),
            })),
        }
    }

    /// Shows the dialog and takes what someone did in it.
    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        report: &Calendar<'_>,
        clock: &Clock,
    ) -> Seen {
        let p = palette(&ctx.style().visuals);
        if self.leaves {
            let id = egui::Id::new("meeting-plan-leaves");
            let seen = view::dialog(ctx, id, view::narrow(ctx), self.question(p));
            for answer in seen.actions {
                ctx.request_repaint();
                self.leaves = false;
                if answer == Leaving::Discard {
                    return Seen::Closes;
                }
            }
            return Seen::Stays;
        }
        let page = self.page(p, report, clock);
        let fields = [
            InviteField::Title,
            InviteField::Address,
            InviteField::Agenda,
        ];
        let focused = ctx.memory(egui::Memory::focused);
        let focused = fields.into_iter().find(|one| Some(one.id()) == focused);
        let (width, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let id = egui::Id::new("meeting-plan");
        let dialog = invite(p, &page, &mut self.text, focused, width);
        let seen = view::dialog(ctx, id, narrow, dialog);
        view::starts_in(ctx, id, InviteField::Title.id());

        let names: Vec<_> = self.choices.iter().map(|one| self.label(one)).collect();
        if let Some(at) = view::pick(seen.answer("calendar"), &names, Some(self.chosen))
            && at != self.chosen
        {
            self.chosen = at;
            self.guests.clear();
            self.wrong = None;
        }
        let days = self.days(clock);
        let names: Vec<_> = days.iter().map(|day| words::short_date(*day)).collect();
        let place = days.iter().position(|day| *day == self.day);
        if let Some(at) = view::pick(seen.answer("date"), &names, place) {
            self.day = days[at];
        }
        let lengths = self.lengths();
        let names: Vec<_> = lengths.iter().map(|one| words::length(*one)).collect();
        let place = lengths.iter().position(|one| *one == self.minutes);
        if let Some(at) = view::pick(seen.answer("length"), &names, place) {
            self.minutes = lengths[at];
        }
        let people = self.people(report);
        for action in seen.actions {
            ctx.request_repaint();
            if let Some(seen) = self.act(action, &people, report, clock) {
                return seen;
            }
        }
        Seen::Stays
    }

    fn question(&self, p: &'static Palette) -> Dialog<'static, Leaving> {
        let words = match self.before {
            Some(_) => "The saved meeting stays as it is.",
            None => "The meeting details you typed will be lost.",
        };
        Dialog {
            title: "Discard draft?".into(),
            width: 412.,
            body: block().kid(para(words)),
            footer: vec![
                btn(p, Look::Plain, "Keep editing").on(Leaving::Stay),
                btn(p, Look::Danger, "Discard draft").on(Leaving::Discard),
            ],
            close: Leaving::Stay,
        }
    }

    /// Takes one action. A result when the dialog does not stay.
    fn act(
        &mut self,
        action: InviteAction,
        people: &[String],
        report: &Calendar<'_>,
        clock: &Clock,
    ) -> Option<Seen> {
        let idle = matches!(self.sending, Sending::No);
        match action {
            InviteAction::Close if idle && self.typed() => self.leaves = true,
            InviteAction::Close if idle => return Some(Seen::Closes),
            InviteAction::Back if idle => {
                self.review = false;
                self.problem = None;
            }
            InviteAction::Close | InviteAction::Back => {}
            InviteAction::Guest(at) => {
                let one = people.get(at)?;
                if self.guests.contains(one) {
                    self.guests.retain(|guest| guest != one);
                } else {
                    self.guests.push(one.clone());
                }
            }
            InviteAction::Add => self.add(),
            InviteAction::Times => self.times = !self.times,
            InviteAction::Time(at) => {
                let mut times = times::half_hours(self.minutes);
                self.at = times.nth(at).unwrap_or(self.at);
            }
            InviteAction::Next => return self.next(report, clock),
        }
        None
    }

    fn next(&mut self, report: &Calendar<'_>, clock: &Clock) -> Option<Seen> {
        if let Some(key) = self.existing(report) {
            return Some(Seen::Shows(self.calendar().host.clone(), key));
        }
        if !self.ready(report, clock) {
            return None;
        }
        if self.review {
            self.problem = None;
            self.sending = Sending::Queued(Instant::now());
            return None;
        }
        // An address that nobody added yet is part of what someone typed.
        if !self.text.address.trim().is_empty() {
            self.add();
        }
        if self.wrong.is_none() {
            self.review = true;
            self.problem = None;
        }
        None
    }

    /// The request to send now, if one is due, with its computer. `ready`
    /// says that the phone is free and its report is current.
    pub(super) fn due(
        &mut self,
        report: &Calendar<'_>,
        ready: bool,
        clock: &Clock,
    ) -> Option<(String, DeviceMeetingChange)> {
        let calendar = self.calendar();
        let (host, grant) = (calendar.host.clone(), calendar.grant.clone());
        match self.sending {
            Sending::No => None,
            Sending::Queued(at) if at.elapsed() >= WAIT => {
                self.sending = Sending::No;
                self.problem = Some(NOTHING.into());
                None
            }
            Sending::Queued(_) => {
                if !ready {
                    return None;
                }
                // What was reviewed must still be what the computer shares.
                if let Some(why) = self.stopped(report) {
                    self.sending = Sending::No;
                    self.problem = Some(why.into());
                    return None;
                }
                self.sending = Sending::Sent(Instant::now());
                self.went = true;
                let target = self.before.as_ref().map(|one| one.target.clone());
                let draft = Box::new(self.draft(clock));
                let notify = self.notifies();
                Some((
                    host,
                    DeviceMeetingChange::Make {
                        grant,
                        target,
                        draft,
                        notify,
                    },
                ))
            }
            Sending::Sent(at) => {
                if at.elapsed() >= LOSES {
                    self.lost();
                }
                None
            }
            Sending::Waiting {
                ticket,
                looked,
                asked,
            } => {
                if asked && looked.elapsed() >= LOSES {
                    self.lost();
                    return None;
                }
                if !ready || asked || looked.elapsed() < POLL {
                    return None;
                }
                self.sending = Sending::Waiting {
                    ticket,
                    looked: Instant::now(),
                    asked: true,
                };
                Some((host, DeviceMeetingChange::Outcome { grant, ticket }))
            }
        }
    }

    /// Whether the dialog waits for something.
    pub(super) fn waits(&self) -> bool {
        !matches!(self.sending, Sending::No)
    }

    /// What the computer said about the change. The key of the meeting once it
    /// is saved.
    pub(super) fn answered(&mut self, host: &str, result: DeviceMeetingChanged) -> Option<String> {
        if self.calendar().host != host {
            return None;
        }
        match (self.sending, result) {
            // The answer to an earlier try can come late. Another one would
            // invite the guests twice.
            (_, DeviceMeetingChanged::Saved(key)) if self.went => {
                self.sending = Sending::No;
                return Some(key);
            }
            (Sending::No | Sending::Queued(_), _) | (_, DeviceMeetingChanged::Saved(_)) => {}
            (_, DeviceMeetingChanged::Working(ticket)) => {
                self.sending = Sending::Waiting {
                    ticket,
                    looked: Instant::now(),
                    asked: false,
                };
            }
            (Sending::Waiting { ticket, .. }, DeviceMeetingChanged::Pending) => {
                self.sending = Sending::Waiting {
                    ticket,
                    looked: Instant::now(),
                    asked: false,
                };
            }
            (Sending::Sent(_), DeviceMeetingChanged::Pending) => {}
            (_, DeviceMeetingChanged::Refused(words)) => {
                self.sending = Sending::No;
                self.problem = Some(words);
            }
        }
        None
    }

    /// The connection closed before an answer came.
    pub(super) fn lost(&mut self) {
        if self.waits() {
            self.sending = Sending::No;
            self.problem = Some(lost(&self.calendar().computer));
        }
    }

    /// Takes the back key. False when the dialog has to close. It stays while
    /// a change is on its way, the review goes back to the form, and typed
    /// words need a yes.
    pub(super) fn back(&mut self) -> bool {
        if self.waits() {
            return true;
        }
        if self.review {
            self.review = false;
            self.problem = None;
            return true;
        }
        if std::mem::take(&mut self.leaves) {
            return true;
        }
        self.leaves = self.typed();
        self.leaves
    }

    pub(super) fn host(&self) -> &str {
        &self.calendar().host
    }

    /// Whether someone hears about the change, once it is saved.
    pub(super) fn invites(&self) -> bool {
        self.notifies() && self.calendar().keeper != Keeper::Togle
    }

    pub(super) fn answers_letter(&self) -> bool {
        self.request.is_some()
    }
}

#[cfg(test)]
mod tests;
