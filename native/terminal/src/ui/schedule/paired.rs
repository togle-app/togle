//! Schedule menus belong to one host, one grant and one job revision. A
//! refreshed report, even from a host with the same name, cannot retarget a tap.
mod editor;
#[cfg(test)]
mod fixtures;
mod picker;
use crate::ui::schedule;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{SystemTime, UNIX_EPOCH};
use togle_session::schedules::remote::{ProjectSchedule, Request};
use togle_session::{
    Repeat,
    schedules::{Action, Change, Create, Manage, Managed, Management},
};

/// A short-lived view of precisely one paired device and its shared project.
#[derive(Clone, Copy)]
pub struct Report<'a> {
    pub device: &'a str,
    pub name: &'a str,
    pub server: bool,
    pub scheduled: &'a [ProjectSchedule],
    pub schedule_setup: Option<&'a togle_session::schedules::Setup>,
}
pub struct Status<'a> {
    pub saving: bool,
    pub checking: bool,
    pub error: Option<&'a str>,
    /// Only the desktop may offer its own editor.
    pub local: Option<Local<'a>>,
}

pub struct Local<'a> {
    pub name: &'a str,
    pub agents: Vec<String>,
    pub ready: bool,
    pub alone: bool,
    pub timezone: &'a str,
}

pub enum Event {
    Change(String, Request),
    Here(String),
}
fn title_matches(title: &str, query: &str) -> bool {
    query.is_empty() || title.to_lowercase().contains(query)
}

pub fn schedule_caption(enabled: bool, next: Option<i64>, state: Option<&str>, now: i64) -> String {
    if !enabled {
        return "Paused".into();
    }
    if let Some(next) = next {
        let minutes = next.saturating_sub(now).max(0) / 60;
        return match minutes {
            0 if next > now => "In less than a minute".to_owned(),
            0 => "Due now".to_owned(),
            1..=59 => format!("In {minutes} min"),
            60..=1439 => format!("In {} h", minutes / 60),
            1440..=2879 => "In 1 day".into(),
            _ => format!("In {} days", minutes / 1440),
        };
    }
    state.unwrap_or("Scheduled").to_owned()
}

#[derive(Clone, Default)]
pub struct Schedules {
    creator: editor::Creator,
}

/// One schedule on a paired device. It acts on the exact revision it shows.
pub struct Entry<'a> {
    pub device: &'a str,
    pub name: &'a str,
    pub server: bool,
    pub job: &'a ProjectSchedule,
    /// What the pages know it by.
    pub id: u64,
    /// It had its only run.
    pub recent: bool,
    caption: String,
    managed: Option<Managed>,
}

/// The number of a schedule on the pages. Its computer sends one only together
/// with the right to see more, so any other gets one from its name.
fn number(rows: &[ProjectSchedule], at: usize) -> u64 {
    let job = &rows[at];
    if let Some(details) = &job.details {
        return details.target.id;
    }
    let before = rows[..at].iter();
    let twins = before.filter(|one| one.details.is_none() && one.title == job.title);
    let mut hasher = DefaultHasher::new();
    (&job.title, twins.count()).hash(&mut hasher);
    // No computer counts this far.
    hasher.finish() | 1 << 63
}

impl<'a> Entry<'a> {
    /// Whether this computer may also edit or remove it.
    pub fn managed(&self) -> bool {
        self.managed.is_some()
    }

    pub fn allows(&self, action: Action) -> bool {
        self.job.details.as_ref().is_some_and(|details| {
            let available = details.availability(self.job.enabled, self.job.next);
            available.allows(action)
        })
    }

    pub fn change(&self, action: Action) -> Option<Event> {
        let target = self.job.details.as_ref()?.target.clone();
        let request = Request::Change(Change { target, action });
        Some(Event::Change(self.device.into(), request))
    }

    pub fn manage(&self, action: Management) -> Option<Event> {
        let job = self.managed.clone()?;
        let request = Request::Manage(Box::new(Manage { job, action }));
        Some(Event::Change(self.device.into(), request))
    }

    fn new(report: &Report<'a>, at: usize, now: i64) -> Self {
        let job = &report.scheduled[at];
        let mut recent = false;
        let mut caption = schedule_caption(job.enabled, job.next, job.state.as_deref(), now);
        if let Some(details) = &job.details {
            let status = details.availability(job.enabled, job.next);
            recent = status.consumed && !status.busy;
            let timing = if details.repeat == Repeat::Every30Minutes {
                schedule::repeat_label(details.repeat).to_string()
            } else {
                schedule::timing(details.repeat, &details.time)
            };
            let state = if let Some(run) = details.history.first().filter(|_| recent || status.busy)
            {
                schedule::state_label(run.state).to_owned()
            } else {
                caption
            };
            caption = format!("{state} · {timing}");
        }
        let managed = job.details.as_ref().and_then(|details| {
            let setup = report.schedule_setup?;
            setup.managed.contains(&details.target).then(|| Managed {
                target: details.target.clone(),
                grant: setup.grant.clone(),
            })
        });
        Self {
            device: report.device,
            name: report.name,
            server: report.server,
            managed,
            job,
            id: number(report.scheduled, at),
            caption,
            recent,
        }
    }
}

/// The schedules that match, with the next one first.
pub fn entries<'a>(reports: &[Report<'a>], query: &str, enabled: Option<bool>) -> Vec<Entry<'a>> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64);
    let mut entries = reports
        .iter()
        .flat_map(|report| {
            let jobs = 0..report.scheduled.len();
            jobs.map(move |at| Entry::new(report, at, now))
        })
        .filter(|entry| {
            enabled.is_none_or(|on| !entry.recent && on == entry.job.enabled)
                && (title_matches(&entry.job.title, query)
                    || title_matches(&entry.caption, query)
                    || title_matches(entry.name, query))
        })
        .collect::<Vec<_>>();
    entries.sort_by_key(|entry| {
        (
            entry.recent,
            !entry.job.enabled,
            entry.job.next.unwrap_or(i64::MAX),
        )
    });
    entries
}

impl Schedules {
    pub fn propose(&mut self, host: Option<String>, instructions: String) {
        self.creator.propose(host, instructions);
    }

    pub fn propose_from_geni(&mut self, device: &str, name: &str, instructions: String) {
        if !self.creator.active() {
            let (origin, task) = picker::Origin::from_prompt(device, name, instructions);
            self.propose(None, task);
            self.creator.geni_host = Some(origin);
        }
    }
    /// Both clients restrict allowance reads to the open picker or its chosen host.
    pub fn reviewing(&self, device: &str, name: &str, server: bool, grant: &str) -> bool {
        self.creator.reviewing(device, name, server, grant)
    }
    pub fn active(&self) -> bool {
        self.creator.active()
    }
    pub fn editing(&self) -> bool {
        self.creator.editing()
    }
    pub fn edit(&mut self, host: String, job: Managed, task: Create) -> bool {
        if self.creator.active() {
            return false;
        }
        self.creator.edit(host, job, task);
        true
    }
    pub fn saved(&mut self, host: &str) -> bool {
        self.creator.saved(host)
    }
    /// The steps to a new schedule or to a changed one, over the page.
    pub fn steps(
        &mut self,
        ctx: &egui::Context,
        reports: &[Report<'_>],
        feeds: &Status<'_>,
    ) -> Option<Event> {
        self.creator.show(ctx, reports, feeds)
    }
}
