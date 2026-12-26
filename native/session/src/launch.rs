//! What the launchers of a computer offer. Sign-ins, sessions and checks of a
//! profile stay as they are, whatever the launchers show.
use crate::{AgentProfile, TaskAccount};
use serde::{Deserialize, Serialize};

/// What someone decides about a profile for new work on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileChoice {
    /// New work of its account starts with it. For a profile whose name
    /// carries no account, new work of its agent does.
    First,
    /// No launcher offers it.
    Hide,
    /// The launchers offer it again.
    Offer,
}

/// Which of the profiles that a computer offers new work starts with.
#[derive(Clone, Debug)]
pub struct Defaults<'a> {
    pub offered: Vec<&'a AgentProfile>,
    /// What someone chose, by the names that jobs know profiles by.
    pub chosen: &'a [String],
}

impl<'a> Defaults<'a> {
    /// The one for new work of an account, or the first that carries its
    /// name.
    pub fn of(&self, account: TaskAccount) -> Option<&'a AgentProfile> {
        let own = |one: &&&AgentProfile| TaskAccount::of(&one.name) == Some(account);
        let mut offered = self.offered.iter();
        let first = offered.find(own).copied();
        self.choice(account).or(first)
    }

    /// The same for new work that would start with this profile, when someone
    /// chose another one for its account.
    pub fn instead(&self, profile: &'a AgentProfile) -> &'a AgentProfile {
        let account = TaskAccount::of(&profile.name);
        account
            .and_then(|account| self.choice(account))
            .unwrap_or(profile)
    }

    /// The one that new work without an account starts with, and the others
    /// after it.
    pub fn ordered(&self) -> Vec<&'a AgentProfile> {
        let mut all = self.offered.clone();
        let start = all.first().map(|first| self.instead(first));
        if let Some(at) = all.iter().position(|one| Some(*one) == start) {
            all[..=at].rotate_right(1);
        }
        all
    }

    fn choice(&self, account: TaskAccount) -> Option<&'a AgentProfile> {
        let mut offered = self.offered.iter().copied();
        offered.find(|one| {
            TaskAccount::of(&one.name) == Some(account) && self.chosen.contains(&one.schedule_key())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Provider;

    #[test]
    fn each_account_starts_with_its_own_choice() {
        let profile = |provider: Provider, name: &str| AgentProfile {
            provider,
            id: name.into(),
            name: name.into(),
        };
        let all = [
            profile(Provider::Codex, "Work"),
            profile(Provider::Codex, "Default"),
            profile(Provider::Claude, "Work 2"),
            profile(Provider::Claude, "Personal"),
        ];
        let [codex, plain, claude, own] = &all;
        let with = |chosen| Defaults {
            offered: all.iter().collect(),
            chosen,
        };
        let none = with(&[]);
        assert_eq!(none.of(TaskAccount::Work), Some(codex));
        assert_eq!(none.instead(codex), codex);

        let chosen = [claude.schedule_key()];
        let some = with(&chosen);
        assert_eq!(some.of(TaskAccount::Work), Some(claude));
        assert_eq!(some.of(TaskAccount::Personal), Some(own));
        assert_eq!(some.instead(codex), claude);
        assert_eq!(some.ordered(), [claude, codex, plain, own]);
        // Nobody chose something for the others.
        assert_eq!(some.instead(own), own);
        assert_eq!(some.instead(plain), plain);
        let hidden = Defaults {
            offered: vec![codex, own],
            chosen: &chosen,
        };
        assert_eq!(hidden.of(TaskAccount::Work), Some(codex));
    }
}
