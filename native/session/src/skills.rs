//! Shortcuts shared by a computer and its approved Ask Geni clients.
//! A menu gets one short line of each skill. The whole instructions stay on
//! the computer until someone opens the editor or sends the shortcut.
use serde::{Deserialize, Serialize};

pub const SKILL_LIMIT: usize = 60;
pub const SKILL_CHANGED: &str = "That skill changed. Open it again.";
const MAX_EXPANDED: usize = 6_000;

// Keep the products' built-ins reserved even before all screens are available.
const RESERVED: &[&str] = &[
    "team",
    "connect-profile",
    "setup-vps",
    "email-agent",
    "jira-agent",
    "slack-agent",
    "github-agent",
    "activity",
    "settings",
    "pause",
    "meetings",
    "updates",
    "checks",
    "models",
    "calls",
    "goal",
    "decisions",
    "usage",
    "delegate",
    "inbox",
    "schedule-agent",
    "task",
    "prepare",
    "schedule",
    "agenda",
    "risks",
    "reply",
    "recap",
    "compare",
    "memory",
    "remember",
    "skills",
    "create",
    "model",
    "agents",
    "tasks",
    "calendar",
    "scheduled",
    "suggested",
    "help",
    "clear",
];

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SkillRevision {
    pub id: String,
    pub version: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillSummary {
    pub at: SkillRevision,
    pub key: String,
    pub name: String,
    pub needs_input: bool,
    /// One-based position in the current account's top three. Older hosts
    /// return the same catalog without ranking information.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favorite_rank: Option<u8>,
    /// The first words of the instructions, for the shortcut menu.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDraft {
    pub key: String,
    pub name: String,
    pub instructions: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum SkillCommand {
    List,
    Read {
        at: SkillRevision,
    },
    Save {
        at: Option<SkillRevision>,
        skill: SkillDraft,
    },
    Delete {
        at: SkillRevision,
    },
}

impl SkillCommand {
    pub fn writes(&self) -> bool {
        matches!(self, Self::Save { .. } | Self::Delete { .. })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "view", rename_all = "snake_case")]
pub enum SkillResult {
    Catalog {
        skills: Vec<SkillSummary>,
    },
    Edit {
        at: SkillRevision,
        skill: SkillDraft,
    },
}

/// Generated from the name until the user chooses their own shortcut.
pub fn skill_key(name: &str) -> String {
    let mut key = String::new();
    let mut separator = false;
    for c in name.chars().flat_map(char::to_lowercase) {
        if !c.is_ascii_alphanumeric() {
            separator = !key.is_empty();
            continue;
        }
        if separator {
            if key.len() >= 31 {
                break;
            }
            key.push('-');
            separator = false;
        }
        key.push(c);
        if key.len() == 32 {
            break;
        }
    }
    key
}

pub fn built_in(key: &str) -> bool {
    RESERVED.iter().any(|word| word.eq_ignore_ascii_case(key))
}

pub fn skill_parts(text: &str) -> Option<(&str, &str)> {
    let command = text.trim().strip_prefix('/')?;
    let (key, args) = command
        .split_once(char::is_whitespace)
        .unwrap_or((command, ""));
    Some((key, args.trim()))
}

impl SkillDraft {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.name.trim().is_empty()
            || self.name.encode_utf16().count() > 60
            || self.name.chars().any(char::is_control)
        {
            return Err("Give the skill a name of up to 60 characters.");
        }
        if self.key.is_empty() || self.key.len() > 32 || skill_key(&self.key) != self.key {
            return Err("Use up to 32 lowercase letters, numbers and hyphens for the shortcut.");
        }
        if RESERVED.contains(&self.key.as_str()) {
            return Err("That shortcut is already in use.");
        }
        if self.instructions.trim().is_empty()
            || self.instructions.encode_utf16().count() > 4_000
            || self
                .instructions
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
        {
            return Err("Enter instructions of up to 4,000 characters.");
        }
        Ok(())
    }

    pub fn expand(&self, prompt: &str) -> Result<String, &'static str> {
        let (key, args) = skill_parts(prompt).ok_or(SKILL_CHANGED)?;
        if !key.eq_ignore_ascii_case(&self.key) {
            return Err(SKILL_CHANGED);
        }
        let template = self.instructions.trim();
        let count = template.matches("{input}").count();
        if count != 0 && args.is_empty() {
            return Err("Add the missing detail after the shortcut.");
        }
        // Preflight repeated substitutions so a short template can never
        // trigger a large allocation. The model also has an 8 KB limit.
        let bytes = if count > 0 {
            (template.len() - count * "{input}".len())
                .saturating_add(count.saturating_mul(args.len()))
        } else {
            template
                .len()
                .saturating_add(args.len())
                .saturating_add(usize::from(!args.is_empty()))
        };
        let too_long = "Use shorter skill instructions or input.";
        if bytes > 8_000 {
            return Err(too_long);
        }
        let expanded = if count > 0 {
            template.replace("{input}", args)
        } else if args.is_empty() {
            template.to_owned()
        } else {
            format!("{template}\n{args}")
        };
        if expanded.encode_utf16().count() > MAX_EXPANDED {
            return Err(too_long);
        }
        Ok(expanded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(instructions: &str) -> SkillDraft {
        SkillDraft {
            name: "Get updates".into(),
            key: "progress".into(),
            instructions: instructions.into(),
        }
    }

    #[test]
    fn keys_match_the_desktop_format_and_cannot_shadow_builtins() {
        assert_eq!(skill_key("  Get --PROGRESS (v2)  "), "get-progress-v2");
        assert_eq!(skill_key(&"a".repeat(40)).len(), 32);
        assert_eq!(
            skill_key(&format!("{} here", "a".repeat(31))),
            "a".repeat(31)
        );
        let mut skill = example("Read the summary");
        for key in RESERVED
            .iter()
            .chain(["", "two--words", "X", "/name", "-agent", "end-"].iter())
        {
            skill.key = key.to_string();
            assert!(skill.validate().is_err(), "{key}");
        }
        skill.key = "one-project".into();
        assert!(skill.validate().is_ok());
        skill.name = "💡".repeat(31);
        assert!(skill.validate().is_err());
        assert!(example(&"x".repeat(4001)).validate().is_err());
        assert!(example("line\0oops").validate().is_err());
    }

    #[test]
    fn arguments_are_literal_and_never_interpreted_as_another_command() {
        let skill = example("From {input} to {input}");
        assert_eq!(
            skill.expand("/PROGRESS  $1 {input} ").unwrap(),
            "From $1 {input} to $1 {input}"
        );
        assert!(skill.expand("/progress").is_err());
        assert_eq!(skill.expand("/other item"), Err(SKILL_CHANGED));
        assert_eq!(example("/agents").expand("/progress").unwrap(), "/agents");
        assert_eq!(
            example("Summarize")
                .expand("/progress  some\ntext")
                .unwrap(),
            "Summarize\nsome\ntext"
        );
        assert!(
            example(&"{input}".repeat(500))
                .expand(&format!("/progress {}", "a".repeat(8000)))
                .is_err()
        );
        assert!(
            example("{input}")
                .expand(&format!("/progress {}", "a".repeat(6000)))
                .is_ok()
        );
        assert!(
            example("{input}")
                .expand(&format!("/progress {}", "a".repeat(6001)))
                .is_err()
        );
        assert!(
            example("{input}")
                .expand(&format!("/progress {}", "界".repeat(3000)))
                .is_err()
        );
    }
}
