//! The saved skills, for the commands of the box. Only a deliberate Send can
//! invoke a saved instruction. The settings change them.
use super::Listed;
use togle_session::skills::{
    SKILL_CHANGED, SkillCommand, SkillDraft, SkillResult, SkillRevision, SkillSummary, skill_parts,
};

#[derive(Default)]
pub struct Skills {
    available: bool,
    catalog: Vec<SkillSummary>,
    /// The computer sent its list.
    read: bool,
    selected: Option<(String, SkillRevision)>,
    queued: Option<SkillCommand>,
    loading: bool,
    writing: bool,
    /// What came of the last new skill. No later request takes it away.
    end: Option<Result<(), String>>,
}

impl Skills {
    pub fn configure(&mut self, available: bool) {
        if !available {
            *self = Self::default();
        }
        self.available = available;
    }

    pub fn available(&self) -> bool {
        self.available
    }

    /// A new skill is on its way to the computer.
    pub fn saving(&self) -> bool {
        self.writing || self.queued.as_ref().is_some_and(SkillCommand::writes)
    }

    pub fn busy(&self) -> bool {
        self.loading || self.queued.is_some()
    }

    pub fn refresh(&mut self) {
        if self.available && !self.busy() {
            self.queued = Some(SkillCommand::List);
        }
    }

    pub fn take_request(&mut self) -> Option<SkillCommand> {
        let command = self.queued.take()?;
        self.writing = command.writes();
        self.loading = true;
        Some(command)
    }

    pub fn receive(&mut self, reply: SkillResult) {
        self.loading = false;
        if std::mem::take(&mut self.writing) {
            self.end = Some(Ok(()));
        }
        if let SkillResult::Catalog { skills } = reply {
            self.catalog = skills;
            self.read = true;
        }
    }

    pub fn failed(&mut self, message: String) {
        if self.saving() {
            self.end = Some(Err(message));
        }
        self.loading = false;
        self.writing = false;
        self.queued = None;
    }

    pub fn interrupt(&mut self) {
        if self.busy() {
            self.failed(
                "The request was interrupted. Check the saved skills before trying again.".into(),
            );
        }
    }

    /// Selecting /name binds the draft to that version even if a second
    /// client edits the skill while the person is entering arguments.
    pub fn edited(&mut self, draft: &str) {
        if let Some((key, _)) = &self.selected
            && !skill_parts(draft).is_some_and(|(name, _)| name.eq_ignore_ascii_case(key))
        {
            self.selected = None;
        }
    }

    pub fn invocation(&self, draft: &str) -> Result<Option<SkillRevision>, String> {
        let Some((key, args)) = skill_parts(draft) else {
            return Ok(None);
        };
        let selected = self
            .selected
            .as_ref()
            .filter(|(name, _)| key.eq_ignore_ascii_case(name));
        let Some(skill) = self
            .catalog
            .iter()
            .find(|item| key.eq_ignore_ascii_case(&item.key))
        else {
            return Err(if selected.is_some() {
                SKILL_CHANGED.to_owned()
            } else {
                "Choose a skill from the slash menu.".into()
            });
        };
        if selected.is_some_and(|(_, at)| *at != skill.at) {
            return Err(SKILL_CHANGED.to_owned());
        }
        if skill.needs_input && args.is_empty() {
            return Err(format!("Add a detail after /{}.", skill.key));
        }
        Ok(Some(skill.at.clone()))
    }

    /// Whether a saved skill goes by this name.
    pub fn has(&self, key: &str) -> bool {
        self.named(key).is_some()
    }

    fn named(&self, key: &str) -> Option<&SkillSummary> {
        let mut skills = self.catalog.iter();
        skills.find(|skill| skill.key.eq_ignore_ascii_case(key))
    }

    /// Such as "/brief, /triage". None before the computer sent its list.
    pub fn in_words(&self) -> Option<String> {
        let keys = self.catalog.iter().map(|skill| format!("/{}", skill.key));
        self.read.then(|| match self.catalog.is_empty() {
            true => "None".to_owned(),
            false => keys.collect::<Vec<_>>().join(", "),
        })
    }

