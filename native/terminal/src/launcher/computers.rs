//! This computer, its paired ones and the agents that run on them, as Today
//! and Devices show them.
mod system;

use super::{Launcher, Page};
use crate::{
    devices::PairedSelection,
    tasks::{TaskPanel, active_agent},
};
pub(super) use togle_native_terminal::pages::computers::{Agent, Computer, Place};
use togle_native_terminal::{
    pages::computers::{Reported, kind, ordered, state, unnamed_accounts},
    ui::{
        AgentMark, SessionNames, SessionStatus, account_badge, is_agent_report,
        title_without_provider,
    },
    view::State,
};
use togle_session::{Provider, Session, SharedSession};

pub(super) fn provider(session: &Session) -> Option<Provider> {
    let cli = session.cli.as_ref().map(|cli| cli.provider);
    cli.or_else(|| session.imported.as_ref().map(|kept| kept.provider))
        .or_else(|| session.codex_profile.as_ref().map(|_| Provider::Codex))
}

pub(super) fn local(session: &Session, names: &SessionNames, tasks: &TaskPanel) -> Agent {
    let provider = provider(session);
    let title = title_without_provider(names.session(session), provider).to_owned();
    let program = session.program.as_ref();
    let profile = session.cli.as_ref().map(|cli| cli.name.as_str());
    let profile = profile.or(session.codex_profile.as_deref());
    let status = SessionStatus::from_local(session);
    // Hosts before this field don't say that a result is ready.
    let legacy = session.agent_status.is_none() && status == SessionStatus::Idle;
    let answered = legacy && tasks.has_open_task(None, session.id);
    Agent {
        place: Place::Local(session.id),
        mark: provider
            .map(AgentMark::from)
            .or_else(|| program.map(|program| AgentMark::of(&program.id, &program.name))),
        maker: provider
            .map(|provider| provider.label().to_owned())
            .or_else(|| program.map(|program| program.name.clone()))
            .unwrap_or_else(|| "The agent".into()),
        account: account_badge(profile, &title, provider).map(str::to_owned),
        state: if answered {
            State::Ready
        } else {
            state(status)
        },
        archived: tasks.is_archived(session.id),
        reads: session.has_chat(),
        title,
    }
}

pub(super) fn paired(device: &str, row: &SharedSession, names: &SessionNames) -> Agent {
    Agent::reported(Reported {
        device,
        key: &row.key,
        agent: &row.agent,
        title: names.display(&row.key, &row.title),
        account: row.profile_label.as_deref(),
        status: SessionStatus::from_report(&row.state, row.waiting),
        archived: row.archived,
        reads: row.can_read,
    })
}

/// Its agent runs over there now, in Togle or in a window of its own.
pub(super) fn runs(row: &SharedSession) -> bool {
    let status = SessionStatus::from_report(&row.state, row.waiting);
    is_agent_report(&row.agent, row.can_read)
        && (row.terminal || row.elsewhere || row.mine)
        && !matches!(status, SessionStatus::Stopped | SessionStatus::Offline)
}

impl Launcher {
    /// What this computer is called.
    pub(super) fn here(&self) -> String {
        capitalized(self.paired.computer())
    }

    /// This computer first, then the paired ones by name. Only its own
    /// schedules say what this one reads and starts.
    pub(super) fn computers(&self) -> Vec<Computer> {
        let names = &self.agents.names;
        let running = self.sessions.iter().filter(|row| active_agent(row));
        let here = Computer {
            device: None,
            name: self.here(),
            system: system::name().to_owned(),
            server: false,
            online: true,
            connects: false,
            accounts: Vec::new(),
            routines: Vec::new(),
            agents: ordered(running.map(|row| local(row, names, &self.tasks)).collect()),
        };
        let others = self.paired.computers().into_iter().map(|computer| {
            let host = computer.host;
            let report = computer.report.as_ref();
            let sessions = report.map_or(&[][..], |report| report.sessions);
            let names = SessionNames::paired(sessions);
            let running = sessions.iter().filter(|row| runs(row));
            let agents = running.map(|row| paired(&host.device, row, &names));
            Computer {
                device: Some(host.device.clone()),
                name: host.name.clone(),
                system: kind(host.server).to_owned(),
                server: host.server,
                online: report.is_some(),
                connects: false,
                accounts: report
                    .map(|report| unnamed_accounts(report.services))
                    .unwrap_or_default(),
                routines: Vec::new(),
                agents: ordered(agents.collect()),
            }
        });
        std::iter::once(here).chain(others).collect()
    }

