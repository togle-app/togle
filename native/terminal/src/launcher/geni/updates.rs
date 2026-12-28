//! The sessions that fit some words, on every computer. One that does not
//! answer still has those that it named last.
use super::super::{
    Launcher,
    computers::{self, Agent, Place},
};
use crate::{
    devices::PairedComputer,
    geni::{Item, Thing},
};
use togle_native_terminal::{
    pages::geni::Mark,
    ui::{SessionNames, Symbol},
    view::{self, State},
};
use togle_session::{
    Session, SharedSession,
    geni_workspace::progress::{fits, wanted},
};

/// A session that someone looks for.
struct Row {
    item: Item,
    /// Everything that names it.
    words: String,
    rank: u8,
}

/// The last part of a path from any system.
fn project(folder: &str) -> &str {
    let mut parts = folder.split(['/', '\\']);
    parts.rfind(|part| !part.is_empty()).unwrap_or(folder)
}

fn thing(place: &Place) -> Thing {
    match place {
        Place::Local(id) => Thing::Session(*id),
        Place::Paired { device, key } => Thing::Paired(device.clone(), key.clone()),
    }
}

impl Launcher {
    /// The sessions whose name, project, agent, computer or state fit these
    /// words.
    pub(super) fn matching(&self, asked: &str) -> Vec<Item> {
        let asked = wanted(asked);
        let mut rows = self.known_sessions();
        rows.retain(|row| fits(&asked, &row.words));
        rows.sort_by_key(|row| row.rank);
        rows.into_iter().map(|row| row.item).collect()
    }

    fn known_sessions(&self) -> Vec<Row> {
        let leads = self.leads();
        let row = |agent: Agent, tool: &str, folder: &str, computer: &str, online: bool| {
            let lead = leads.iter().find(|lead| lead.place == agent.place);
            let title = lead.map_or(agent.title, |lead| lead.name.clone());
            let state = if online { agent.state } else { State::Offline };
            let account = agent.account.unwrap_or_default();
            let all = [
                &title,
                project(folder),
                tool,
                &account,
                computer,
                state.words(),
            ];
            Row {
                words: all.join(" "),
                rank: state.rank(),
                item: Item {
                    mark: Mark::Icon(match lead {
                        Some(_) => Symbol::GeniSpark,
                        None => Symbol::Terminal,
                    }),
                    title,
                    detail: match online {
                        true => format!("{computer} · {tool}"),
                        false => format!("{computer} · {tool} · Offline"),
                    },
                    opens: thing(&agent.place),
                },
            }
        };
        let here = self.here();
        let kept = |row: &&Session| {
            let ours = row.parent.is_none() && !row.sign_in && row.background_job.is_none();
            ours && !row.ended && !self.agents.is_archived(row.id)
        };
        let own = self.sessions.iter().filter(kept).map(|session| {
            let agent = computers::local(session, &self.agents.names, &self.tasks);
            let tool = match session.agent_item() {
                true => agent.maker.clone(),
                false => "Terminal".to_owned(),
            };
            let folder = session.folder.to_string_lossy();
            row(agent, &tool, &folder, &here, true)
        });
        let mut rows: Vec<_> = own.collect();
        for computer in self.paired.computers() {
            let report = computer.report.as_ref();
            let online = report.is_some();
            let sessions = report.map_or(computer.last, |report| report.sessions);
            let names = SessionNames::paired(sessions);
            let host = computer.host;
            let current = sessions.iter().filter(|session| !session.archived);
            rows.extend(current.map(|session: &SharedSession| {
                let agent = computers::paired(&host.device, session, &names);
                let tool = agent.maker.clone();
                row(agent, &tool, &session.folder, &host.name, online)
            }));
        }
        rows
    }

    /// The agents that worked or waited when their computer went away.
    pub(super) fn gone_away(&self) -> Vec<Item> {
        away(self.paired.computers())
    }
}

/// The agents that worked or waited on a computer that no longer answers. They
/// are counted apart from those that work or wait now.
fn away(computers: Vec<PairedComputer<'_>>) -> Vec<Item> {
    let mut rows = Vec::new();
    let gone = computers.into_iter();
    for computer in gone.filter(|computer| computer.report.is_none()) {
        let names = SessionNames::paired(computer.last);
        let host = computer.host;
        let running = computer
            .last
            .iter()
            .filter(|row| !row.archived && computers::runs(row));
        let agents = running.map(|row| computers::paired(&host.device, row, &names));
        rows.extend(agents.filter(Agent::active).map(|agent| {
            let account = agent.account.as_ref().unwrap_or(&agent.maker);
            Item {
                mark: Mark::State(State::Offline, view::phase(&agent.place)),
                detail: format!("{} · {account} · Offline", host.name),
                opens: thing(&agent.place),
                title: agent.title,
            }
        }));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::PairedHost;

    #[test]
    fn a_project_is_the_last_folder_on_every_system() {
        for (folder, name) in [
            ("D:\\work\\storefront", "storefront"),
            ("/home/me/release-notes/", "release-notes"),
            ("", ""),
        ] {
            assert_eq!(project(folder), name);
        }
    }

    #[test]
    fn work_on_a_computer_that_is_away_is_counted_apart() {
        let host: PairedHost = serde_json::from_value(serde_json::json!({
            "device": "vps", "name": "VEGA", "server": true
        }))
        .unwrap();
        let row = |key: &str, state: &str, waiting: bool| SharedSession {
            key: key.into(),
            group: None,
            title: format!("Ticket {key}"),
            agent: "claude".into(),
            profile_label: Some("Work".into()),
            folder: "/demo/web".into(),
            state: state.into(),
            waiting,
            updated_at: 101,
            can_read: true,
            can_send: true,
            terminal: true,
            elsewhere: false,
            archived: false,
            mine: true,
        };
        let last = [
            row("1", "running", false),
            row("2", "running", true),
            row("3", "stopped", false),
            SharedSession {
                archived: true,
                ..row("4", "running", true)
            },
        ];
        let gone = PairedComputer {
            host: &host,
            report: None,
            last: &last,
        };
        let rows = away(vec![gone]);
        let details: Vec<_> = rows.iter().map(|row| row.detail.as_str()).collect();
        assert_eq!(details, ["VEGA · Work · Offline"; 2]);
    }

    #[test]
    fn someone_finds_a_state_by_its_usual_words() {
        for (state, asked) in [
            (State::Waiting, "/updates waiting"),
            (State::Waiting, "Show updates for waiting agents"),
            (State::Working, "/updates running"),
            (State::Watching, "/updates waiting"),
            (State::Ready, "/updates finished"),
            (State::Idle, "/updates idle"),
            (State::Offline, "/updates offline"),
        ] {
            let asked = asked.trim_start_matches("/updates ");
            assert!(fits(&wanted(asked), state.words()), "{asked}");
        }
        assert!(!fits(&wanted("working"), State::Offline.words()));
    }
}
