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
