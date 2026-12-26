//! Free times of a week. Togle knows only the calendars that it reads, so a
//! guest can still be busy.
use super::{
    agenda::{Entry, busy},
    words,
};
use chrono::{Days, NaiveDate};
use std::collections::BTreeMap;
pub(super) use togle_native_terminal::pages::calendar::times::{
    FROM, LENGTHS, TO, half_hours, moment,
};
use togle_native_terminal::pages::calendar::{Finder, Slot as Tile};
use togle_session::planner::{USUAL_MINUTES, agenda::Clock, conflicts};

/// How many groups of guests the list has besides "No guests".
const GROUPS: usize = 8;
/// How many days ahead a free time is looked for.
const AHEAD: u64 = 30;
/// A time from this minute of the day on comes first.
const LIKED: u32 = 10 * 60;

#[derive(Default)]
pub(super) struct Finding {
    pub open: bool,
    /// The guests that someone chose. Nobody comes without a choice.
    who: Vec<String>,
    minutes: Option<u32>,
    /// The day of the chosen time.
    chosen: Option<NaiveDate>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Slot {
    pub start: i64,
    /// Its place among the days of the week.
    pub day: usize,
}

/// The people that this computer met with, the most frequent ones first.
/// `own` are the addresses of its own accounts.
pub(super) fn groups(all: &[Entry], own: &[String]) -> Vec<Vec<String>> {
    let mut counts = BTreeMap::<Vec<String>, usize>::new();
    for entry in all {
        let mut guests: Vec<_> = entry.guests.iter().map(|one| one.to_lowercase()).collect();
        guests.retain(|one| !own.iter().any(|own| own.eq_ignore_ascii_case(one)));
        guests.sort();
        guests.dedup();
        if (1..=3).contains(&guests.len()) {
            *counts.entry(guests).or_default() += 1;
        }
    }
    let mut groups: Vec<_> = counts.into_iter().collect();
    groups.sort_by(|(a, times), (b, others)| others.cmp(times).then_with(|| a.cmp(b)));
    let groups = groups.into_iter().map(|(guests, _)| guests);
    groups.take(GROUPS).collect()
}

/// "Maya, Leo and Avery"
pub(super) fn names(guests: &[String]) -> String {
    let names: Vec<_> = guests.iter().map(|one| words::first_name(one)).collect();
    match &names[..] {
        [] => "No guests".into(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The first three days of the week with a free time, and one time of each:
/// the first one from 10 in the morning, or the first of the day.
pub(super) fn slots(all: &[Entry], days: &[NaiveDate], minutes: u32, clock: &Clock) -> Vec<Slot> {
    let taken = busy(all, clock);
    let today = clock.today();
    let last = today.checked_add_days(Days::new(AHEAD)).unwrap_or(today);
    let week = days.iter().enumerate();
    let slots = week
        .filter(|(_, day)| **day >= today && **day <= last)
        .filter_map(|(index, day)| {
            let mut free = half_hours(minutes)
                .filter_map(|at| Some((at, moment(clock, *day, at)?)))
                .filter(|(_, start)| *start >= clock.now)
                .filter(|(_, start)| conflicts(*start, minutes, &taken, None).is_empty());
            let first = free.next()?;
            let liked = std::iter::once(first)
                .chain(free)
                .find(|(at, _)| *at >= LIKED);
            let (_, start) = liked.unwrap_or(first);
            Some(Slot { start, day: index })
        });
    slots.take(3).collect()
}

/// What someone found, ready for the invitation.
pub(super) struct Found {
    pub guests: Vec<String>,
    pub start: i64,
    pub minutes: u32,
}

impl Finding {
    /// The next search starts without guests again.
    pub fn close(&mut self) {
        self.open = false;
        self.who.clear();
        self.chosen = None;
    }

    pub fn toggle(&mut self) {
        let open = !self.open;
        self.close();
        self.open = open;
    }

    pub fn minutes(&self) -> u32 {
        self.minutes.unwrap_or(USUAL_MINUTES)
    }

    pub fn take_minutes(&mut self, at: usize) {
        self.minutes = LENGTHS.get(at).copied();
    }

    /// `at` is the place in the list of [`Finding::who`].
    pub fn take_who(&mut self, groups: &[Vec<String>], at: usize) {
        let group = at.checked_sub(1).and_then(|at| groups.get(at));
        self.who = group.cloned().unwrap_or_default();
        self.chosen = None;
    }

    pub fn take(&mut self, slot: Option<&Slot>, clock: &Clock) {
        self.chosen = slot.map(|slot| clock.day(slot.start));
    }

    /// The names in the list of guests, and which one is chosen. The first
    /// one is a meeting without guests.
    pub fn who(&self, groups: &[Vec<String>]) -> (Vec<String>, usize) {
        let mut list = vec![names(&[])];
        list.extend(groups.iter().map(|group| names(group)));
        let chosen = groups.iter().position(|group| *group == self.who);
        (list, chosen.map_or(0, |at| at + 1))
    }

    fn guests(&self, groups: &[Vec<String>]) -> Vec<String> {
        let (_, at) = self.who(groups);
        let group = at.checked_sub(1).and_then(|at| groups.get(at));
        group.cloned().unwrap_or_default()
    }

    fn chosen(&self, slots: &[Slot], clock: &Clock) -> Option<usize> {
        let same = |slot: &Slot| Some(clock.day(slot.start)) == self.chosen;
        let first = (!slots.is_empty()).then_some(0);
        slots.iter().position(same).or(first)
    }

    pub fn found(&self, groups: &[Vec<String>], slots: &[Slot], clock: &Clock) -> Option<Found> {
        let slot = slots.get(self.chosen(slots, clock)?)?;
        Some(Found {
            guests: self.guests(groups),
            start: slot.start,
            minutes: self.minutes(),
        })
    }

    /// `looked` are the calendars whose times are known, and `into` is the one
    /// that gets the event.
    pub fn page(
        &self,
        groups: &[Vec<String>],
        slots: &[Slot],
        looked: &[String],
        into: &str,
        clock: &Clock,
    ) -> Finder {
        let (who, chosen) = self.who(groups);
        let minutes = self.minutes();
        let guests = self.guests(groups);
        let tiles = slots.iter().map(|slot| {
            let minute = words::minute(clock, slot.start);
            Tile {
                day: slot.day,
                date: words::short_date(clock.day(slot.start)),
                range: words::range(clock, slot.start, minutes),
                time: clock.time(slot.start),
                start: minute as f32,
                minutes: minutes as f32,
            }
        });
        let review = if guests.is_empty() {
            "Review event"
        } else {
            "Review invite"
        };
        Finder {
            who: who[chosen].clone(),
            length: format!("{minutes} min"),
            checked: checked(looked, &guests),
            slots: tiles.collect(),
            chosen: self.chosen(slots, clock),
            none: "No matches this week. Try a different week or a shorter meeting.".into(),
            from: format!("Calendar · {into}"),
            review: review.into(),
        }
    }
}

/// What a search for a free time looked at.
fn checked(looked: &[String], guests: &[String]) -> String {
    let own = match looked {
        [] => "the meetings on this computer".to_owned(),
        [one] => format!("{one} availability"),
        [_, _] => "both calendars".to_owned(),
        _ => "your calendars".to_owned(),
    };
    if guests.is_empty() {
        format!("I checked {own}.")
    } else {
        let whose = names(guests);
        format!("I checked {own}. Togle can’t see the calendar of {whose}.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{meetings::agenda::entries, services::Calendars};
    use togle_session::{
        Meeting,
        planner::{Keeper, agenda::week, direct::DirectEvent},
    };

    /// Tuesday, 2026-09-15, 9:15 in Berlin.
    fn clock() -> Clock {
        Clock {
            now: 1_789_456_500,
            zone: chrono_tz::Europe::Berlin,
        }
    }

    /// Minutes after now, a length, a title and the guests.
    fn list(rows: &[(i64, u32, &str, &[&str])]) -> Vec<Entry> {
        let events: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(at, (after, minutes, title, guests))| DirectEvent {
                id: at.to_string(),
                keeper: Keeper::Google,
                revision: String::new(),
                title: (*title).into(),
                start: clock().now + after * 60,
                minutes: *minutes,
                guests: guests.iter().map(|one| (*one).to_owned()).collect(),
                read_only: false,
            })
            .collect();
        let hides = Default::default();
        let calendars = Calendars {
            clock: clock(),
            agents: Vec::new(),
            direct: &[],
            events: &events,
            shared: Vec::new(),
            hides: &hides,
        };
        entries(&[] as &[Meeting], &calendars, &[], None, None)
    }

    #[test]
    fn each_day_offers_its_first_free_time_from_ten() {
        let clock = clock();
        let all = list(&[
            // 9:30 to 9:45 and 10:00 to 10:30 today, and the whole morning
            // from 10 tomorrow.
            (15, 15, "Team standup", &[]),
            (45, 30, "Storefront review", &[]),
            (24 * 60 + 45, 8 * 60, "Workshop", &[]),
        ]);
        let found = slots(&all, &week(clock.today()), 30, &clock);
        let times: Vec<_> = found.iter().map(|slot| clock.time(slot.start)).collect();
        // Today from 10:30, tomorrow before the workshop, then Thursday at 10.
        assert_eq!(times, ["10:30 AM", "8:30 AM", "10:00 AM"]);
        let days: Vec<_> = found.iter().map(|slot| slot.day).collect();
        assert_eq!(days, [1, 2, 3]);
        // Nothing is offered for days that are over.
        let monday = clock.today() - Days::new(8);
        assert!(slots(&all, &week(monday), 30, &clock).is_empty());
        // Nor more than 30 days ahead.
        let later = clock.today() + Days::new(35);
        assert!(slots(&all, &week(later), 30, &clock).is_empty());
        // Nobody has eleven free hours in a day of nine and a half.
        assert!(slots(&all, &week(clock.today()), 660, &clock).is_empty());
    }

    #[test]
    fn frequent_groups_come_first_without_the_person_themselves() {
        let (maya, leo, me) = ("maya@example.com", "leo@example.com", "Me@example.com");
        let all = list(&[
            (0, 30, "A", &[leo]),
            (60, 30, "B", &[leo, maya, me]),
            (120, 30, "C", &[maya, leo]),
            (180, 30, "D", &["a@x.de", "b@x.de", "c@x.de", "d@x.de"]),
        ]);
        let groups = groups(&all, &["me@example.com".into()]);
        assert_eq!(
            groups,
            [vec![leo.to_owned(), maya.into()], vec![leo.into()]]
        );
        let mut finding = Finding::default();
        let (names, chosen) = finding.who(&groups);
        assert_eq!(names, ["No guests", "Leo and Maya", "Leo"]);
        assert_eq!(chosen, 0);
        finding.take_who(&groups, 1);
        assert_eq!(finding.who(&groups).1, 1);
        finding.take_who(&groups, 0);
        assert_eq!(finding.who(&groups).1, 0);
        finding.take_who(&groups, 2);
        assert_eq!(finding.who(&groups).1, 2);
    }

    /// CAL-08: a search without guests stays without them, and opening it
    /// again forgets the guests of the last one.
    #[test]
    fn a_new_search_has_no_guests() {
        let clock = clock();
        let all = list(&[(15, 15, "Team standup", &["leo@example.com"])]);
        let groups = groups(&all, &[]);
        let found = slots(&all, &week(clock.today()), 30, &clock);
        let mut finding = Finding::default();
        finding.toggle();
        let alone = finding.found(&groups, &found, &clock).unwrap();
        assert!(alone.guests.is_empty());
        let page = finding.page(&groups, &found, &["Work".into()], "Google", &clock);
        assert_eq!(
            (page.who.as_str(), page.review.as_str()),
            ("No guests", "Review event")
        );
        assert_eq!(page.checked, "I checked Work availability.");
        finding.take_who(&groups, 1);
        let page = finding.page(&groups, &found, &["Work".into()], "Google", &clock);
        assert_eq!(page.review, "Review invite");
        finding.close();
        finding.toggle();
        assert!(
            finding
                .found(&groups, &found, &clock)
                .unwrap()
                .guests
                .is_empty()
        );
    }

    #[test]
    fn a_found_time_goes_into_the_invitation() {
        let clock = clock();
        let all = list(&[(15, 15, "Team standup", &["leo@example.com"])]);
        let groups = groups(&all, &[]);
        let found = slots(&all, &week(clock.today()), 45, &clock);
        let mut finding = Finding::default();
        finding.toggle();
        finding.take_minutes(2);
        finding.take_who(&groups, 1);
        finding.take(found.get(1), &clock);
        let both = ["Work".to_owned(), "Personal".to_owned()];
        let page = finding.page(&groups, &found, &both, "Google", &clock);
        assert_eq!((page.who.as_str(), page.length.as_str()), ("Leo", "45 min"));
        assert_eq!(page.slots[1].date, "Wed, Sep 16");
        assert_eq!(page.slots[1].range, "10:00 – 10:45 AM");
        assert_eq!(page.chosen, Some(1));
        assert_eq!(page.from, "Calendar · Google");
        assert_eq!(
            page.checked,
            "I checked both calendars. Togle can’t see the calendar of Leo."
        );
        let ready = finding.found(&groups, &found, &clock).unwrap();
        assert_eq!((ready.start, ready.minutes), (found[1].start, 45));
        assert_eq!(ready.guests, ["leo@example.com"]);
        assert!(finding.found(&groups, &[], &clock).is_none());
    }
}
