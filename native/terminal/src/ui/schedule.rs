//! Date and run labels for the Scheduled tab on both desktop and phone.
pub mod form;
pub mod paired;
use chrono::DateTime;
use chrono_tz::Tz;
use togle_session::{JobState, Repeat};

pub struct Proposal {
    pub title: String,
    pub instructions: String,
    pub first_day: String,
    pub repeat: Repeat,
    pub time: String,
}

pub use togle_session::schedules::chat::new_task;
pub fn proposal(prompt: &str, timezone: &str, now: i64) -> Option<Proposal> {
    let (instructions, when) = new_task(prompt)?;
    let repeat = when.repeat.unwrap_or(Repeat::Once);
    // Leave the date empty when the time is invalid. A default date here
    // could appear to confirm a different day from the one the user asked for.
    let first_day = togle_session::schedules::timing::first_day(&when, timezone, repeat, None, now)
        .unwrap_or_default();
    Some(Proposal {
        title: instructions.clone(),
        instructions,
        first_day,
        time: when.time,
        repeat,
    })
}

pub fn repeat_label(repeat: Repeat) -> &'static str {
    match repeat {
        Repeat::Once => "Once",
        Repeat::Daily => "Daily",
        Repeat::Weekdays => "Weekdays",
        Repeat::Every30Minutes => "Every 30 minutes",
    }
}

pub fn state_label(state: JobState) -> &'static str {
    match state {
        JobState::Starting => "Starting",
        JobState::Working => "Working",
        JobState::Finished => "Finished",
        JobState::Failed => "Run failed",
        JobState::Interrupted => "Interrupted",
        JobState::Skipped => "Skipped",
    }
}

pub fn local_stamp(at: i64, timezone: &str) -> Option<DateTime<Tz>> {
    let timezone = timezone.parse().unwrap_or(chrono_tz::UTC);
    DateTime::from_timestamp(at, 0).map(|time| time.with_timezone(&timezone))
}

pub fn date_label(at: i64, timezone: &str) -> String {
    local_stamp(at, timezone).map_or_else(
        || "Date unavailable".into(),
        |at| at.format("%b %-d at %-I:%M %p").to_string(),
    )
}

pub fn timing(repeat: Repeat, value: &str) -> String {
    let time = chrono::NaiveTime::parse_from_str(value, "%H:%M").map_or_else(
        |_| value.to_owned(),
        |time| time.format("%-I:%M %p").to_string(),
    );
    format!("{} at {time}", repeat_label(repeat))
}

use super::{
    Density,
    page::{Field, Select, SmallStyle, Words, actions, small_button},
};
use chrono::{Datelike, NaiveDate, NaiveTime, TimeZone, Weekday};
use egui::{TextEdit, Ui};

/// Scheduling always uses the worker's clock, even when the phone travels.
/// Like the host, choose the earlier instant for a repeated wall time and
/// reject a missing time during the daylight-saving jump.
pub fn wall_time(day: &str, time: &str, zone: &str) -> Option<DateTime<Tz>> {
    if day.len() != 10 || time.len() != 5 {
        return None;
    }
    let day = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    let time = NaiveTime::parse_from_str(time, "%H:%M").ok()?;
    zone.parse::<Tz>()
        .ok()?
        .from_local_datetime(&day.and_time(time))
        .earliest()
}

pub fn first_run(date: DateTime<Tz>, repeat: Repeat) -> Option<DateTime<Tz>> {
    if repeat != Repeat::Weekdays {
        return Some(date);
    }
    let days = match date.weekday() {
        Weekday::Sat => 2,
        Weekday::Sun => 1,
        _ => 0,
    };
    date.checked_add_days(chrono::Days::new(days))
}

fn advance(day: &mut String, time: &mut String, zone: &str) {
    if let Some(new) = wall_time(day, time, zone)
        .and_then(|at| at.checked_add_signed(chrono::Duration::minutes(15)))
    {
        *day = new.format("%Y-%m-%d").to_string();
        *time = new.format("%H:%M").to_string();
    }
}

fn date_input(ui: &mut Ui, label: &str, value: &mut String, hint: &str) {
    let name = ui.label(egui::RichText::new(label).font(crate::theme::semibold(14.)));
    ui.add_space(4.);
    let field = ui.add_sized(
        [ui.available_width(), 42.],
        TextEdit::singleline(value)
            .vertical_align(egui::Align::Center)
            .margin(egui::Margin::symmetric(9, 5))
            .hint_text(hint)
            .id_salt(label)
            .char_limit(hint.len())
            .desired_width(0.),
    );
    field.labelled_by(name.id);
}

