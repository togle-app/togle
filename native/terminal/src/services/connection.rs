//! A new agent that reads a service, until someone connects it.
use crate::launcher::refresh::Watch;
use togle_session::{Service, service_agents::Report};

pub(super) struct ConnectionDraft {
    pub service: Service,
    pub profile: String,
    pub recurring: bool,
    /// The repository whose checks go through GitHub CLI. Nothing for the MCP
    /// connection of the agent.
    pub repository: Option<String>,
    /// What the host offers for GitHub.
    pub offer: Option<Report>,
    pub read: Watch,
    /// The number of the change that connects it.
    pub sent: Option<u64>,
}

impl ConnectionDraft {
    pub fn new(service: Service) -> Self {
        Self {
            service,
            profile: String::new(),
            recurring: false,
            repository: None,
            offer: None,
            read: Watch::default(),
            sent: None,
        }
    }
}
