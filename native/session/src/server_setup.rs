//! Private stdin protocol between the managing Dev desktop and the VPS
//! selected by the Dev launcher. There is deliberately no chat or phone RPC.
pub mod assistant;
pub mod sharing;
use crate::SecretText;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub email: String,
    pub operation: Operation,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Inspect,
    Assistant {
        request: assistant::Request,
    },
    Share {
        request: sharing::Request,
    },
    SendCode,
    Verify {
        code: SecretText,
    },
    Join {
        name: String,
        invitation: SecretText,
    },
}

/// Enrollment replies with a single status word. Existing pairings may
/// return only the requested project or phone assistant review.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum Answer {
    Status(Status),
    Sharing(sharing::Review),
    Assistant(assistant::Review),
}

/// No contacts, invitations, codes or remote error strings cross back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    SignedOut,
    CodeSent,
    SignedIn,
    WaitingForApproval,
    AlreadyPaired,
    AccountMismatch,
    Busy,
    Unavailable,
    SignInFailed,
}

/// One line that the watcher on the managing computer prints whenever its
/// connection to a server changes. It never carries what the server said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Progress {
    Connecting,
    /// The first installation builds the host on the server.
    Installing,
    Ready,
    /// The server works for someone and keeps its current version until then.
    Busy,
    Failed {
        reason: Problem,
    },
}

impl Progress {
    /// The server can answer the next steps of its setup.
    pub const fn usable(self) -> bool {
        matches!(self, Self::Ready | Self::Busy)
    }
}

/// Why a server is not connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// This computer doesn't know the name.
    UnknownName,
    Unreachable,
    /// Nobody confirmed the server's identity on this computer yet.
    HostKey,
    /// The server refused the key, or it wants a password.
    SignIn,
    NotLinux,
    /// The SSH user has no systemd session.
    UserSession,
    NoRust,
    NoGhostty,
    /// Another watcher already forwards this computer's services.
    Forwarding,
    /// This computer has no account and relay for Dev.
    DevServices,
    /// The watcher ended.
    Stopped,
    #[serde(other)]
    Install,
}

impl Problem {
    pub fn describe(self, alias: &str) -> String {
        match self {
            Self::UnknownName => {
                format!("This computer doesn’t know {alias}. Check the name in your SSH settings.")
            }
            Self::Unreachable => format!(
                "{alias} didn’t answer. Check that the server is on and that this computer can reach it."
            ),
            Self::HostKey => format!(
                "Nobody confirmed the identity of {alias} on this computer yet. Run ssh {alias} once in a terminal, compare its key and accept it."
            ),
            Self::SignIn => format!(
                "{alias} refused the sign-in. Togle needs an SSH key that works without a password."
            ),
            Self::NotLinux => format!("{alias} doesn’t run Linux. Choose a Linux server."),
            Self::UserSession => format!(
                "The SSH user on {alias} has no systemd session. Run loginctl enable-linger there once."
            ),
            Self::NoRust => format!("{alias} needs Rust 1.92 or later to build the Dev host."),
            Self::NoGhostty => format!(
                "{alias} needs a Ghostty library for its processor. Set TOGLE_NATIVE_VPS_GHOSTTY_VT to its path on the server."
            ),
            Self::Forwarding => format!(
                "Another Dev window already connects {alias} to this computer. Close it there first."
            ),
            Self::DevServices => format!(
                "{alias} needs your Dev account service. Start the local Dev services on this computer or set them in .env.dev."
            ),
            Self::Stopped => format!("The connection to {alias} ended."),
            Self::Install => format!(
                "Togle couldn’t install its host on {alias}. The terminal that started Togle Dev shows why."
            ),
        }
    }
}

pub const SENT_NOTICE: &str = "Check your email for the Togle sign-in code";

/// Accept exactly one SSH alias or user@alias, with no option or path.
pub fn valid_alias(input: &str) -> bool {
    fn part(s: &str) -> bool {
        s.as_bytes()
            .first()
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
    }
    input.len() <= 128
        && input
            .split_once('@')
            .map_or_else(|| part(input), |(user, host)| part(user) && part(host))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_watcher_line_names_a_state_and_an_unknown_reason_stays_readable() {
        let read = |line: &str| serde_json::from_str::<Progress>(line).ok();
        assert_eq!(
            read(r#"{"state":"connecting"}"#),
            Some(Progress::Connecting)
        );
        for line in [r#"{"state":"ready"}"#, r#"{"state":"busy"}"#] {
            assert!(read(line).is_some_and(Progress::usable), "{line}");
        }
        for (reason, expected) in [
            ("sign_in", Problem::SignIn),
            ("host_key", Problem::HostKey),
            ("something_new", Problem::Install),
        ] {
            let line = format!(r#"{{"state":"failed","reason":"{reason}"}}"#);
            let failed = read(&line).expect("a failed connection");
            assert_eq!(failed, Progress::Failed { reason: expected });
            assert!(!failed.usable());
            assert!(expected.describe("my-vps").contains("my-vps"));
        }
        // A login banner or the output of a build is no state.
        for noise in ["Welcome to Ubuntu", "", "42", r#"{"state":"root"}"#] {
            assert!(read(noise).is_none(), "{noise}");
        }
    }
    #[test]
    fn a_destination_is_a_single_argument_and_never_a_command() {
        for alias in ["TSOL", "runner@office-2", "_dev.example.com", "server_3"] {
            assert!(valid_alias(alias));
        }
        for bad in [
            "",
            "@login",
            "-oProxyCommand",
            "vps\n",
            "root@-X",
            "name@domain@host",
            "ssh vps",
            "root@",
            "server;dir",
            "./dev",
            "a&b",
            "127.0.0.1:4040",
            "$x",
            "a|b",
        ] {
            assert!(!valid_alias(bad));
        }
        assert!(!valid_alias(&"a".repeat(129)));
    }
    #[test]
    fn no_other_command_or_permission_can_be_supplied() {
        for operation in [
            serde_json::json!({"step":"grant","permission":"terminal"}),
            serde_json::json!({"step":"join","name":"VPS","invitation":"x","replace":true}),
            serde_json::json!({"step":"verify","code":"123456","allow":true}),
        ] {
            assert!(serde_json::from_value::<Operation>(operation).is_err());
        }
    }
}
