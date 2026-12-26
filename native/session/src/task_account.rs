//! Whether a task is for work or private. The account decides which agent may
//! take it when Geni works through the to-dos or schedules it.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskAccount {
    #[default]
    Work,
    Personal,
}

impl TaskAccount {
    pub const ALL: [Self; 2] = [Self::Work, Self::Personal];

    pub fn label(self) -> &'static str {
        match self {
            Self::Work => "Work",
            Self::Personal => "Personal",
        }
    }

    /// Work is what a record without an account means.
    pub fn is_work(&self) -> bool {
        *self == Self::Work
    }

    /// Whether a part of the name, such as "Personal · Codex", is this
    /// account. "Work 2" is another one of Work.
    fn is_called(self, name: &str) -> bool {
        let mut parts = name.split(" · ");
        parts.any(|part| {
            let part = part
                .trim()
                .trim_end_matches(|one: char| one.is_ascii_digit());
            part.trim_end().eq_ignore_ascii_case(self.label())
        })
    }

    /// The account that the name of an agent profile carries. None when it
    /// carries none or both.
    pub fn of(agent: &str) -> Option<Self> {
        let mut own = Self::ALL.into_iter().filter(|one| one.is_called(agent));
        own.next().filter(|_| own.next().is_none())
    }

    /// The account that words such as "Email · Personal · Codex" name. Work
    /// when they name none.
    pub fn named(words: &str) -> Self {
        match Self::Personal.is_called(words) {
            true => Self::Personal,
            false => Self::Work,
        }
    }

    /// Whether an agent with this name takes tasks of this account. An agent
    /// that carries the name of the other account does not.
    pub fn takes(self, agent: &str) -> bool {
        !Self::ALL
            .into_iter()
            .any(|other| other != self && other.is_called(agent))
    }

    /// The agent carries the name of this account, so it comes first.
    pub fn owns(self, agent: &str) -> bool {
        self.is_called(agent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TaskAccount::{Personal, Work};

    #[test]
    fn an_agent_of_the_other_account_takes_no_task() {
        for (account, agent, takes, owns) in [
            (Work, "Work", true, true),
            (Work, " personal ", false, false),
            (Work, "Default", true, false),
            (Work, "Account 3", true, false),
            (Personal, "Personal", true, true),
            (Personal, "Work", false, false),
            (Personal, "Studio", true, false),
            (Work, "Personal · Codex", false, false),
            (Personal, "Personal · Codex", true, true),
            (Work, "Work 2", true, true),
            (Personal, "Work 2", false, false),
            (Work, "Work laptop", true, false),
        ] {
            assert_eq!(account.takes(agent), takes, "{account:?} {agent}");
            assert_eq!(account.owns(agent), owns, "{account:?} {agent}");
        }
    }

    #[test]
    fn a_name_carries_one_account_or_none() {
        for (agent, account) in [
            ("Work", Some(Work)),
            ("work 2", Some(Work)),
            ("Personal · Codex", Some(Personal)),
            ("Default", None),
            ("Work laptop", None),
            ("2", None),
            ("Work · Personal", None),
        ] {
            assert_eq!(TaskAccount::of(agent), account, "{agent}");
        }
    }

    #[test]
    fn a_record_without_an_account_is_work() {
        #[derive(Serialize, Deserialize)]
        struct Row {
            #[serde(default, skip_serializing_if = "TaskAccount::is_work")]
            account: TaskAccount,
        }
        let old: Row = serde_json::from_str("{}").unwrap();
        assert_eq!(old.account, Work);
        assert_eq!(serde_json::to_string(&old).unwrap(), "{}");
        let new = Row { account: Personal };
        assert_eq!(
            serde_json::to_string(&new).unwrap(),
            r#"{"account":"personal"}"#
        );
        assert_eq!(TaskAccount::named("Email · Personal · Codex"), Personal);
        assert_eq!(TaskAccount::named("Calendar · Work"), Work);
        assert_eq!(TaskAccount::named("Personal finance check"), Work);
    }
}
