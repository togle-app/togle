//! The plan of the last frame. Most frames come from the terminal or from a
//! sign that moves, and nothing that the list is made of is new then.
use super::{
    folds::Folds,
    pins::Pin,
    plan::{Facts, Plan, Shown, Which},
};
use crate::{
    agent_group::places::Places,
    devices::{PairedSessions, Told},
    launcher::computers::Place,
};
use std::{
    collections::{BTreeSet, HashMap},
    ops::Range,
    rc::Rc,
    time::Instant,
};
use togle_native_terminal::{pages::tree::Filter, ui::SessionNames};
use togle_session::{AgentGroups, Session};

/// A plan with a copy of everything that it was made of.
///
/// Whole values are compared, so no part of the window has to say that it
/// changed something. The computers report every few seconds, and mostly the
/// same.
pub(super) struct Last {
    pub plan: Rc<Plan>,
    computer: String,
    rows: Vec<Session>,
    groups: AgentGroups,
    names: SessionNames,
    places: Places<u64>,
    /// The sessions with an open task.
    tasks: Vec<(Option<String>, u64)>,
    paired: Vec<Told>,
    pins: Vec<Pin>,
    leads: HashMap<Place, String>,
    front: Option<Place>,
    /// No computer listed the session in front, so the list still has to jump
    /// to it. Without a new report there is no reason to look again.
    pub missed: bool,
    seek: bool,
    revealed: Option<String>,
    held: Option<u64>,
    aimed: Option<String>,
    entered: Option<String>,
    /// No session gets too old for the recent ones in this time.
    times: Range<u64>,
    which: Which,
    search: String,
    filter: Filter,
    folds: Folds,
    closed: BTreeSet<String>,
}

impl Last {
    /// `paired` are the computers that `facts` lists.
    pub fn new(plan: Rc<Plan>, facts: &Facts<'_>, shown: &Shown<'_>, paired: Vec<Told>) -> Self {
        let owned = |text: Option<&str>| text.map(str::to_owned);
        let tasks = facts.tasks.open_sessions();
        Self {
            plan,
            computer: facts.computer.to_owned(),
            rows: facts.rows.to_vec(),
            groups: facts.groups.clone(),
            names: facts.names.clone(),
            places: facts.places.clone(),
            tasks: tasks.map(|(device, id)| (owned(device), id)).collect(),
            paired,
            pins: facts.pins.to_vec(),
            leads: facts.leads.clone(),
            front: facts.front.clone(),
            missed: false,
            seek: facts.seek,
            revealed: owned(facts.revealed),
            held: facts.held,
            aimed: owned(facts.aimed),
            entered: owned(facts.entered),
            times: facts.now..facts.until(),
            which: shown.which.clone(),
            search: shown.search.to_owned(),
            filter: shown.filter,
            folds: shown.folds.clone(),
            closed: shown.closed.clone(),
        }
    }

    /// Whether the same plan comes out of this. `facts` can leave out what
    /// the paired computers list, because `paired` is asked for that.
    pub fn fits(
        &self,
        facts: &Facts<'_>,
        shown: &Shown<'_>,
        paired: &PairedSessions,
        at: Instant,
    ) -> bool {
        // Each field has its name here, so that a new one can't be forgotten.
        let Facts {
            computer,
            rows,
            groups,
            names,
            places,
            tasks,
            paired: _,
            pins,
            leads,
            front,
            seek,
            revealed,
            held,
            aimed,
            entered,
            now,
        } = facts;
        let Shown {
            which,
            search,
            filter,
            folds,
            closed,
        } = shown;
        let tasks = || {
            let known = self.tasks.iter();
            let known = known.map(|(device, session)| (device.as_deref(), *session));
            tasks.open_sessions().eq(known)
        };
        // The list jumps to a session in one frame only.
        !(self.seek || *seek)
            && self.times.contains(now)
            && self.front == *front
            && self.held == *held
            && self.aimed.as_deref() == *aimed
            && self.entered.as_deref() == *entered
            && self.revealed.as_deref() == *revealed
            && self.filter == *filter
            && self.search == *search
            && self.which == **which
            && self.computer == *computer
            && self.folds == **folds
            && self.closed == **closed
            && self.pins == *pins
            && self.leads == **leads
            && tasks()
            && self.places == **places
            && self.rows == *rows
            && self.groups == **groups
            && self.names == **names
            && paired.repeats(at, &self.paired)
    }
}

#[cfg(test)]
mod tests;