    /// Someone chose this agent. Its terminal opens and takes the keyboard.
    pub(super) fn enter_place(&mut self, ctx: &eframe::egui::Context, place: Place) {
        self.leave_over();
        self.page = Page::Agents;
        match place {
            Place::Local(id) => {
                self.error = self.enter(ctx, id).err().map(|error| error.to_string());
            }
            Place::Paired { device, key } => {
                let selection = PairedSelection::of(device, key);
                self.paired.enter(ctx, &mut self.client, selection);
                if self.paired.in_use() {
                    self.suspend_local();
                }
            }
        }
        ctx.request_repaint();
    }
}

/// A computer without a name of its own is called "this computer".
fn capitalized(name: &str) -> String {
    match name {
        "this computer" => "This computer".into(),
        name => name.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(value: serde_json::Value) -> Session {
        let mut row = serde_json::json!({"id": 4, "pid": 4, "folder": "/fixture"});
        let fields = value.as_object().unwrap().clone();
        row.as_object_mut().unwrap().extend(fields);
        serde_json::from_value(row).unwrap()
    }

    fn shared(value: serde_json::Value) -> SharedSession {
        let mut row = serde_json::json!({
            "key": "9", "agent": "claude", "title": "Fixture", "folder": "/fixture",
            "state": "idle", "can_read": true,
        });
        let fields = value.as_object().unwrap().clone();
        row.as_object_mut().unwrap().extend(fields);
        serde_json::from_value(row).unwrap()
    }

    #[test]
    fn an_agent_has_its_maker_and_its_account_but_no_name_twice() {
        let names = SessionNames::default();
        let tasks = TaskPanel::default();
        let row = session(serde_json::json!({
            "label": "Export · Codex", "working": true,
            "cli": {"provider": "codex", "id": "a", "name": "Work"},
        }));
        let agent = local(&row, &names, &tasks);
        assert_eq!(
            (agent.title.as_str(), agent.maker.as_str()),
            ("Export", "Codex")
        );
        assert_eq!(agent.account.as_deref(), Some("Work"));
        assert!(agent.state == State::Working && agent.active());

        let row = session(serde_json::json!({
            "label": "Codex", "cli": {"provider": "codex", "id": "a", "name": "Codex"},
        }));
        let agent = local(&row, &names, &tasks);
        assert!(agent.account.is_none() && agent.state == State::Idle && !agent.active());
        let row = session(serde_json::json!({"program": {"id": "opencode", "name": "OpenCode"}}));
        assert_eq!(local(&row, &names, &tasks).maker, "OpenCode");
    }

    #[test]
    fn only_agents_that_run_over_there_are_listed() {
        assert!(runs(&shared(serde_json::json!({"terminal": true}))));
        assert!(runs(&shared(
            serde_json::json!({"elsewhere": true, "state": "working"})
        )));
        assert!(runs(&shared(serde_json::json!({"mine": true}))));
        // A saved conversation, one that ended and a plain terminal.
        assert!(!runs(&shared(serde_json::json!({}))));
        assert!(!runs(&shared(
            serde_json::json!({"mine": true, "state": "stopped"})
        )));
        assert!(!runs(&shared(
            serde_json::json!({"terminal": true, "agent": "terminal"})
        )));
    }
}
