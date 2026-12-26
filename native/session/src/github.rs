//! A check that reads one repository through the GitHub CLI of its computer,
//! with the sign-in that the person has there. The host asks for a fixed set
//! of facts. No sign-in, command or path travels.
use serde::{Deserialize, Serialize};

/// The source of such a check, and why its last look told nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubSource {
    /// Such as "acme/app". It was chosen in the setup and never changes by
    /// itself.
    pub repository: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<Trouble>,
}

/// Why GitHub CLI gave no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trouble {
    Missing,
    SignedOut,
    /// Private, moved or deleted. GitHub doesn’t say which.
    NoAccess,
    /// It answers under another name.
    Moved,
    /// The repository opens, but not its checks.
    Withheld,
    Limited,
    Offline,
    Slow,
    Unreadable,
}

impl Trouble {
    pub const ALL: [Self; 9] = [
        Self::Missing,
        Self::SignedOut,
        Self::NoAccess,
        Self::Moved,
        Self::Withheld,
        Self::Limited,
        Self::Offline,
        Self::Slow,
        Self::Unreadable,
    ];

    /// Whether the next check can go well without anybody doing something.
    pub fn passes(self) -> bool {
        matches!(self, Self::Limited | Self::Offline | Self::Slow)
    }

    /// `place` is the computer of the check, such as "this computer".
    pub fn words(self, repository: &str, place: &str) -> String {
        match self {
            Self::Missing => format!("GitHub CLI isn’t installed on {place}."),
            Self::SignedOut => {
                format!("GitHub CLI isn’t signed in on {place}. Run “gh auth login” there.")
            }
            Self::NoAccess => format!(
                "GitHub CLI can’t open {repository}. The repository can be private, moved or deleted."
            ),
            Self::Moved => {
                format!("{repository} has another name on GitHub now. Set the check up again.")
            }
            Self::Withheld => format!(
                "GitHub CLI can’t read the checks of {repository}. Its sign-in may not include them."
            ),
            Self::Limited => "GitHub takes no more requests from this sign-in for now.".into(),
            Self::Offline => format!("GitHub can’t be reached from {place}."),
            Self::Slow => "GitHub didn’t answer in time.".into(),
            Self::Unreadable => "Togle can’t read the answer of GitHub CLI. Update it.".into(),
        }
    }
}

/// What a setup finds out about GitHub CLI on the computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GithubCli {
    Looking,
    Missing,
    SignedOut,
    /// It is signed in, but the project belongs to no repository on GitHub.
    NoRepository,
    Ready,
}

/// What a check through GitHub CLI does, for its setup.
pub const ABOUT: &str = "Togle asks GitHub CLI for pull requests, checks, workflow runs and releases, with the sign-in you have there. The agent gets the answers as text and no tools.";

/// The name of this source in a setup, such as "GitHub CLI on this computer".
pub fn source(place: &str, repository: &str) -> String {
    format!("GitHub CLI on {place} · {repository}")
}

impl GithubCli {
    /// Why a setup can’t offer it, and what helps.
    pub fn words(self, place: &str) -> Option<String> {
        Some(match self {
            Self::Looking => format!("Looking for GitHub CLI on {place}…"),
            Self::Missing => format!(
                "Without an MCP connection to GitHub, a check can use GitHub CLI. It isn’t installed on {place}."
            ),
            Self::SignedOut => format!(
                "Without an MCP connection to GitHub, a check can use GitHub CLI. It isn’t signed in on {place}, or it can’t reach GitHub. Run “gh auth login” there."
            ),
            Self::NoRepository => format!(
                "GitHub CLI is signed in on {place}, but this project belongs to no repository on GitHub."
            ),
            Self::Ready => return None,
        })
    }
}

/// Whether this is "owner/name" and nothing else. Neither part can look like
/// an option or leave the repository.
pub fn is_repository(text: &str) -> bool {
    let part = |part: &str, most: usize| {
        !part.is_empty()
            && part.len() <= most
            && !part.starts_with(['-', '.'])
            && !part.ends_with('.')
            && !part.contains("..")
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    text.split_once('/')
        .is_some_and(|(owner, name)| part(owner, 39) && !owner.contains('.') && part(name, 100))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_is_an_owner_and_a_name() {
        for good in ["acme/app", "Acme-1/app.web_2", "a/b", "corp_user/x-"] {
            assert!(is_repository(good), "{good}");
        }
        for bad in [
            "",
            "acme",
            "/app",
            "acme/",
            "-R/app",
            "acme/-app",
            "acme/app/pulls",
            "acme/..",
            "../app",
            "acme/a..b",
            "acme/.git",
            "acme/app?x=1",
            "acme/app#1",
            "acme/app name",
            "acme/app\n",
            "acme/äpp",
            "github.com/acme",
        ] {
            assert!(!is_repository(bad), "{bad}");
        }
    }

    #[test]
    fn each_trouble_has_its_own_words() {
        let mut words: Vec<_> = Trouble::ALL.map(|one| one.words("acme/app", "VEGA")).into();
        words.sort();
        words.dedup();
        assert_eq!(words.len(), Trouble::ALL.len());
        let limited: Vec<_> = Trouble::ALL
            .into_iter()
            .filter(|one| one.passes())
            .collect();
        assert_eq!(limited, [Trouble::Limited, Trouble::Offline, Trouble::Slow]);
    }
}
