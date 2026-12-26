//! The fields that every form for a schedule has, with the building blocks of
//! the other dialogs for new work.
use super::{advance, first_run, repeat_label, wall_time};
use crate::{
    pages::{
        route::warning,
        tree::form::{Choices, Fields},
    },
    ui::{AgentMark, MenuItem, wide_menu},
    view::*,
};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use egui::{Id, Popup, Response};
use taffy::prelude::AlignItems;
use togle_session::Repeat;

/// Where the title is written.
pub fn title() -> Id {
    Id::new("schedule-title")
}

/// Where the instructions are written.
pub fn work() -> Id {
    Id::new("schedule-work")
}

/// The list of agents, for [`pick`].
pub const AGENT: &str = "schedule-agent";

/// What someone chose about the time. The day and the time themselves are
/// written in their fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum When {
    Repeat(Repeat),
    /// The first day, as YYYY-MM-DD.
    Day(String),
    /// A quarter of an hour later.
    Later,
}

/// The first run of a schedule and how often it comes back. The clock is the
/// one of the computer that does the work.
pub struct Time<'a> {
    pub day: &'a mut String,
    pub time: &'a mut String,
    pub zone: &'a str,
    pub repeat: &'a mut Repeat,
}

impl Time<'_> {
    pub fn set(self, when: When) {
        match when {
            When::Repeat(repeat) => *self.repeat = repeat,
            When::Day(day) => *self.day = day,
            When::Later => advance(self.day, self.time, self.zone),
        }
    }
}

/// What the first run is in words, once someone wrote a day and a time.
fn starts(first: DateTime<Tz>, repeat: Repeat, zone: &str) -> String {
    let at = first.format("%a, %b %-d at %-I:%M %p");
    let past = first.timestamp() <= Utc::now().timestamp();
    match (repeat, past) {
        (Repeat::Once, _) => format!("{at} · {zone}"),
        (_, false) => format!("Starts {at} · {zone}"),
        (_, true) => format!("Started {at} · {zone}"),
    }
}

/// How often it runs, and its first day and time.
pub fn times<'a, A>(form: Fields, of: Time<'a>, set: impl Fn(When) -> A) -> El<'a, A> {
    let p = form.p;
    let Time {
        day,
        time,
        zone,
        repeat,
    } = of;
    let repeat = *repeat;
    let mut rules = vec![Repeat::Once, Repeat::Weekdays, Repeat::Daily];
    // Another rule comes from Geni or an agent, and nobody loses it here.
    if !rules.contains(&repeat) {
        rules.push(repeat);
    }
    let rules = rules
        .into_iter()
        .map(|rule| (rule, repeat_label(rule), None));
    let rules = seg(p, &repeat, rules, |rule| set(When::Repeat(rule)));

    let first = wall_time(day, time, zone);
    let known = first.is_some();
    let note = match first.and_then(|at| first_run(at, repeat)) {
        Some(first) => small(p, starts(first, repeat, zone)),
        None => warning(p, format!("Use YYYY-MM-DD and HH:MM in {zone}.")).m(0.),
    };
    let today = zone.parse::<Tz>().ok();
    let today = today.map(|zone| Utc::now().with_timezone(&zone).date_naive());
    let days = [
        ("Today", today),
        ("Tomorrow", today.and_then(|day| day.succ_opt())),
    ];
    let days = days.into_iter().filter_map(|(words, date)| {
        let date = date?.to_string();
        let on = *day == date;
        let look = if on { Look::Soft } else { Look::Outline };
        let button = btn(p, look, words).selected(on);
        Some(button.on(set(When::Day(date))))
    });
    let mut quick: Vec<_> = days.collect();
    let later = btn(p, Look::Outline, "+15 min").disabled(!known);
    quick.push(later.on(set(When::Later)));

    let gap = if form.narrow { 6. } else { 9. };
    let fields = flex().align(AlignItems::START).gap(gap).kids([
        form.line(Id::new("schedule-day"), "Date", day, "YYYY-MM-DD"),
        form.line(Id::new("schedule-time"), "Time", time, "HH:MM"),
    ]);
    form.rows().kids([
        titled(p, "Repeats", flex().kid(rules), None),
        fields,
        block().kids([flex().wrap().gap(6.).kids(quick), note.mt(9.)]),
    ])
}

