//! What both planners of a goal work out before they ask a computer: the names
//! of the agents, the folder and an id for the plan. They also know which plans
//! went out already.
use super::Choice;
use crate::ui::AgentMark;
use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher, Hasher},
    time::SystemTime,
};
use togle_session::{
    AgentProfile, Provider,
    plans::{Draft, Role, Worker},
};

/// An id that no other plan has.
pub fn fresh_id() -> String {
    let random = RandomState::new().build_hasher().finish();
    let at = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    format!("{at:x}{random:x}")
}

/// Gives a plan the id of the one that was sent before, unless it changed. A
/// computer that started it and could not say so does not start it twice.
pub fn keep_id(sent: &mut Option<Draft>, mut plan: Draft) -> Draft {
    if let Some(last) = sent {
        plan.id.clone_from(&last.id);
        if *last != plan {
            plan.id = fresh_id();
        }
    }
    *sent = Some(plan.clone());
    plan
}

/// The plans that someone started, until a computer says what became of them.
/// Whoever closes the dialog and writes the same goal again goes on with the
/// plan that is out, so no goal starts twice.
#[derive(Default)]
pub struct Starts(Vec<(Option<String>, Draft)>);

impl Starts {
    /// No device means this computer.
    pub fn sent(&mut self, device: Option<&str>, plan: &Draft) {
        self.over(&plan.id);
        self.0.push((device.map(str::to_owned), plan.clone()));
    }

    /// Its computer said what became of it.
    pub fn over(&mut self, id: &str) {
        self.0.retain(|(_, plan)| plan.id != id);
    }

    /// The computers report these plans already.
    pub fn reported(&mut self, knows: impl Fn(&str) -> bool) {
        self.0.retain(|(_, plan)| !knows(&plan.id));
    }

    /// The last plan for this goal, and its device.
    pub fn find(&self, goal: &str) -> Option<(Option<String>, Draft)> {
        let mut plans = self.0.iter().rev();
        plans.find(|(_, plan)| plan.title == goal.trim()).cloned()
    }
}

/// The instructions of a plan that differ from the ones that Togle suggests.
pub fn own_instructions(plan: &Draft) -> [Option<String>; 2] {
    [
        (Role::Implement, &plan.implement),
        (Role::Review, &plan.review),
    ]
    .map(|(role, worker)| {
        let own = worker.instruction != role.suggested(&plan.title);
        own.then(|| worker.instruction.clone())
    })
}

/// What an agent is called in the list, with its account when there are
/// several of one.
pub fn names(profiles: &[AgentProfile]) -> Vec<Choice> {
    let several = |one: &AgentProfile| {
        profiles
            .iter()
            .any(|other| other.provider == one.provider && other.id != one.id)
    };
    profiles
        .iter()
        .map(|one| {
            let name = one.provider.label();
            let account = if one.name.is_empty() {
                &one.id
            } else {
                &one.name
            };
            Choice {
                name: if several(one) {
                    format!("{name} · {account}")
                } else {
                    name.to_owned()
                },
                mark: Some(AgentMark::from(one.provider)),
            }
        })
        .collect()
}

/// The name of a folder, without the way to it.
pub fn folder_name(folder: &str) -> String {
    let folder = folder.trim().trim_end_matches(['/', '\\']);
    let name = folder.rsplit(['/', '\\']).next().unwrap_or(folder);
    name.to_owned()
}

/// An agent that someone chose in a dialog. The list can change while the
/// dialog is open, so nothing keeps the place of an agent in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    provider: Provider,
    profile: String,
}

/// The agents of both steps. A step whose agent is gone waits for another one.
pub type Agents = [Option<Agent>; 2];

impl Agent {
    /// Where it stands in the list now.
    pub fn place(&self, profiles: &[AgentProfile]) -> Option<usize> {
        let mut profiles = profiles.iter();
        profiles.position(|one| one.provider == self.provider && one.id == self.profile)
    }
}

impl From<&AgentProfile> for Agent {
    fn from(profile: &AgentProfile) -> Self {
        Self {
            provider: profile.provider,
            profile: profile.id.clone(),
        }
    }
}

impl From<&Worker> for Agent {
    fn from(worker: &Worker) -> Self {
        Self {
            provider: worker.provider,
            profile: worker.profile.clone(),
        }
    }
}

/// The agents at these places of the list.
pub fn agents_at(profiles: &[AgentProfile], places: [usize; 2]) -> Agents {
    places.map(|at| profiles.get(at).map(Agent::from))
}

