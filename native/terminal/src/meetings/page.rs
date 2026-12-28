//! What the Calendar shows: the meetings of a day or a week, the calendars
//! that they come from, and the way through them.
use super::{
    agenda::{DAY, Entry, Key, Mark, Owner, sections},
    words,
};
use crate::{
    launcher::refresh::Errand,
    services::{ListedCalendar, Source},
};
use chrono::{Datelike, Days, NaiveDate, Timelike};
use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::calendar::{
        Account, Calendar, CalendarField, CalendarText, Day, Finder, Form, Hours, Meeting, Owners,
        OwnersAction, Room, Row, Section, Tile, Trouble, owners,
    },
    pages::recover::Recovery,
    theme::{Palette, palette},
    view::{self, account_color},
};
use togle_session::{
    Action, Reply,
    planner::{
        PlannerCommand, PlannerResult,
        agenda::{Clock, week},
    },
};

/// How far ahead a connected calendar sends its meetings.
const AHEAD: u64 = 60;
/// How far back someone can go without a meeting there.
const BACK: u64 = 14;
const ALL: &str = "All accounts";

/// How someone looks at the calendar.
#[derive(Default)]
pub(super) struct View {
    form: Option<Form>,
    /// None is today, also after midnight.
    day: Option<NaiveDate>,
    /// The calendar whose meetings show. None shows those of all.
    scope: Option<String>,
    /// Someone opened a meeting. It stands beside the week then, and on a
    /// narrow page in the place of the list.
    pub open: bool,
    searching: bool,
    search: Option<Search>,
    pub typed: CalendarText,
    /// The owners of a meeting that several computers have.
    pub choosing: Option<Vec<Owner>>,
    /// The meeting that stands on the page, and whether a list is beside it.
    /// Both are from the last time that the page was drawn.
    pub shown: Option<Key>,
    pub lists: bool,
}

struct Search {
    query: String,
    generation: u64,
    when: Instant,
    /// The host looks for the words now.
    read: Option<Errand>,
    found: Option<Vec<u64>>,
}

/// What the page is made of.
pub(super) struct Scene<'a> {
    pub p: &'static Palette,
    pub clock: Clock,
    pub room: Room,
    /// The meetings of the calendars that show.
    pub rows: &'a [Entry],
    pub listed: &'a [ListedCalendar],
    pub notes: &'a [String],
    /// There is a calendar to look at.
    pub connected: bool,
}

/// What a press on a line about trouble leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Cause {
    /// The agent that reads the calendar.
    Agent(u64),
    /// All calendars.
    Calendars,
}

fn form_file() -> Option<std::path::PathBuf> {
    let home = togle_native_host::dev_home().ok()?;
    Some(home.join("desktop-calendar-form"))
}

impl View {
    #[cfg(test)]
    pub fn sample(form: Form) -> Self {
        Self {
            form: Some(form),
            ..Self::default()
        }
    }

    pub fn form(&mut self) -> Form {
        *self.form.get_or_insert_with(|| {
            let kept = form_file().and_then(|file| std::fs::read_to_string(file).ok());
            match kept.as_deref().map(str::trim) {
                Some("agenda") => Form::Agenda,
                _ => Form::Week,
            }
        })
    }

    /// Seven days have their hours beside each other.
    pub fn grid(&mut self, room: Room) -> bool {
        !self.searching && self.form() == Form::Week && room.fits_week()
    }

    /// Nobody looks at one meeting any more.
    pub fn close(&mut self) {
        self.open = false;
        self.choosing = None;
    }

    /// The next window starts with the same form.
    pub fn take_form(&mut self, form: Form) {
        self.form = Some(form);
        self.searching = false;
        if let Some(file) = form_file() {
            let name = match form {
                Form::Agenda => "agenda",
                Form::Week => "week",
            };
            // Without the file it starts with the week.
            let _ = std::fs::write(file, name);
        }
    }

    pub fn day(&self, clock: &Clock) -> NaiveDate {
        self.day.unwrap_or_else(|| clock.today())
    }

    /// Shows another day, with the first of its meetings beside it.
    pub fn go(&mut self, day: NaiveDate, clock: &Clock) {
        self.day = (day != clock.today()).then_some(day);
        self.open = false;
    }

    pub fn go_weeks(&mut self, weeks: i64, clock: &Clock) {
        let day = self.day(clock);
        let days = Days::new(7 * weeks.unsigned_abs());
        let next = if weeks < 0 {
            day.checked_sub_days(days)
        } else {
            day.checked_add_days(days)
        };
        self.go(next.unwrap_or(day), clock);
    }

