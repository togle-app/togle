//! The agents of the services on other pages: the dialog of one of them, and
//! a tool that goes to another agent.
use super::ServicePanel;
use crate::services::{
    ServiceDestination,
    changes::{BUSY, Order, Step},
};
use eframe::egui::Context;
use togle_native_host::Client;
use togle_native_terminal::{lend, pages::accounts::Area};
use togle_session::{Action, AgentProfile, Service};

/// What the dialog of one agent came to.
pub(crate) enum AgentDialog {
    Open,
    Closed,
    /// The person wants to talk to the agents of this area.
    Talk(Area),
    Go(ServiceDestination),
}

/// A tool that goes to an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Assign {
    /// What the agent with this schedule reads now.
    From(u64),
    /// One that nobody reads yet.
    New(Service),
}

impl ServicePanel {
    /// The dialog of the agent that [`ServicePanel::open_agent`] named.
    /// `computers` is whether an agent of another computer can take over.
    pub(crate) fn agent_dialog(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        workers: &[&AgentProfile],
        computers: bool,
    ) -> AgentDialog {
        let mut left = None;
        lend::open(
            self,
            |panel| &mut panel.desk.agent,
            |panel, shown| {
                left = panel.show_agent(ctx, client, shown.clone(), workers, computers);
                // The dialog is in its place again when it stays.
                false
            },
        );
        match left {
            Some(left) => left,
            None if self.desk.agent.is_some() => AgentDialog::Open,
            None => AgentDialog::Closed,
        }
    }

    /// Gives these tools to one agent, one after the other. It checks each of
    /// them right away. Returns the number for [`Self::assigned`].
    pub(crate) fn assign(
        &mut self,
        client: &mut Client,
        tools: &[Assign],
        (worker, folder): (&AgentProfile, &str),
    ) -> Result<u64, String> {
        let step = |tool: &Assign| -> Result<Step, String> {
            match *tool {
                Assign::From(job) => {
                    let mut jobs = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
                    let job = jobs.find(|row| row.id == job);
                    let job = job.ok_or("The agents changed. Check the list and try again.")?;
                    self.replacement(job, worker).map(Step::Replace)
                }
                Assign::New(service) => Ok(Step::Ask(Action::ConnectService {
                    service,
                    profile: worker.schedule_key(),
                    folder: folder.trim().into(),
                    recurring: false,
                })),
            }
        };
        let steps = tools.iter().map(step).collect::<Result<Vec<_>, String>>()?;
        let order = Order {
            steps,
            job: None,
            says: "Giving the tools to this agent…",
            done: None,
        };
        let number = self.apply(client, order);
        number.ok_or_else(|| BUSY.to_owned())
    }

    /// Whether the change with this number is still out.
    pub(crate) fn assigning(&self, number: Option<u64>) -> bool {
        self.changes.sends(number)
    }

    /// How the change with this number ended, once.
    pub(crate) fn assigned(&mut self, number: Option<u64>) -> Option<Result<(), String>> {
        let end = self.changes.end(number)?;
        // The page that asked says it.
        self.error = None;
        Some(end.error.map_or(Ok(()), Err))
    }
}
