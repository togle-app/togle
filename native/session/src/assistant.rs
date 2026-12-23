//! The desktop owns the identity for this assistant account. Clients send
//! only the name and the revision that they actually reviewed.
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

pub const DEFAULT_NAME: &str = "Geni";
pub const INVALID: &str = "Start with a letter. Use up to 24 characters.";
pub const PURPOSE: &str = "I track your agents across devices, flag decisions that need you and help before, during and after meetings.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub name: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rename {
    pub at: String,
    pub name: String,
}

pub fn valid(name: &str) -> bool {
    static NAME: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\A\p{L}[\p{L}\p{M}\p{N} '’.-]*\z").unwrap());
    name.len() <= 96
        && name == name.trim()
        && name.encode_utf16().count() <= 24
        && NAME.is_match(name)
}

pub fn on_behalf(name: &str) -> String {
    format!("{name} · on your behalf")
}

impl Identity {
    pub fn label(&self) -> String {
        on_behalf(&self.name)
    }

    pub fn handoff(&self, text: &str) -> String {
        format!("{}\n{}", self.label(), text.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_editors_use_the_product_name_rules_and_utf16_limit() {
        for name in [
            "Nora",
            "Zoë O’Neill",
            "Jean-François 2",
            "陈小玉",
            "जया",
            "A\u{301}.",
            &"𐐀".repeat(12),
        ] {
            assert!(valid(name), "{name:?}");
        }
        for name in [
            "",
            "  Nora",
            "Nora ",
            "2nd",
            "\u{301}",
            "A\n",
            "A/B",
            "AI:",
            "A_2",
            "a\u{202e}b",
            "Geni🙂",
            &"a".repeat(25),
            &"𐐀".repeat(13),
        ] {
            assert!(!valid(name), "{name:?}");
        }
        assert_eq!(on_behalf(DEFAULT_NAME), "Geni · on your behalf");
    }
}