    pub fn scope(&self) -> Option<&str> {
        self.scope.as_deref()
    }

    /// The names in the list of accounts, and which one is chosen.
    pub fn scopes(&self, listed: &[ListedCalendar]) -> (Vec<String>, usize) {
        let mut names = vec![ALL.to_owned()];
        for row in listed.iter().filter(|row| !row.hidden) {
            if !names.contains(&row.account) {
                names.push(row.account.clone());
            }
        }
        let scope = self.scope.as_ref();
        let chosen = names.iter().position(|name| Some(name) == scope);
        (names, chosen.unwrap_or_default())
    }

    pub fn take_scope(&mut self, name: Option<String>) {
        self.scope = name.filter(|name| name != ALL);
        self.open = false;
    }

    /// A calendar that is gone or hidden can't stay the only one that shows.
    pub fn keep_scope(&mut self, listed: &[ListedCalendar]) {
        let there = |name: &String| {
            let mut rows = listed.iter();
            rows.any(|row| !row.hidden && row.account == *name)
        };
        if self.scope.as_ref().is_some_and(|name| !there(name)) {
            self.scope = None;
        }
    }

    pub fn toggle_search(&mut self, ctx: &egui::Context) {
        self.searching = !self.searching;
        self.typed.query.clear();
        self.search = None;
        if self.searching {
            ctx.memory_mut(|memory| memory.request_focus(CalendarField::Search.id()));
        }
    }

    pub fn query(&self) -> &str {
        if self.searching {
            self.typed.query.trim()
        } else {
            ""
        }
    }

    /// Asks the host only for numbers of saved meetings. Private texts never
    /// enter a calendar report or a request to a paired computer.
    pub fn refresh_search(&mut self, ctx: &egui::Context, client: &mut Client) {
        let query = self.query().to_owned();
        if query.is_empty() || !client.supports_meeting_planner() {
            self.search = None;
            return;
        }
        let generation = client.generation();
        let pause = Duration::from_millis(180);
        let same = |search: &Search| search.generation == generation && search.query == query;
        if !self.search.as_ref().is_some_and(same) {
            self.search = Some(Search {
                query: query.clone(),
                generation,
                when: Instant::now() + pause,
                read: None,
                found: None,
            });
        }
        let Some(search) = self.search.as_mut() else {
            return;
        };
        let now = Instant::now();
        if let Some(read) = &search.read {
            let Some(reply) = read.ready(client) else {
                return;
            };
            search.read = None;
            search.found = match reply {
                Ok(Reply::Planner(PlannerResult::Found(ids))) => Some(ids),
                _ => None,
            };
            search.when = now + Duration::from_secs(3);
        } else if now < search.when {
            ctx.request_repaint_after(search.when.duration_since(now));
        } else {
            let command = PlannerCommand::Find { query };
            search.read = Some(Errand::look(client, Action::Planner { command }));
        }
    }

    /// The saved meetings that have the words of the search in a private text.
    pub fn found(&self) -> Option<(&str, &[u64])> {
        let search = self.search.as_ref()?;
        let same = search.query == self.query();
        let found = search.found.as_deref()?;
        same.then_some((search.query.as_str(), found))
    }

    /// The meeting that a press on its row opens. One that several calendars
    /// have needs a choice first.
    pub fn press(&mut self, entry: &Entry) -> Option<Key> {
        if entry.owners.len() == 1 {
            return Some(entry.key.clone());
        }
        self.choosing = Some(entry.owners.clone());
        None
    }

    /// Asks whose copy of a meeting to open. The question goes when one of its
    /// calendars does, so an old press never reaches another computer.
    pub fn pick_owner(
        &mut self,
        ctx: &egui::Context,
        rows: &[Entry],
    ) -> Option<(Key, Option<i64>)> {
        let asked = self.choosing.take()?;
        let entry = rows.iter().find(|entry| entry.owners == asked)?;
        let p = palette(&ctx.style().visuals);
        let calendars = asked.iter().map(|owner| account(p, &owner.label));
        let page = Owners {
            title: entry.title.clone(),
            calendars: calendars.collect(),
        };
        let id = egui::Id::new("meeting-owners");
        let seen = view::dialog(ctx, id, view::narrow(ctx), owners(p, &page));
        let chosen = match seen.actions.first() {
            None => {
                self.choosing = Some(asked);
                return None;
            }
            Some(OwnersAction::Open(at)) => asked.into_iter().nth(*at),
            Some(OwnersAction::Close) => None,
        };
        ctx.request_repaint();
        Some((chosen?.key, entry.row.start))
    }

