//! What a program gets from this computer's environment. The person's own
//! account starts as it does in their terminal. Any other account gets its
//! folder and none of the keys that would replace its sign-in.
use super::{accounts, environment_home, programs};
use anyhow::Result;
use std::{
    ffi::{OsStr, OsString},
    path::Path,
};
use togle_session::Provider;

/// Each name with its new value, or without one when it must go.
pub(crate) type Changes = Vec<(OsString, Option<OsString>)>;

pub(crate) fn for_program(agent: Option<(Provider, &Path)>) -> Result<Changes> {
    let ordinary = agent.is_some_and(|(provider, home)| accounts::ordinary(provider, home));
    changes(
        std::env::vars_os().map(|(name, _)| name),
        agent,
        ordinary,
        programs::search_path(),
    )
}

fn changes(
    names: impl Iterator<Item = OsString>,
    agent: Option<(Provider, &Path)>,
    ordinary: bool,
    path: Option<OsString>,
) -> Result<Changes> {
    let mut changes: Changes = names
        .filter(|name| {
            inside_agent(name) || agent.is_some() && !ordinary && super::is_credential(name)
        })
        .map(|name| (name, None))
        .collect();
    if let Some((provider, home)) = agent {
        // Claude Code keeps more of its settings beside the ordinary folder
        // than in it, and only looks there without this variable. Hermes
        // can have another profile selected, so it always gets a folder.
        let home = if ordinary && provider != Provider::Hermes {
            None
        } else {
            Some(environment_home(provider, home)?.into())
        };
        if let Some(variable) = provider.home_variable() {
            changes.push((variable.into(), home));
        } else {
            anyhow::ensure!(ordinary, "Antigravity CLI uses its own account folder");
        }
        if provider == Provider::Antigravity {
            changes.push(("AGY_CLI_OSC7501".into(), Some("on".into())));
            changes.push(("AGY_CLI_OSC7501_MESSAGES".into(), Some("brief".into())));
        }
    }
    if let Some(path) = path {
        changes.push(("PATH".into(), Some(path)));
    }
    Ok(changes)
}

/// What an agent gives the programs it starts, such as Claude Code. With these a new Claude
/// Code would not save its conversation.
fn inside_agent(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_uppercase();
    // A host that a session started has the key of that session. It is for
    // nobody else.
    if name == crate::cli::tools::KEY || name == crate::cli::tools::COPY {
        return true;
    }
    matches!(
        name.as_str(),
        "CLAUDECODE"
            | "CLAUDE_PID"
            | "CLAUDE_CODE_ENTRYPOINT"
            | "CLAUDE_CODE_EXECPATH"
            | "AGY_CLI_OSC7501"
            | "AGY_CLI_OSC7501_MESSAGES"
    ) || [
        "CLAUDE_CODE_CHILD_",
        "CLAUDE_CODE_MESSAGING_",
        "CLAUDE_CODE_SESSION_",
        "CLAUDE_CODE_STARTER_",
    ]
    .iter()
    .any(|start| name.starts_with(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(agent: Option<(Provider, &Path)>, ordinary: bool) -> Vec<String> {
        let names = [
            "PATH",
            "ANTHROPIC_API_KEY",
            "CLAUDE_CONFIG_DIR",
            "CLAUDECODE",
            "CLAUDE_CODE_CHILD_SESSION",
            "CLAUDE_CODE_MESSAGING_SOCKET",
            "CLAUDE_CODE_USE_BEDROCK",
        ];
        changes(
            names.map(OsString::from).into_iter(),
            agent,
            ordinary,
            Some("wider".into()),
        )
        .unwrap()
        .into_iter()
        .map(|(name, value)| match value {
            Some(value) => format!("{}={}", name.display(), value.display()),
            None => format!("-{}", name.display()),
        })
        .collect()
    }

    const INSIDE: [&str; 3] = [
        "-CLAUDECODE",
        "-CLAUDE_CODE_CHILD_SESSION",
        "-CLAUDE_CODE_MESSAGING_SOCKET",
    ];

    #[test]
    fn the_persons_own_account_starts_like_in_their_terminal() {
        let home = Path::new("own");
        let mut expected: Vec<_> = INSIDE.map(String::from).into();
        expected.extend(["-CLAUDE_CONFIG_DIR", "PATH=wider"].map(String::from));
        assert_eq!(given(Some((Provider::Claude, home)), true), expected);
    }

    #[test]
    fn another_account_gets_its_folder_and_no_key_of_this_computer() {
        let changes = given(Some((Provider::Claude, Path::new("other"))), false);
        for name in [
            "-ANTHROPIC_API_KEY",
            "-CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CONFIG_DIR=other",
        ] {
            assert!(changes.iter().any(|row| row == name), "{name}");
        }
        // The folder must come after the variable was cleared.
        assert!(
            changes.iter().position(|row| row == "-CLAUDE_CONFIG_DIR")
                < changes
                    .iter()
                    .position(|row| row == "CLAUDE_CONFIG_DIR=other")
        );
    }

    #[test]
    fn a_shell_keeps_everything_but_the_marks_of_another_agent() {
        let mut expected: Vec<_> = INSIDE.map(String::from).into();
        expected.push("PATH=wider".into());
        assert_eq!(given(None, false), expected);
    }
}