/// One of the agents that can do the work.
pub struct Worker {
    pub name: String,
    /// What is left of its plan, or why it can't take the work.
    pub note: String,
    pub free: bool,
}

/// The agent, whose list [`pick`] opens.
pub fn agents<'a, A>(
    form: Fields,
    workers: &[Worker],
    at: Option<usize>,
    mark: Option<AgentMark>,
) -> El<'a, A> {
    let chosen = at.and_then(|at| workers.get(at));
    let name = chosen.map_or("Choose an agent", |worker| worker.name.as_str());
    let shown = Choices::new([name], Some(0));
    form.agent(AGENT, "Agent", &shown, mark)
}

/// The list of the agents. Nobody can take one that has no room for work.
pub fn pick(answer: Option<&Response>, workers: &[Worker], at: Option<usize>) -> Option<usize> {
    let answer = answer.filter(|_| !workers.is_empty())?;
    let wide = (answer.rect.width() - 14.).max(170.);
    let popup = Popup::menu(answer).gap(4.);
    wide_menu(popup, answer, wide, |ui| {
        let mut taken = None;
        for (index, worker) in workers.iter().enumerate() {
            let closed = format!("{} · {}", worker.name, worker.note);
            let item = MenuItem::new(&worker.name)
                .note(&worker.note)
                .checked(at == Some(index));
            let item = match worker.free {
                true => item,
                false => item.label_for(&closed),
            };
            if item.show(ui, worker.free) {
                taken = Some(index);
            }
        }
        taken
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{Density, probe::Probe};

    struct Plan {
        day: String,
        time: String,
        repeat: Repeat,
    }

    impl Plan {
        fn time(&mut self) -> Time<'_> {
            Time {
                day: &mut self.day,
                time: &mut self.time,
                zone: "UTC",
                repeat: &mut self.repeat,
            }
        }

        fn draw(&mut self, ui: &mut egui::Ui) {
            let form = Fields::new(ui.ctx());
            let seen = show_flow(ui, times(form, self.time(), |when| when));
            for when in seen.actions {
                self.time().set(when);
            }
        }
    }

    #[test]
    fn the_day_the_time_and_the_rule_change_with_one_press() {
        for density in [Density::Touch, Density::Desktop] {
            let mut plan = Plan {
                day: "2040-04-13".into(),
                time: "23:50".into(),
                repeat: Repeat::Once,
            };
            let mut probe = Probe::new(density);
            probe.show(|ui| plan.draw(ui));
            assert_eq!(probe.value("Date"), Some("2040-04-13"));
            assert!(probe.says("Fri, Apr 13 at 11:50 PM · UTC"));
            assert!(!probe.offers("Every 30 minutes"));
            probe.press("+15 min", |ui| plan.draw(ui));
            assert_eq!((&*plan.day, &*plan.time), ("2040-04-14", "00:05"));
            // A weekend waits for Monday.
            probe.press("Weekdays", |ui| plan.draw(ui));
            assert_eq!(plan.repeat, Repeat::Weekdays);
            assert!(probe.says("Starts Mon, Apr 16 at 12:05 AM · UTC"));
            let today = Utc::now().date_naive().to_string();
            probe.press("Today", |ui| plan.draw(ui));
            assert!(plan.day >= today);

            plan.time = "25:00".into();
            probe.show(|ui| plan.draw(ui));
            assert!(probe.says("Use YYYY-MM-DD and HH:MM in UTC."));
            assert!(!probe.offers("+15 min"));
        }
    }

    #[test]
    fn a_rule_that_nobody_can_choose_stays_in_sight() {
        let mut plan = Plan {
            day: "2040-04-13".into(),
            time: "09:00".into(),
            repeat: Repeat::Every30Minutes,
        };
        let mut probe = Probe::new(Density::Desktop);
        probe.show(|ui| plan.draw(ui));
        assert!(probe.offers("Every 30 minutes"));
        assert_eq!(plan.repeat, Repeat::Every30Minutes);
    }
}