    /// The meeting that shows beside the list before someone opens one: the
    /// next one of the day, or its first when all are over. One that several
    /// calendars have waits for a choice.
    pub fn first<'a>(
        &self,
        rows: &'a [Entry],
        days: &[NaiveDate],
        clock: &Clock,
    ) -> Option<&'a Entry> {
        if self.searching || self.choosing.is_some() {
            return None;
        }
        let day = self.day(clock);
        let of_day = |entry: &&Entry| entry.row.on(day, clock);
        let stands = |row: &&Entry| !row.row.cancelled && row.owners.len() == 1;
        let mut rows: Vec<_> = rows.iter().filter(stands).collect();
        rows.sort_by_key(|entry| entry.row.start);
        let there = |entry: &&&Entry| entry.current(clock.now) && !entry.whole(clock);
        let of_day: Vec<_> = rows.iter().copied().filter(of_day).collect();
        let first = of_day.iter().find(there).or(of_day.first()).copied();
        first.or_else(|| {
            let mut rows = rows.into_iter();
            rows.find(|entry| days.iter().any(|day| entry.row.on(*day, clock)))
        })
    }

    /// The days that the list covers.
    pub fn days(&mut self, clock: &Clock) -> Vec<NaiveDate> {
        let day = self.day(clock);
        match self.form() {
            Form::Week => week(day).to_vec(),
            Form::Agenda => vec![day],
        }
    }

    /// The page. `meeting` stands beside the list or the week, and `shown`
    /// are the owners of its row.
    pub fn calendar(
        &mut self,
        scene: &Scene<'_>,
        meeting: Option<Meeting>,
        shown: &[Owner],
        finder: Option<Finder>,
    ) -> Calendar {
        let Scene { p, clock, .. } = *scene;
        let day = self.day(&clock);
        let days = week(day);
        let form = if self.searching {
            Form::Agenda
        } else {
            self.form()
        };
        let list = match form {
            Form::Week => days.to_vec(),
            Form::Agenda => vec![day],
        };
        let sections = sections(scene.rows, &list, self.query(), &clock);
        let account = |name: &str| account(p, name);
        let dates = |form: &str| {
            let [first, .., last] = days;
            format!("{} – {}", first.format(form), last.format(form))
        };
        let (back, forth) = reach(scene.rows, &days, &clock);
        let hours = hours(scene.rows, &days, &clock);
        let visible = scene.listed.iter().filter(|row| {
            let local = row.source == Source::Local;
            let used = || scene.rows.iter().any(|entry| entry.account == row.account);
            let chosen = self.scope.as_ref().is_none_or(|name| *name == row.account);
            !row.hidden && chosen && (!local || used())
        });
        Calendar {
            room: scene.room,
            form,
            scope: self.scope.clone().unwrap_or_else(|| ALL.into()),
            connected: scene.connected,
            problem: None,
            phone: false,
            search: scene.connected.then_some(self.searching),
            status: scene.listed.iter().any(|row| row.source != Source::Local),
            add: true,
            setup: false,
            manage: None,
            plan: scene
                .connected
                .then(|| plan_words(day, clock.today()).into()),
            month: day.format("%B %Y").to_string(),
            span: dates("%a, %b %-d"),
            dates: dates("%b %-d"),
            zone: words::place(&clock),
            days: days
                .iter()
                .map(|one| Day {
                    day: one.num_days_from_ce().into(),
                    short: one.format("%a").to_string().chars().take(2).collect(),
                    name: one.format("%a").to_string(),
                    number: one.day().to_string(),
                    label: one.format("%a, %b %-d").to_string(),
                    busy: scene.rows.iter().any(|entry| entry.row.on(*one, &clock)),
                    chosen: *one == day,
                    today: *one == clock.today(),
                })
                .collect(),
            back,
            forth,
            calendars: visible.map(|row| account(&row.account)).collect(),
            troubles: self
                .troubles(scene)
                .into_iter()
                .map(|(row, _)| row)
                .collect(),
            sections: sections
                .into_iter()
                .map(|(title, rows)| Section {
                    title,
                    rows: rows
                        .into_iter()
                        .map(|at| self.row(scene, at, shown))
                        .collect(),
                })
                .collect(),
            none: if !self.query().is_empty() {
                "No meetings found".into()
            } else if form == Form::Week {
                "No events this week".into()
            } else if day == clock.today() {
                "No events today".into()
            } else {
                "No events on this day".into()
            },
            meeting,
            open: self.open,
            date: words::date(day, &clock),
            tiles: tiles(scene, &days, hours.first),
            hours,
            finder,
        }
    }

    fn row(&self, scene: &Scene<'_>, at: usize, shown: &[Owner]) -> Row {
        let Scene { p, clock, .. } = *scene;
        let entry = &scene.rows[at];
        let account = account(p, &entry.account);
        let whole = entry.whole(&clock);
        let time = match entry.row.start {
            None => ["Any".into(), "time".into()],
            Some(_) if whole => ["All".into(), "day".into()],
            Some(start) => words::halves(&clock, start),
        };
        let mut length = if whole {
            "All day".into()
        } else {
            words::length(entry.row.minutes)
        };
        if let Some(start) = entry.row.start.filter(|_| !self.query().is_empty()) {
            length = format!("{} · {length}", clock.day_name(clock.day(start)));
        }
        let covered = scene.room.narrow && !self.open;
        Row {
            at,
            time,
            title: entry.title.clone(),
            rule: account.color,
            account,
            length,
            state: entry.mark.map(|mark| {
                let ink = match mark {
                    Mark::Live | Mark::Sent => p.ok,
                    Mark::Review => p.warn,
                    Mark::Ready => p.accent,
                    Mark::Off | Mark::Notes => p.muted,
                };
                (ink, mark.words().to_owned())
            }),
            chosen: !covered && !shown.is_empty() && entry.owners == shown,
        }
    }

    /// What keeps meetings away, and where someone can look after it.
    pub fn troubles(&self, scene: &Scene<'_>) -> Vec<(Trouble, Cause)> {
        let chosen =
            |row: &&ListedCalendar| self.scope.as_ref().is_none_or(|name| *name == row.account);
        let rows = scene.listed.iter().filter(|row| !row.hidden).filter(chosen);
        let rows = rows.filter_map(|row| {
            let words = row.trouble.clone()?;
            let cause = match row.source {
                Source::Agent(job) => Cause::Agent(job),
                _ => Cause::Calendars,
            };
            let missing = match row.recover.as_ref().and_then(Recovery::pick) {
                Some(pick) => format!("{} · {pick}", row.account),
                None => format!("{} availability is missing · Check connection", row.account),
            };
            let trouble = Trouble {
                words,
                missing,
                recover: row.recover.clone(),
            };
            Some((trouble, cause))
        });
        let notes = scene.notes.iter().map(|words| {
            let trouble = Trouble {
                words: words.clone(),
                missing: words.clone(),
                recover: None,
            };
            (trouble, Cause::Calendars)
        });
        rows.chain(notes).collect()
    }
}

