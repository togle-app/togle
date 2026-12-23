//! Sort meetings by absolute start. Anchor the calendar strip, day filters
//! and event labels to the viewer even as sources come and go.
use super::{Origin, ProjectCalendar};
use crate::ui::page::{ButtonStyle, button};
use chrono::{DateTime, Local, Utc};
use togle_session::group_reports::{Preparation, ProjectEvent};

/// Remote preparation stays on the calendar owner. The controller keeps
/// permission checks, pending requests and navigation on the viewing device.
pub fn prepare_event(
    ui: &mut egui::Ui,
    density: crate::ui::Density,
    host: &str,
    event: &ProjectEvent,
    ready: bool,
    pending: bool,
) -> Option<Preparation> {
    let action = event.prepare.as_ref()?;
    let target = action.target()?;
    let busy = action.working || pending;
    let (status, label) = if busy {
        (format!("Preparing on {host}."), "Preparing…")
    } else if action.failed {
        (
            format!("{host} couldn’t finish preparation."),
            "Try preparation again",
        )
    } else if action.ready_for_review {
        (
            format!("Preparation is ready for review on {host}."),
            "Prepare again",
        )
    } else {
        (
            format!("Preparation runs on {host}."),
            if event.preparation.is_some() {
                "Update preparation"
            } else {
                "Prepare meeting"
            },
        )
    };
    ui.add_space(12.);
    ui.weak(status);
    button(ui, density, label, ButtonStyle::Secondary, ready && !busy)
        .clicked()
        .then_some(target)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalendarKey {
    pub host: String,
    pub id: u64,
}
impl CalendarKey {
    /// Color is decorative. All filtering and navigation use the full key.
    pub fn color_id(&self) -> u64 {
        egui::Id::new(self).value()
    }
}

#[derive(Clone, Debug)]
pub struct Event<'a> {
    pub host: Origin<'a>,
    pub data: ProjectEvent,
}
impl Event<'_> {
    pub fn calendar(&self) -> Option<CalendarKey> {
        Some(CalendarKey {
            host: self.host.id.to_owned(),
            id: self.data.calendar?,
        })
    }
}

#[derive(Default)]
pub struct Calendar<'a> {
    pub checks: super::CheckList,
    pub items: Vec<Event<'a>>,
    pub today: String,
    pub timezone: String,
    pub sources: usize,
}

impl<'a> Calendar<'a> {
    pub fn collect(sources: impl IntoIterator<Item = (Origin<'a>, &'a ProjectCalendar)>) -> Self {
        let mut list = Self::default();
        for (host, calendar) in sources {
            list.sources += 1;
            list.checks.shared(host, &calendar.checks);
            list.items.extend(calendar.items.iter().map(|event| Event {
                host,
                data: event.clone(),
            }));
        }
        if list.sources > 0 {
            // A lone VPS may be in another day or time zone. Choosing its
            // clock would move an event whenever a second source reconnects.
            let today = Local::now();
            list.today = today.date_naive().to_string();
            list.timezone = "Local time".into();
            for event in &mut list.items {
                let row = &mut event.data;
                if let Some(start) = row
                    .start
                    .and_then(|s| DateTime::<Utc>::from_timestamp(s, 0))
                {
                    let local = start.with_timezone(&Local);
                    row.day = local.date_naive().to_string();
                    row.time = local.format("%-I:%M %p").to_string();
                    row.when = local.format("%a, %b %-d · %H:%M %:z").to_string();
                } else {
                    // Older hosts can supply only a human-readable timestamp.
                    // Keep that label out of day filters in other time zones.
                    row.day.clear();
                    row.time.clear();
                }
            }
        }
        list.items
            .sort_by_key(|row| row.data.start.unwrap_or(i64::MAX));
        list
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct EventKey {
    key: Option<String>,
    host: String,
    meeting: Option<u64>,
    calendar: Option<u64>,
    start: Option<i64>,
    title: String,
    when: String,
    source: String,
}

impl EventKey {
    pub fn for_event(host: &str, event: &ProjectEvent) -> Self {
        Self {
            key: event.key.clone(),
            host: host.into(),
            meeting: event.prepare.as_ref().map(|p| p.meeting),
            calendar: event.calendar,
            start: event.start,
            title: event.title.clone(),
            when: event.when.clone(),
            source: event.source.clone(),
        }
    }

    pub fn matches(&self, host: &str, event: &ProjectEvent) -> bool {
        self.key == event.key
            && self.host == host
            && self.meeting == event.prepare.as_ref().map(|p| p.meeting)
            && self.calendar == event.calendar
            && self.start == event.start
            && self.title == event.title
            && (self.start.is_some() || self.when == event.when)
            && self.source == event.source
    }
}

impl EventKey {
    pub fn device(&self) -> &str {
        &self.host
    }
    pub fn resolve<'a, 'b>(&self, calendar: &'a Calendar<'b>) -> Option<&'a Event<'b>> {
        let mut found = calendar
            .items
            .iter()
            .filter(|entry| self.matches(entry.host.id, &entry.data));
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }
}