    /// The saved skills, for the list of the commands.
    pub fn listed(&self) -> impl Iterator<Item = Listed> + '_ {
        self.catalog.iter().map(|skill| Listed {
            name: skill.key.clone(),
            title: match skill.summary.trim() {
                "" => skill.name.clone(),
                summary => summary.to_owned(),
            },
            example: match skill.needs_input {
                true => "{input}".to_owned(),
                false => String::new(),
            },
        })
    }

    /// The skill in these words, when it stands for another command. Its
    /// computer has to tell the whole of it.
    pub fn stands_for_command(&self, words: &str) -> Option<SkillRevision> {
        let skill = self.named(skill_parts(words)?.0)?;
        let command = skill.summary.trim_start().starts_with('/');
        command.then(|| skill.at.clone())
    }

    /// Saves a new skill with the next request.
    pub fn add(&mut self, skill: SkillDraft) {
        self.end = None;
        self.queued = Some(SkillCommand::Save { at: None, skill });
    }

    /// What came of the new skill, once. None while nobody knows it.
    pub fn take_end(&mut self) -> Option<Result<(), String>> {
        self.end.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog(version: u64) -> SkillResult {
        SkillResult::Catalog {
            skills: vec![SkillSummary {
                at: SkillRevision {
                    id: "a".repeat(32),
                    version,
                },
                name: "Get updates".into(),
                key: "progress".into(),
                needs_input: true,
                favorite_rank: None,
                summary: String::new(),
            }],
        }
    }

    #[test]
    fn saved_shortcuts_do_not_run_until_complete_or_follow_an_edit() {
        let mut skills = Skills::default();
        skills.configure(true);
        skills.receive(catalog(1));
        assert!(skills.invocation("/progress").is_err());
        assert!(skills.invocation("/unknown hello").is_err());
        assert_eq!(skills.invocation("plain message"), Ok(None));
        let at = skills.invocation("/PROGRESS test").unwrap().unwrap();
        skills.selected = Some(("progress".to_owned(), at));
        skills.edited("/progress Example");
        skills.receive(catalog(2));
        assert_eq!(
            skills.invocation("/progress User"),
            Err(SKILL_CHANGED.into())
        );
        skills.edited("");
        assert_eq!(
            skills
                .invocation("/progress User")
                .unwrap()
                .unwrap()
                .version,
            2
        );
        skills.configure(false);
        assert!(skills.invocation("/progress User").is_err());
    }

    #[test]
    fn a_skill_can_stand_for_a_command_and_ask_for_its_words() {
        let mut skills = Skills::default();
        skills.configure(true);
        let SkillResult::Catalog { skills: mut rows } = catalog(1) else {
            unreachable!()
        };
        rows[0].summary = "/updates {input}".into();
        skills.receive(SkillResult::Catalog { skills: rows });
        assert!(skills.has("Progress") && !skills.has("release"));
        assert!(skills.stands_for_command("/progress VEGA").is_some());
        assert!(skills.stands_for_command("/other VEGA").is_none());
        let listed: Vec<_> = skills.listed().collect();
        assert_eq!(listed[0].title, "/updates {input}");
        assert_eq!(listed[0].example, "{input}");
        skills.receive(catalog(2));
        assert!(skills.stands_for_command("/progress VEGA").is_none());
        assert_eq!(skills.listed().next().unwrap().title, "Get updates");
    }

    #[test]
    fn a_new_skill_counts_as_saved_only_after_an_answer() {
        let mut skills = Skills::default();
        skills.refresh();
        assert!(skills.take_request().is_none(), "this computer has none");
        skills.configure(true);
        skills.refresh();
        assert!(matches!(skills.take_request(), Some(SkillCommand::List)));
        skills.receive(catalog(1));
        skills.add(SkillDraft {
            name: "Get updates".into(),
            key: "updates-now".into(),
            instructions: "Report {input}".into(),
        });
        assert!(skills.saving());
        let _ = skills.take_request();
        assert!(skills.saving());
        skills.interrupt();
        assert!(!skills.busy() && !skills.saving());
        // The list can be read again before someone looks.
        skills.refresh();
        let _ = skills.take_request();
        skills.receive(catalog(1));
        assert!(skills.take_end().is_some_and(|end| end.is_err()));
        assert!(skills.take_end().is_none());
        skills.configure(false);
        assert!(skills.catalog.is_empty());
    }
}