/// What the button below the list asks Geni about a day.
fn plan_words(day: NaiveDate, today: NaiveDate) -> &'static str {
    match day.cmp(&today) {
        std::cmp::Ordering::Equal => "Plan my day",
        std::cmp::Ordering::Less => "Review this day",
        std::cmp::Ordering::Greater => "Plan this day",
    }
}

pub(super) fn account(p: &'static Palette, name: &str) -> Account {
    Account {
        name: name.to_owned(),
        color: account_color(p, name),
    }
}

/// Whether there can be something before and after this week.
fn reach(rows: &[Entry], days: &[NaiveDate; 7], clock: &Clock) -> (bool, bool) {
    let (monday, today) = (days[0], clock.today());
    let starts = || {
        let rows = rows.iter().filter(|entry| !entry.row.cancelled);
        rows.filter_map(|entry| entry.row.start)
    };
    let from = today.checked_sub_days(Days::new(BACK)).unwrap_or(today);
    let to = today.checked_add_days(Days::new(AHEAD)).unwrap_or(today);
    let first = starts().min().map_or(from, |at| clock.day(at).min(from));
    let last = starts().max().map_or(to, |at| clock.day(at).max(to));
    (monday > first, days[6] < last)
}

/// Whether this meeting runs on from the day before.
fn runs_on(entry: &Entry, day: NaiveDate, clock: &Clock) -> bool {
    let start = entry.row.start;
    start.is_some_and(|start| clock.day(start) < day)
}

