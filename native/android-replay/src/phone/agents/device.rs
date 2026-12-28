//! What this phone knows about one device. Its last list of sessions stays
//! while it does not answer. Only a fresh one lets this phone act there.
use super::{
    super::{DeviceTask, DeviceTasks, device_channel},
    program,
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_terminal::ui::{
    SessionNames, is_agent_report,
    roster::{DeviceLink, UpdateHelp},
};

/// A list grants something this long.
pub(super) const EXPIRE: Duration = Duration::from_secs(24);
/// After this time the page says that this phone connects again.
const RECENT: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Device {
    pub name: String,
    pub names: SessionNames,
    pub server: bool,
    /// When this phone asked it last, with or without an answer.
    pub checked: Option<Instant>,
    /// When it answered last.
    seen: Option<Instant>,
    pub report: Option<DeviceTasks>,
    /// Page requested on this host only. No page survives a new pairing.
    pub page: u16,
    pub selected_panes: BTreeMap<String, String>,
    /// It did not answer the last time.
    pub failed: bool,
    /// The channel opened but the session list timed out.
    pub list_timeout: bool,
    /// Only the first list read after losing contact gets a quicker retry.
    pub retry_early: bool,
    /// It runs another version of Togle.
    outdated: bool,
}

/// A title is meaningful only within one host's report. Keep it separate
/// from DeviceTask, whose unmodified title can be used to make a task.
#[derive(Clone, Copy)]
pub(in crate::phone) struct SessionHost<'a> {
    pub name: &'a str,
    pub server: bool,
    pub names: Option<&'a SessionNames>,
}

impl SessionHost<'_> {
    pub fn title<'a>(&'a self, row: &'a DeviceTask) -> &'a str {
        title(self.names, row)
    }
}

fn title<'a>(names: Option<&'a SessionNames>, row: &'a DeviceTask) -> &'a str {
    let title = if row.title.trim().is_empty() {
        program(row)
    } else {
        &row.title
    };
    names.map_or(title, |names| names.display(&row.key, title))
}

pub(super) fn owns_pane(task: &DeviceTask, id: &str) -> bool {
    task.remote_terminal
        && task
            .native_panes
            .as_ref()
            .is_some_and(|panes| panes.iter().any(|pane| pane.id == id))
}

impl Device {
    pub fn history(&self, now: Instant) -> Option<togle_session::SessionPage> {
        self.fresh(now)?
            .history
            .filter(|page| page.page == self.page && page.browsable())
    }

    pub fn show_page(&mut self, now: Instant, page: u16) -> bool {
        if !self
            .history(now)
            .is_some_and(|current| current.can_show(page))
        {
            return false;
        }
        self.page = page;
        self.ask_again();
        true
    }

    /// The list, while this phone may still act on it.
    pub fn fresh(&self, now: Instant) -> Option<&DeviceTasks> {
        let current = self
            .checked
            .is_some_and(|at| now.saturating_duration_since(at) < EXPIRE);
        self.report
            .as_ref()
            .filter(|_| current && !self.is_silent())
    }

    /// It answered neither the last time nor since then.
    pub fn is_silent(&self) -> bool {
        self.failed || self.outdated
    }

    /// Why it does not answer, once it is silent.
    pub fn silence(&self) -> String {
        if self.outdated {
            let help = UpdateHelp::of(device_channel());
            return help.text(self.server).to_owned();
        }
        if self.list_timeout {
            return format!("{} didn’t return its session list.", self.name);
        }
        format!("{} is offline.", self.name)
    }

    pub fn is_outdated(&self) -> bool {
        self.outdated
    }

    pub fn link(&self, now: Instant) -> DeviceLink {
        let recent = self
            .seen
            .is_some_and(|at| now.saturating_duration_since(at) < RECENT);
        match self.report {
            _ if self.outdated => DeviceLink::Update,
            _ if self.failed => DeviceLink::Offline,
            Some(_) if recent => DeviceLink::Online,
            _ => DeviceLink::Connecting,
        }
    }

    pub fn session(&self, key: &str) -> Option<&DeviceTask> {
        let mut rows = self.report.iter().flat_map(|report| &report.tasks);
        rows.find(|row| row.key == key)
    }

    pub fn title<'a>(&'a self, row: &'a DeviceTask) -> &'a str {
        title(Some(&self.names), row)
    }

    pub fn received(&mut self, report: &DeviceTasks, now: Instant) {
        self.checked = Some(now);
        if let Some(history) = report.history {
            // A different request on the same device may have been in
            // flight when the person changed pages. Refresh immediately.
            if history.page != self.page {
                self.checked = None;
            }
        } else {
            self.page = 0;
        }
        self.seen = Some(now);
        self.failed = false;
        self.list_timeout = false;
        self.retry_early = false;
        self.outdated = false;
        self.selected_panes.retain(|key, id| {
            let mut rows = report.tasks.iter();
            rows.any(|task| task.key == *key && owns_pane(task, id))
        });
        let agents = report.tasks.iter();
        let agents = agents.filter(|task| is_agent_report(&task.agent, task.can_read));
        self.names = SessionNames::new(agents.map(|task| (&task.key, &task.title)));
        self.report = Some(report.clone());
    }

    /// It did not answer. What it said last stays, without what it grants.
    pub fn lost(&mut self, now: Instant) {
        self.checked = Some(now);
        if !self.failed {
            self.retry_early = !self.outdated;
        }
        self.failed = true;
        self.list_timeout = false;
        let Some(report) = &mut self.report else {
            return;
        };
        report.agent_setup = false;
        for row in &mut report.tasks {
            row.go_offline();
        }
    }

    pub fn needs_update(&mut self, now: Instant) {
        self.outdated = true;
        self.retry_early = false;
        self.lost(now);
    }

    /// It answered something else, so its list can come again.
    pub fn back(&mut self) {
        self.outdated = false;
        self.ask_again();
    }

    /// Ask it again before anything opens.
    pub fn ask_again(&mut self) {
        self.checked = None;
        self.failed = false;
        self.list_timeout = false;
        self.retry_early = false;
    }
}
