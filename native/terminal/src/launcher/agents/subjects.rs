//! Whether an AI account sorts the sessions of a group by what they are about.
use super::{AgentList, changes::Basis};
use togle_native_host::Client;
use togle_session::GroupChange;

/// Whether an AI account sorts the tasks by what they are about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::launcher) enum Sorting {
    Off,
    On,
    /// It is on for another account than the one that is chosen now.
    Paused,
}

impl AgentList {
    /// `context` is the chosen AI account. None until the host has said how
    /// the tasks are sorted.
    pub(in crate::launcher) fn sorting(&self, context: Option<&str>) -> Option<Sorting> {
        let current = &self.groups.subjects;
        self.known.then_some(match current.enabled {
            false => Sorting::Off,
            true if context == current.connection.as_deref() => Sorting::On,
            true => Sorting::Paused,
        })
    }

    pub(in crate::launcher) fn sort_subjects(
        &mut self,
        client: &mut Client,
        context: Option<&str>,
        on: bool,
    ) {
        let change = GroupChange::SortSubjects {
            context: on.then_some(context).flatten().map(String::from),
        };
        if self.known {
            let current = &self.groups.subjects;
            let basis = Basis::Sorting(current.enabled, current.connection.clone());
            self.send(client, basis, change, None);
        }
    }

    /// Why the newest change to the groups failed.
    pub(in crate::launcher) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}