/// Eight to six, and more when a meeting of these days needs it. The rest of
/// a night doesn't make the week begin at midnight. The day before says when
/// that meeting ends.
fn hours(rows: &[Entry], days: &[NaiveDate], clock: &Clock) -> Hours {
    let (mut first, mut last) = (8, 18);
    for day in days {
        for entry in rows.iter().filter(|entry| !entry.whole(clock)) {
            if let Some((from, to)) = entry.on(*day, clock) {
                if !runs_on(entry, *day, clock) {
                    first = first.min(from / 60);
                }
                last = last.max(to.div_ceil(60));
            }
        }
    }
    let now = clock.local(clock.now).map(|now| now.time());
    Hours {
        first,
        names: (first..last.min(24)).map(words::hour).collect(),
        now: now
            .filter(|_| days.contains(&clock.today()))
            .map(|now| now.num_seconds_from_midnight() as f32 / 60.),
    }
}

fn tiles(scene: &Scene<'_>, days: &[NaiveDate], first: u32) -> Vec<Tile> {
    let clock = &scene.clock;
    let mut tiles = Vec::new();
    for (index, day) in days.iter().enumerate() {
        let of_day = scene.rows.iter().enumerate();
        let of_day = of_day.filter_map(|(at, entry)| {
            let (mut from, to) = entry.on(*day, clock)?;
            // What is over before the first hour has no place here.
            if !entry.whole(clock) && runs_on(entry, *day, clock) {
                from = from.max(first * 60);
            }
            (from < to).then_some((at, entry, (from, to)))
        });
        let (whole, timed): (Vec<_>, Vec<_>) = of_day.partition(|(_, entry, _)| entry.whole(clock));
        let spans: Vec<_> = timed.iter().map(|(_, _, span)| *span).collect();
        let lanes = lanes(&spans);
        let whole = whole.into_iter().map(|row| (row, (0, 1), true));
        let timed = timed.into_iter().zip(lanes);
        let timed = timed.map(|(row, lane)| (row, lane, false));
        for ((at, entry, (from, to)), lane, whole) in whole.chain(timed) {
            let start = entry.row.start.unwrap_or_default();
            tiles.push(Tile {
                at,
                day: index,
                title: entry.title.clone(),
                time: clock.time(start),
                range: if whole {
                    "All day".into()
                } else {
                    words::range(clock, start, entry.row.minutes)
                },
                start: from as f32,
                minutes: (to - from) as f32,
                account: account(scene.p, &entry.account),
                lane,
                whole,
            });
        }
    }
    tiles
}

/// Which column of how many each of these times gets, so that none lies over
/// another one. A short meeting takes the room of its smallest tile.
fn lanes(spans: &[(u32, u32)]) -> Vec<(usize, usize)> {
    const LEAST: u32 = 22;
    let mut order: Vec<_> = (0..spans.len()).collect();
    order.sort_by_key(|&at| (spans[at].0, std::cmp::Reverse(spans[at].1)));
    let mut lanes = vec![(0, 1); spans.len()];
    // The meetings that touch each other, and where each of their columns ends.
    let (mut group, mut ends): (Vec<usize>, Vec<u32>) = (Vec::new(), Vec::new());
    let mut close = |group: &mut Vec<usize>, ends: &mut Vec<u32>| {
        for at in group.drain(..) {
            lanes[at].1 = ends.len().max(1);
        }
        ends.clear();
    };
    let mut columns = vec![0; spans.len()];
    for at in order {
        let (from, to) = spans[at];
        if ends.iter().all(|end| *end <= from) {
            close(&mut group, &mut ends);
        }
        let to = to.max(from + LEAST).min(DAY);
        let free = ends.iter().position(|end| *end <= from);
        columns[at] = free.unwrap_or(ends.len());
        match free {
            Some(lane) => ends[lane] = to,
            None => ends.push(to),
        }
        group.push(at);
    }
    close(&mut group, &mut ends);
    for (lane, column) in lanes.iter_mut().zip(columns) {
        lane.0 = column;
    }
    lanes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meetings_at_the_same_time_stand_beside_each_other() {
        // One alone, two that overlap, and one after both of them.
        let spans = [(540, 570), (600, 660), (630, 690), (690, 720)];
        assert_eq!(lanes(&spans), [(0, 1), (0, 2), (1, 2), (0, 1)]);
        // The third one fits below the first one.
        let spans = [(600, 660), (600, 720), (660, 720)];
        assert_eq!(lanes(&spans), [(1, 2), (0, 2), (1, 2)]);
        // Two short ones can't lie in the same line.
        assert_eq!(lanes(&[(600, 605), (610, 615)]), [(0, 2), (1, 2)]);
        assert!(lanes(&[]).is_empty());
    }
}