/// Shared by both job editors. A wide desktop form has them in one row.
pub fn time_fields(
    ui: &mut Ui,
    density: Density,
    day: &mut String,
    time: &mut String,
    zone: &str,
    repeat: &mut Repeat,
) {
    let choices =
        [Repeat::Once, Repeat::Weekdays, Repeat::Daily].map(|rule| (rule, repeat_label(rule)));
    if density == Density::Desktop {
        return desktop_time(ui, &choices, day, time, zone, repeat);
    }
    ui.label(egui::RichText::new("When").font(crate::theme::semibold(15.)));
    ui.horizontal_wrapped(|ui| {
        if let Some(next) = super::tabs(ui, density, &choices, *repeat) {
            *repeat = next;
        }
    });
    ui.add_space(4.);
    ui.columns(2, |columns| {
        date_input(&mut columns[0], "Date", day, "YYYY-MM-DD");
        date_input(&mut columns[1], "Time", time, "HH:MM");
    });
    ui.add_space(3.);
    let today = zone
        .parse::<Tz>()
        .ok()
        .map(|zone| chrono::Utc::now().with_timezone(&zone).date_naive());
    actions(ui, density, |ui| {
        for (name, date) in [
            ("Today", today),
            ("Tomorrow", today.and_then(|d| d.succ_opt())),
        ] {
            let Some(text) = date.map(|date| date.to_string()) else {
                continue;
            };
            let style = if *day == text {
                SmallStyle::Main
            } else {
                SmallStyle::Plain
            };
            if small_button(ui, density, name, style, true).clicked() {
                *day = text;
            }
        }
        let known = wall_time(day, time, zone).is_some();
        if small_button(ui, density, "+15 min", SmallStyle::Plain, known).clicked() {
            advance(day, time, zone);
        }
    });
    ui.add_space(4.);
    if let Some(at) = wall_time(day, time, zone).and_then(|local| first_run(local, *repeat)) {
        ui.weak(format!("{} · {zone}", at.format("%a, %b %-d at %-I:%M %p")));
    } else {
        ui.colored_label(
            crate::theme::palette(ui.visuals()).danger,
            format!("Use YYYY-MM-DD and HH:MM in {zone}."),
        );
    }
}

fn desktop_time(
    ui: &mut Ui,
    choices: &[(Repeat, &str)],
    day: &mut String,
    time: &mut String,
    zone: &str,
    repeat: &mut Repeat,
) {
    let density = Density::Desktop;
    // Only a background agent runs this often, and nobody loses it here.
    let mut choices = choices.to_vec();
    if *repeat == Repeat::Every30Minutes {
        choices.push((*repeat, repeat_label(*repeat)));
    }
    let rule = |ui: &mut Ui, repeat: &mut Repeat| {
        let choices = &choices;
        let label = "Repeats";
        Select { label, choices }.show(ui, density, repeat);
    };
    let start = |columns: &mut [Ui], day: &mut String, time: &mut String| {
        Field::line("First day", "YYYY-MM-DD", 10).show(&mut columns[0], density, day);
        Field::line("Time", "HH:MM", 5).show(&mut columns[1], density, time);
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(10., 10.);
        if ui.available_width() > 430. {
            ui.columns(3, |columns| {
                rule(&mut columns[0], repeat);
                start(&mut columns[1..], day, time);
            });
        } else {
            rule(ui, repeat);
            ui.columns(2, |columns| start(columns, day, time));
        }
    });
    ui.add_space(6.);
    let first = wall_time(day, time, zone).and_then(|local| first_run(local, *repeat));
    if let Some(first) = first {
        let at = first.format("%a, %b %-d at %-I:%M %p");
        let past = first.timestamp() <= chrono::Utc::now().timestamp();
        let text = match (*repeat, past) {
            (Repeat::Once, _) => format!("{at} · {zone}"),
            (_, false) => format!("Starts {at} · {zone}"),
            (_, true) => format!("Started {at} · {zone}"),
        };
        Words::Note.show(ui, density, text);
    } else {
        let text = format!("Use YYYY-MM-DD and HH:MM in {zone}.");
        Words::Problem.show(ui, density, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redirect_only_new_unassigned_requests_and_carry_the_requested_time() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-18T08:30:00Z")
            .unwrap()
            .timestamp();
        let task = proposal("Review builds every weekday at 9", "Europe/Berlin", now).unwrap();
        assert_eq!(task.title, "Review builds");
        assert_eq!(task.instructions, task.title);
        assert_eq!(task.time, "09:00");
        assert_eq!(task.first_day, "2026-12-21");
        assert_eq!(task.repeat, Repeat::Weekdays);
        for prompt in [
            "move Review builds to 9 AM",
            "remove Review builds",
            "set up inbox and calendar",
            "schedule it",
        ] {
            assert!(new_task(prompt).is_none());
        }
        assert!(
            proposal("Review builds today at 9", "Europe/Berlin", now)
                .unwrap()
                .first_day
                .is_empty()
        );
    }
    #[test]
    fn day_shortcuts_and_weekdays_use_the_agents_zone() {
        let zone = "Europe/Berlin";
        let mut day = "2026-03-29".to_string();
        let mut time = "01:50".to_string();
        advance(&mut day, &mut time, zone);
        assert_eq!(time, "03:05");
        assert!(wall_time(&day, "02:15", zone).is_none());
        let weekend = wall_time(&day, &time, zone).unwrap();
        assert_eq!(
            first_run(weekend, Repeat::Weekdays)
                .unwrap()
                .format("%Y-%m-%d %H:%M")
                .to_string(),
            "2026-03-30 03:05"
        );
        assert_eq!(first_run(weekend, Repeat::Daily), Some(weekend));
        let mut time = "23:50".to_string();
        advance(&mut day, &mut time, zone);
        assert_eq!(time, "00:05");
        assert_eq!(day, "2026-03-30");
        assert!(wall_time("2026-02-30", "12:00", "UTC").is_none());
        assert!(wall_time("2026-02-04", "12:00", "XXX").is_none());
    }
}
