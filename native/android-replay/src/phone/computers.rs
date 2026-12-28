//! The paired computers and the agents that run on them, as Today and Devices
//! show them.
use super::{DeviceTask, Phone, agents::SessionHost, device_channel};
use std::time::Instant;
use togle_native_terminal::{
    pages::{
        accounts::trouble,
        computers::{Agent, Computer, Reported, kind, ordered, reached, routine, unnamed_accounts},
    },
    ui::{
        SessionStatus, is_agent_report,
        roster::{DeviceLink, UpdateHelp},
    },
};
use togle_session::{
    Service,
    group_reports::{Page, Status},
};

/// The state that its card shows, which is the one of its terminal.
fn status(row: &DeviceTask) -> SessionStatus {
    SessionStatus::from_report(row.standing().state, false)
}

/// Its agent runs over there now, in Togle or in a window of its own.
fn runs(row: &DeviceTask) -> bool {
    is_agent_report(&row.agent, row.can_read)
        && (row.remote_terminal || row.elsewhere || row.mine)
        && !matches!(status(row), SessionStatus::Stopped | SessionStatus::Offline)
}

pub(super) fn agent(device: &str, host: &SessionHost<'_>, row: &DeviceTask) -> Agent {
    Agent::reported(Reported {
        device,
        key: &row.key,
        agent: &row.agent,
        title: host.title(row),
        account: row.profile_label.as_deref(),
        status: status(row),
        archived: row.archived,
        reads: row.can_read,
    })
}

impl Phone {
    /// The computer that manages the group comes first, as in every list.
    pub(super) fn computers(&self, now: Instant) -> Vec<Computer> {
        let computers = self.devices.iter().enumerate().map(|(index, (id, _))| {
            let host = self.agents.host(id);
            let link = self.agents.link(id, now);
            let report = self.agents.last_report(id);
            let rows = report.iter().flat_map(|report| &report.tasks);
            let agents = rows
                .filter(|row| runs(row))
                .map(|row| agent(id, &host, row));
            let mut accounts = self.accounts_of(id);
            if accounts.is_empty()
                && let Some(report) = report
            {
                accounts = unnamed_accounts(Status {
                    inbox: report
                        .project_inbox
                        .then(|| report.open_inbox.unwrap_or_default()),
                    calendar: report.project_calendar,
                });
            }
            Computer {
                device: Some(id.clone()),
                name: host.name.to_owned(),
                system: if index == 0 && !host.server {
                    "Managing computer".to_owned()
                } else {
                    kind(host.server).to_owned()
                },
                server: host.server,
                online: link == DeviceLink::Online,
                connects: link == DeviceLink::Connecting,
                accounts,
                routines: self.routines_of(id),
                agents: ordered(agents.collect()),
            }
        });
        computers.collect()
    }

    /// Why nobody can use a computer that answers, or None when they can.
    pub(super) fn connection_help(&self, device: &str, now: Instant) -> Option<&'static str> {
        if self.agents.list_timed_out(device) {
            return Some(
                "The device connected but didn’t return its session list. Check for a pending Togle update there, then reconnect.",
            );
        }
        let link = self.agents.link(device, now);
        (link == DeviceLink::Update)
            .then(|| UpdateHelp::of(device_channel()).text(self.agents.is_server(device)))
    }

    /// The accounts that its agents read, as their last checks name them.
    fn accounts_of(&self, device: &str) -> Vec<(Service, String)> {
        let mut accounts = Vec::new();
        for page in [Page::Inbox, Page::Meetings] {
            let feed = self.services.feed(page);
            let live = feed.last().filter(|(host, _)| host.id == device);
            let live = live.flat_map(|(_, report)| report.checks());
            let away = feed.away().filter(|(host, _)| host.id == device);
            let away = away.flat_map(|(_, checks)| checks);
            for check in live.chain(away).filter(|check| check.enabled) {
                let account = (check.service, reached(check.service, &check.source));
                if !accounts.contains(&account) {
                    accounts.push(account);
                }
            }
        }
        accounts
    }

    /// The ones of [`Self::accounts_of`] whose last check needs a look.
    pub(super) fn broken_accounts(&self, device: &str) -> Vec<(Service, String)> {
        let feeds = [Page::Inbox, Page::Meetings].map(|page| self.services.feed(page));
        let mut broken = Vec::new();
        for feed in feeds {
            let live = feed.last().filter(|(host, _)| host.id == device);
            let checks = live.flat_map(|(host, report)| {
                let checks = report.checks().iter();
                checks.filter(|check| trouble(check, host.name).is_some())
            });
            let named = checks.map(|check| (check.service, reached(check.service, &check.source)));
            broken.extend(named);
        }
        broken
    }

    /// When the scheduled work of a computer starts.
    fn routines_of(&self, device: &str) -> Vec<String> {
        let own = self
            .task_feeds
            .known()
            .filter(|report| report.device == device);
        let jobs = own.flat_map(|report| &report.tasks.scheduled);
        let jobs = jobs.filter(|job| job.enabled);
        let words = jobs.filter_map(|job| {
            let details = job.details.as_ref()?;
            Some(routine(details.repeat, &details.time))
        });
        words.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use togle_native_terminal::view::State;

    fn row(extra: Value) -> DeviceTask {
        let mut row = json!({"key": "9", "agent": "claude", "title": "Export", "folder": "",
            "state": "idle", "canRead": true});
        let fields = extra.as_object().unwrap().clone();
        row.as_object_mut().unwrap().extend(fields);
        serde_json::from_value(row).unwrap()
    }

    #[test]
    fn only_agents_that_run_over_there_are_listed() {
        assert!(runs(&row(json!({"remoteTerminal": true}))));
        assert!(runs(&row(
            json!({"nativeElsewhere": true, "state": "working"})
        )));
        assert!(runs(&row(json!({"mine": true}))));
        // A saved conversation, one that ended, a plain terminal and one whose
        // computer does not answer.
        assert!(!runs(&row(json!({}))));
        assert!(!runs(&row(json!({"mine": true, "state": "ended"}))));
        assert!(!runs(&row(
            json!({"agent": "terminal", "canRead": false, "mine": true})
        )));
        let mut away = row(json!({"mine": true, "state": "working"}));
        away.go_offline();
        assert!(!runs(&away));
    }

    #[test]
    fn an_agent_waits_for_a_question_and_for_a_sign_in() {
        let host = SessionHost {
            name: "PC",
            server: false,
            names: None,
        };
        let state = |extra: Value| agent("pc", &host, &row(extra)).state;
        let ask = json!([{"id": "1", "kind": "question", "question": "Which one?"}]);
        assert!(state(json!({"state": "waiting", "pending": ask})) == State::Waiting);
        assert!(state(json!({"state": "working"})) == State::Working);
        assert!(state(json!({"state": "ready"})) == State::Ready);
        assert!(state(json!({"signedOut": true})) == State::Waiting);
        assert!(state(json!({})) == State::Idle);
    }
}