/// Where these agents stand in the list now.
pub fn places_of(profiles: &[AgentProfile], agents: &Agents) -> [Option<usize>; 2] {
    let place = |step: usize| agents[step].as_ref()?.place(profiles);
    [0, 1].map(place)
}

/// Both agents after someone chose one for a step. The other step keeps its
/// agent, unless that is the one that was just chosen.
pub fn roles_after(roles: [Option<usize>; 2], step: usize, at: usize) -> [usize; 2] {
    let other = 1 - step;
    let mut kept = roles[other].unwrap_or(at);
    if kept == at {
        kept = roles[step].unwrap_or(kept);
    }
    let mut both = [at, at];
    both[other] = kept;
    both
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_plan_sent_twice_keeps_its_id_and_a_changed_one_does_not() {
        let worker = |provider| Worker {
            provider,
            profile: "work".into(),
            instruction: "Do it.".into(),
        };
        let draft = |title: &str| Draft {
            id: fresh_id(),
            title: title.into(),
            folder: "web".into(),
            implement: worker(Provider::Claude),
            review: worker(Provider::Codex),
        };
        let mut sent = None;
        let first = keep_id(&mut sent, draft("Fix the export"));
        let again = keep_id(&mut sent, draft("Fix the export"));
        assert_eq!(first.id, again.id);
        let other = keep_id(&mut sent, draft("Fix the import"));
        assert_ne!(first.id, other.id);
    }

    #[test]
    fn an_agent_is_named_with_its_account_only_among_several_of_one() {
        let profile = |provider, id: &str, name: &str| AgentProfile {
            provider,
            id: id.into(),
            name: name.into(),
        };
        let found = names(&[
            profile(Provider::Claude, "work", "Work"),
            profile(Provider::Claude, "home", ""),
            profile(Provider::Codex, "work", "Work"),
        ]);
        let found: Vec<_> = found.iter().map(|one| one.name.as_str()).collect();
        assert_eq!(found, ["Claude Code · Work", "Claude Code · home", "Codex"]);
        assert_eq!(folder_name("C:\\dev\\storefront\\"), "storefront");
        assert_eq!(folder_name("web"), "web");
        assert_ne!(fresh_id(), fresh_id());
    }

    #[test]
    fn a_goal_that_is_out_goes_on_with_its_plan() {
        let worker = |profile: &str, instruction: String| Worker {
            provider: Provider::Codex,
            profile: profile.into(),
            instruction,
        };
        let title = "Fix the export";
        let plan = Draft {
            id: fresh_id(),
            title: title.into(),
            folder: "web".into(),
            implement: worker("work", "Only the export.".into()),
            review: worker("home", Role::Review.suggested(title)),
        };
        let mut starts = Starts::default();
        starts.sent(Some("vps"), &plan);
        assert!(starts.find("Fix the import").is_none());
        let found = starts.find(" Fix the export ");
        assert_eq!(found, Some((Some("vps".into()), plan.clone())));
        let own = Some("Only the export.".to_owned());
        assert_eq!(own_instructions(&plan), [own, None]);
        starts.reported(|id| id != plan.id);
        assert!(starts.find(title).is_some());
        starts.over(&plan.id);
        assert!(starts.find(title).is_none());
    }

    #[test]
    fn a_chosen_agent_stays_when_the_list_changes() {
        let profile = |provider, id: &str| AgentProfile {
            provider,
            id: id.into(),
            name: id.into(),
        };
        let mut list = vec![
            profile(Provider::Claude, "work"),
            profile(Provider::Codex, "work"),
        ];
        let chosen = agents_at(&list, [1, 0]);
        assert_eq!(places_of(&list, &chosen), [Some(1), Some(0)]);
        list.insert(0, profile(Provider::Codex, "home"));
        assert_eq!(places_of(&list, &chosen), [Some(2), Some(1)]);
        // Nobody takes the place of one that is gone.
        list.pop();
        assert_eq!(places_of(&list, &chosen), [None, Some(1)]);
        assert_eq!(agents_at(&list, [7, 1])[0], None);
    }

    #[test]
    fn choosing_the_agent_of_the_other_step_swaps_them() {
        assert_eq!(roles_after([Some(0), Some(1)], 0, 1), [1, 0]);
        assert_eq!(roles_after([Some(0), Some(1)], 1, 0), [1, 0]);
        assert_eq!(roles_after([Some(0), Some(1)], 0, 2), [2, 1]);
        assert_eq!(roles_after([Some(0), Some(1)], 1, 2), [0, 2]);
    }
}
