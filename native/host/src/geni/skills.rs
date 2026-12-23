//! The host owns the skill library. Desktop and paired requests run on
//! the same serialized host loop and compare the version before each use.
use super::{
    Geni,
    storage::{Kind, Record},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use togle_session::{
    GeniChatMessage,
    skills::{
        SKILL_CHANGED, SKILL_LIMIT, SkillCommand, SkillDraft, SkillResult, SkillRevision,
        SkillSummary,
    },
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    at: SkillRevision,
    skill: SkillDraft,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Library {
    format: u8,
    entries: Vec<Stored>,
}

fn validate(skill: &SkillDraft) -> Result<()> {
    skill.validate().map_err(anyhow::Error::msg)?;
    ensure!(
        ![&skill.name, &skill.key, &skill.instructions]
            .into_iter()
            .any(|value| crate::credentials::contains_secret(value)),
        "Leave credentials out of reusable instructions."
    );
    Ok(())
}

pub(super) fn take_over(record: &Record) -> Result<()> {
    Library::read(record).map(drop)
}

impl Library {
    fn record(root: &std::path::Path) -> Record {
        Record::new(root, Kind::Skills, "")
    }

    fn load(root: &std::path::Path) -> Result<Self> {
        let saved = Self::read(&Self::record(root))?;
        Ok(saved.unwrap_or(Self {
            format: 1,
            entries: Vec::new(),
        }))
    }

    fn read(record: &Record) -> Result<Option<Self>> {
        let check = |library: &Self| {
            ensure!(
                library.format == 1 && library.entries.len() <= SKILL_LIMIT,
                "Unsupported skill library."
            );
            let mut ids = BTreeSet::new();
            let mut keys = BTreeSet::new();
            for entry in &library.entries {
                validate(&entry.skill)?;
                ensure!(
                    entry.at.version > 0
                        && entry.at.id.len() == 32
                        && entry.at.id.bytes().all(|b| b.is_ascii_hexdigit())
                        && ids.insert(&entry.at.id)
                        && keys.insert(&entry.skill.key),
                    "Invalid skill library."
                );
            }
            Ok(())
        };
        record.adopt(check, Self::join)
    }

    /// An older version of Togle started with an empty library. A shortcut that both use gets a number there.
    fn join(&mut self, later: Self) -> bool {
        for mut entry in later.entries.into_iter().rev() {
            if self.entries.iter().any(|kept| {
                kept.at.id == entry.at.id
                    || kept.skill.name == entry.skill.name
                        && kept.skill.instructions == entry.skill.instructions
            }) {
                continue;
            }
            let base = entry.skill.key.clone();
            let mut number = 1;
            while self
                .entries
                .iter()
                .any(|kept| kept.skill.key == entry.skill.key)
            {
                number += 1;
                let short: String = base.chars().take(29).collect();
                entry.skill.key = format!("{}-{number}", short.trim_end_matches('-'));
            }
            self.entries.insert(0, entry);
        }
        self.entries.len() <= SKILL_LIMIT
    }

    fn persist(&self, geni: &Geni) -> Result<()> {
        Self::record(&geni.root).write(self)
    }

    fn index(&self, at: &SkillRevision) -> Result<usize> {
        self.entries
            .iter()
            .position(|item| &item.at == at)
            .context(SKILL_CHANGED)
    }

    fn save(&mut self, at: Option<SkillRevision>, mut skill: SkillDraft) -> Result<()> {
        validate(&skill)?;
        let index = at
            .as_ref()
            .map(|revision| self.index(revision))
            .transpose()?;
        ensure!(
            !self
                .entries
                .iter()
                .enumerate()
                .any(|(i, item)| Some(i) != index && item.skill.key == skill.key),
            "That shortcut is already in use."
        );
        skill.name = skill.name.trim().to_owned();
        skill.instructions = skill.instructions.trim().to_owned();
        if let Some(index) = index {
            let entry = &mut self.entries[index];
            entry.at.version = entry.at.version.checked_add(1).context(SKILL_CHANGED)?;
            entry.skill = skill;
        } else {
            ensure!(
                self.entries.len() < SKILL_LIMIT,
                "Remove an unused skill before creating another."
            );
            let id = super::new_context()?;
            ensure!(
                !self.entries.iter().any(|item| item.at.id == id),
                "Choose Create skill again."
            );
            self.entries.insert(
                0,
                Stored {
                    at: SkillRevision { id, version: 1 },
                    skill,
                },
            );
        }
        Ok(())
    }

    fn catalog(self, geni: &Geni) -> SkillResult {
        let favorites = if self.entries.is_empty() {
            Vec::new()
        } else {
            super::memory::shortcuts::favorites(geni).unwrap_or_default()
        };
        SkillResult::Catalog {
            skills: self
                .entries
                .into_iter()
                .map(|Stored { at, skill }| SkillSummary {
                    favorite_rank: favorites
                        .iter()
                        .position(|fav| *fav == at)
                        .map(|index| index as u8 + 1),
                    at,
                    key: skill.key,
                    name: skill.name,
                    needs_input: skill.instructions.contains("{input}"),
                    summary: summary(&skill.instructions),
                })
                .collect(),
        }
    }
}

pub(super) fn keys(
    root: &std::path::Path,
) -> Result<std::collections::BTreeMap<SkillRevision, String>> {
    Ok(Library::load(root)?
        .entries
        .into_iter()
        .map(|entry| (entry.at, entry.skill.key))
        .collect())
}

impl Geni {
    pub(crate) fn skills(&self, command: SkillCommand) -> Result<SkillResult> {
        let mut library = Library::load(&self.root)?;
        match command {
            SkillCommand::List => return Ok(library.catalog(self)),
            SkillCommand::Read { at } => {
                let index = library.index(&at)?;
                return Ok(SkillResult::Edit {
                    at,
                    skill: library.entries.swap_remove(index).skill,
                });
            }
            SkillCommand::Save { at, skill } => library.save(at, skill)?,
            SkillCommand::Delete { at } => {
                let index = library.index(&at)?;
                library.entries.remove(index);
            }
        }
        library.persist(self)?;
        Ok(library.catalog(self))
    }

    pub(super) fn skill_fingerprints(&self) -> Result<BTreeSet<String>> {
        Library::load(&self.root)?
            .entries
            .iter()
            .map(|entry| {
                super::account::digest(super::memory::normalize(&entry.skill.instructions))
            })
            .collect()
    }

    pub(crate) fn expand_skill(
        &self,
        at: &SkillRevision,
        messages: &mut [GeniChatMessage],
    ) -> Result<()> {
        super::validate_messages(messages)?;
        let Some(prompt) = messages.last_mut() else {
            bail!("Enter a question.")
        };
        let library = Library::load(&self.root)?;
        let skill = &library.entries[library.index(at)?].skill;
        prompt.text = skill.expand(&prompt.text).map_err(anyhow::Error::msg)?;
        Ok(())
    }
}

/// One line for the menu. The full text stays in the skill editor.
fn summary(instructions: &str) -> String {
    let mut line = String::new();
    for word in instructions.split_whitespace() {
        if line.chars().count() + word.chars().count() > 90 {
            line.push('…');
            break;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(key: &str) -> SkillDraft {
        SkillDraft {
            name: " Project progress ".into(),
            key: key.to_owned(),
            instructions: " Get updates from {input} ".into(),
        }
    }

    fn save(geni: &Geni, key: &str, at: Option<SkillRevision>) -> Result<SkillRevision> {
        let SkillResult::Catalog { skills } = geni.skills(SkillCommand::Save {
            at,
            skill: draft(key),
        })?
        else {
            panic!()
        };
        Ok(skills.into_iter().find(|s| s.key == key).unwrap().at)
    }

    #[test]
    fn library_survives_restart_and_old_revisions_cannot_edit_run_or_delete() -> Result<()> {
        let root = tempfile::tempdir()?;
        let open = || Geni::new(root.path().to_owned());
        let first = save(&open(), "progress", None)?;
        assert!(save(&open(), "progress", None).is_err());
        let SkillResult::Edit { at, skill } =
            open().skills(SkillCommand::Read { at: first.clone() })?
        else {
            panic!()
        };
        assert_eq!(at, first);
        assert_eq!(skill.name, "Project progress");
        assert_eq!(skill.instructions, "Get updates from {input}");
        let next = save(&open(), "plan", Some(first.clone()))?;
        assert_eq!(next.id, first.id);
        assert_eq!(next.version, 2);
        assert!(save(&open(), "oops", Some(first.clone())).is_err());
        assert!(
            open()
                .skills(SkillCommand::Delete { at: first.clone() })
                .is_err()
        );
        let mut messages = [
            GeniChatMessage {
                user: true,
                text: "/progress Old".into(),
            },
            GeniChatMessage {
                user: true,
                text: "/plan Claude".into(),
            },
        ];
        assert!(open().expand_skill(&first, &mut messages).is_err());
        open().expand_skill(&next, &mut messages)?;
        assert_eq!(messages[0].text, "/progress Old");
        assert_eq!(messages[1].text, "Get updates from Claude");
        open().skills(SkillCommand::Delete { at: next.clone() })?;
        let recreated = save(&open(), "plan", None)?;
        assert_ne!(next.id, recreated.id);
        assert!(open().skills(SkillCommand::Read { at: next }).is_err());
        Ok(())
    }

    #[test]
    fn storage_rejects_secrets_and_preserves_an_unreadable_library() -> Result<()> {
        let root = tempfile::tempdir()?;
        let geni = Geni::new(root.path().to_owned());
        for line in [
            "password=fixture",
            "ghp_abc12345678901234567890",
            "api_key: fake",
            "TOKEN=example",
            "MY_API_KEY=fixture",
            "user --password fixture",
        ] {
            let mut skill = draft("progress");
            skill.instructions = line.to_string();
            assert!(
                geni.skills(SkillCommand::Save { at: None, skill }).is_err(),
                "{line}"
            );
        }
        let path = root.path().join("geni-skills.json");
        assert!(!path.exists());
        let damaged = br#"{"format":2,"entries":[]}"#;
        std::fs::write(&path, damaged)?;
        assert!(save(&geni, "draft", None).is_err());
        assert_eq!(std::fs::read(path)?, damaged);
        Ok(())
    }

    #[test]
    fn menu_shows_one_line_of_each_skill_and_a_full_library_accepts_edits_only() -> Result<()> {
        let root = tempfile::tempdir()?;
        let geni = Geni::new(root.path().to_owned());
        let first = save(&geni, "old", None)?;
        for index in 1..SKILL_LIMIT {
            let mut skill = draft(&format!("skill-{index}"));
            skill.name = "概".repeat(60);
            let words = "概 ".repeat(200);
            skill.instructions = format!("Read every\n thread. {words} The last word.");
            geni.skills(SkillCommand::Save { at: None, skill })?;
        }
        assert!(save(&geni, "new", None).is_err());
        save(&geni, "renamed", Some(first))?;
        let menu = serde_json::to_string(&geni.skills(SkillCommand::List)?)?;
        assert!(menu.contains("Get updates from {input}"));
        assert!(menu.contains("Read every thread. 概") && !menu.contains("The last word"));
        assert!(!menu.contains("instructions"));
        // A phone receives the whole list in one frame.
        assert!(menu.len() < 65_536);
        Ok(())
    }
}
