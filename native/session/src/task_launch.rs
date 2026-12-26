//! Review an installed agent for a new linked Task. The phone cannot
//! choose a command, path or session. The host resolves its current offer.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_PROFILES: usize = 500;
fn token(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Offer {
    pub grant: String,
    pub folder: String,
    pub profiles: Vec<Profile>,
    /// A saved phone task can stay private while using this master.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub personal: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Profile {
    pub key: String,
    pub name: String,
    /// Such as "codex", for its mark. An earlier host leaves it out.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
}

impl Offer {
    pub fn valid(&self) -> bool {
        let mut ids = BTreeSet::new();
        let safe = |value: &str| {
            !value.trim().is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
        };
        token(&self.grant)
            && safe(&self.folder)
            && self.profiles.len() <= MAX_PROFILES
            && self.profiles.iter().all(|p| {
                let named = p.agent.is_empty() || safe(&p.agent);
                token(&p.key) && ids.insert(&p.key) && safe(&p.name) && named
            })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Start {
    pub grant: String,
    pub profile: String,
    /// No personal ID is sent. The reviewed prompt goes to the new CLI separately.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub personal: bool,
}

impl Start {
    pub fn current(&self, offer: &Offer) -> bool {
        self.grant == offer.grant
            && (!self.personal || offer.personal)
            && offer.valid()
            && offer.profiles.iter().any(|p| p.key == self.profile)
    }
}

pub fn valid_prompt(text: &str) -> bool {
    !text.is_empty()
        && text.trim() == text
        && !text.starts_with('/')
        && crate::quote::fits_reply(text)
        && !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Started(String),
    Denied,
    Changed,
    Unavailable,
}

/// The process may have started even if the final send receipt was lost.
/// Never retry an unconfirmed send or start another agent automatically.
pub struct Receipt {
    pub master: String,
    pub task: Option<Linked>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Linked {
    Shared(u64),
    Personal,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_start_is_bound_to_one_offer_without_any_terminal_input() {
        let mut offer = Offer {
            personal: false,
            grant: "a".repeat(64),
            folder: "project".into(),
            profiles: vec![Profile {
                key: "b".repeat(64),
                name: "Release · Codex".into(),
                agent: "codex".into(),
            }],
        };
        let start = Start {
            personal: false,
            grant: offer.grant.clone(),
            profile: offer.profiles[0].key.clone(),
        };
        assert!(start.current(&offer));
        let json = serde_json::to_value(&start).unwrap();
        assert!(json.get("personal").is_none());
        let private = Start {
            personal: true,
            ..start.clone()
        };
        assert!(!private.current(&offer));
        offer.personal = true;
        assert!(private.current(&offer));
        for key in ["command", "folder", "text", "session", "pid", "provider"] {
            let mut value = serde_json::to_value(&start).unwrap();
            value[key] = true.into();
            assert!(serde_json::from_value::<Start>(value).is_err());
        }
        offer.grant = "f".repeat(64);
        assert!(!start.current(&offer));
        offer.grant = start.grant.clone();
        offer.profiles[0].key = "d".repeat(64);
        assert!(!start.current(&offer));
        offer.profiles.push(offer.profiles[0].clone());
        assert!(!offer.valid());
        assert!(valid_prompt("Check tests\nReport back."));
        for input in ["", " ", "/quit", " /exit", "\u{1b}", "a\r\nb"] {
            assert!(!valid_prompt(input));
        }
    }
}
