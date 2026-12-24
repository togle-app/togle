//! The host serializes edits made by multiple windows. Keep this UI preference
//! separate from workspace records so a rollback cannot drop the arrangement.
mod subjects;
use anyhow::{Context, Result, ensure};
use std::fs::File;
use std::io::{BufReader, ErrorKind};
use std::path::PathBuf;
use togle_session::{AgentGroup, AgentGroups, GroupChange, Session};

const MAX_BYTES: u64 = 512 * 1024;
const MAX_ENTRIES: usize = 2000;

pub(super) struct Groups {
    path: PathBuf,
    current: Option<AgentGroups>,
}

impl Groups {
    pub(super) fn new(root: &std::path::Path) -> Self {
        Self {
            path: root.join("agent-groups.json"),
            current: None,
        }
    }

    pub(super) fn read(&mut self) -> Result<&AgentGroups> {
        if self.current.is_none() {
            let groups = match File::open(&self.path) {
                Ok(file) => {
                    ensure!(
                        file.metadata()?.len() <= MAX_BYTES,
                        "Agent groups file is too large"
                    );
                    serde_json::from_reader(BufReader::new(file))
                        .context("Could not read saved agent groups")?
                }
                Err(error) if error.kind() == ErrorKind::NotFound => AgentGroups::default(),
                Err(error) => return Err(error.into()),
            };
            self.current = Some(groups);
        }
        Ok(self.current.as_ref().unwrap())
    }

    pub(super) fn change(
        &mut self,
        version: u64,
        change: GroupChange,
        sessions: &[Session],
    ) -> Result<AgentGroups> {
        let mut groups = self.read()?.clone();
        ensure!(
            groups.version == version,
            "Agent groups changed in another window. Check the list and try again."
        );
        let next = version
            .checked_add(1)
            .context("Agent group version overflow")?;
        let valid = |key: &str, groups: &AgentGroups| {
            key.len() <= 600
                && (groups.made.iter().any(|g| g.key == key)
                    || sessions
                        .iter()
                        .any(|s| eligible(s) && AgentGroups::home(s) == key))
        };
        let check = |id| -> Result<()> {
            ensure!(
                sessions.iter().any(|s| eligible(s) && s.id == id),
                "Choose an agent session to change its group"
            );
            Ok(())
        };
        match change {
            GroupChange::Make { name } => {
                let name = clean(name, 60)?;
                ensure!(!name.is_empty(), "Enter a group name");
                ensure!(groups.made.len() < 50, "You can make up to 50 groups");
                groups.made.push(AgentGroup {
                    key: format!("made:{next}"),
                    name,
                });
            }
            GroupChange::Remove { group } => {
                let before = groups.made.len();
                groups.made.retain(|g| g.key != group);
                ensure!(groups.made.len() < before, "Choose a group you created");
                groups.placed.retain(|_, key| *key != group);
                groups
                    .subjects
                    .placed
                    .retain(|id, _| groups.placed.contains_key(id));
                groups.subjects.folded.retain(|entry| entry.group != group);
            }
            GroupChange::Rename { group, name } => {
                let name = clean(name, 60)?;
                ensure!(valid(&group, &groups), "Unknown agent group");
                if let Some(made) = groups.made.iter_mut().find(|g| g.key == group) {
                    ensure!(!name.is_empty(), "Enter a group name");
                    made.name = name;
                } else if name.is_empty() {
                    groups.names.remove(&group);
                } else {
                    groups.names.insert(group, name);
                }
            }
            GroupChange::SortSubjects { context } => subjects::enable(&mut groups, context),
            GroupChange::PlaceInSubject {
                session,
                group,
                subject,
                earlier,
            } => {
                subjects::place(&mut groups, sessions, session, group, subject, earlier)?;
            }
            GroupChange::FoldSubject {
                group,
                subject,
                earlier,
                folded,
            } => {
                subjects::fold(&mut groups, sessions, group, subject, earlier, folded)?;
            }
            GroupChange::Place { session, group } => {
                check(session)?;
                groups.subjects.placed.remove(&session);
                if let Some(key) = group {
                    ensure!(
                        key != "scheduled" && valid(&key, &groups),
                        "Unknown destination group"
                    );
                    groups.placed.insert(session, key);
                } else {
                    groups.placed.remove(&session);
                }
            }
            GroupChange::Title { session, name } => {
                check(session)?;
                let name = clean(name, 120)?;
                if name.is_empty() {
                    groups.titles.remove(&session);
                } else {
                    groups.titles.insert(session, name);
                }
            }
            GroupChange::Archive { session, archived } => {
                check(session)?;
                if archived {
                    groups.archived.insert(session);
                } else {
                    groups.archived.remove(&session);
                }
            }
        }
        self.save(groups)
    }

    pub(super) fn save(&mut self, mut groups: AgentGroups) -> Result<AgentGroups> {
        let next = groups
            .version
            .checked_add(1)
            .context("Agent group version overflow")?;
        ensure!(
            self.read()?.version == groups.version,
            "Agent groups changed in another window. Check the list and try again."
        );
        ensure!(
            [
                groups.subjects.sorted.len(),
                groups.subjects.placed.len(),
                groups.subjects.folded.len(),
                groups.placed.len(),
                groups.titles.len(),
                groups.archived.len(),
                groups.names.len()
            ]
            .into_iter()
            .all(|size| size <= MAX_ENTRIES),
            "Too many saved agent list changes"
        );
        groups.version = next;
        let file = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
        serde_json::to_writer(file.as_file(), &groups)?;
        ensure!(
            file.as_file().metadata()?.len() <= MAX_BYTES,
            "Agent groups file is too large"
        );
        file.as_file().sync_all()?;
        file.persist(&self.path)?;
        self.current = Some(groups.clone());
        Ok(groups)
    }
}

fn eligible(s: &Session) -> bool {
    s.agent_item()
}

fn clean(name: String, max: usize) -> Result<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    ensure!(
        name.chars().count() <= max && !name.chars().any(char::is_control),
        "Use up to {max} characters"
    );
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(id: u64, agent: bool) -> Session {
        serde_json::from_value(json!({
            "id":id, "pid":412, "folder":"/work/togle/.claude/worktrees/abc",
            "cli":agent.then(||json!({"id":"profile-1","provider":"claude","name":"Work"}))
        }))
        .unwrap()
    }

    #[test]
    fn moving_or_removing_a_group_preserves_terminal_location_and_saved_edits() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Groups::new(root.path());
        let sessions = [sample(24, true), sample(11, false)];
        let first = store
            .change(
                0,
                GroupChange::Make {
                    name: "  Review    work ".into(),
                },
                &sessions,
            )
            .unwrap();
        assert_eq!(first.made[0].name, "Review work");
        let group = first.made[0].key.clone();
        let place = |session| GroupChange::Place {
            session,
            group: Some(group.clone()),
        };
        assert!(store.change(1, place(11), &sessions).is_err());
        let placed = store.change(1, place(24), &sessions).unwrap();
        assert_eq!(placed.placed[&24], group);
        store
            .change(
                2,
                GroupChange::Archive {
                    session: 24,
                    archived: true,
                },
                &sessions,
            )
            .unwrap();
        store
            .change(
                3,
                GroupChange::Title {
                    session: 24,
                    name: "Report".into(),
                },
                &sessions,
            )
            .unwrap();
        let mut store = Groups::new(root.path());
        let saved = store.read().unwrap();
        assert_eq!(saved.placed.len(), 1);
        assert_eq!(saved.placed[&24], group);
        assert!(saved.archived.contains(&24));
        assert_eq!(saved.title(&sessions[0]), "Report");
        let after = store
            .change(4, GroupChange::Remove { group }, &sessions)
            .unwrap();
        assert!(after.made.is_empty() && after.placed.is_empty());
        assert_eq!(after.group(&sessions[0]), AgentGroups::home(&sessions[0]));
        assert_eq!(
            sessions[0].folder.to_str().unwrap(),
            "/work/togle/.claude/worktrees/abc"
        );
        assert!(after.archived.contains(&24));
        assert!(
            !store
                .change(
                    5,
                    GroupChange::Archive {
                        session: 24,
                        archived: false
                    },
                    &sessions
                )
                .unwrap()
                .archived
                .contains(&24)
        );
    }

    #[test]
    fn reject_stale_or_unavailable_destinations_without_saving_a_partial_change() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Groups::new(root.path());
        let sessions = [sample(99, true)];
        let make = GroupChange::Make {
            name: "Next".into(),
        };
        let current = store.change(0, make.clone(), &sessions).unwrap();
        assert!(store.change(0, make, &sessions).is_err());
        for change in [
            GroupChange::Make { name: " ".into() },
            GroupChange::Rename {
                group: "made:1".into(),
                name: "a".repeat(61),
            },
            GroupChange::Place {
                session: 99,
                group: Some("made:99".into()),
            },
            GroupChange::Archive {
                session: 88,
                archived: true,
            },
            GroupChange::Remove {
                group: AgentGroups::home(&sessions[0]),
            },
        ] {
            assert!(store.change(1, change, &sessions).is_err());
        }
        assert_eq!(store.read().unwrap(), &current);
        assert_eq!(Groups::new(root.path()).read().unwrap(), &current);
    }

    #[test]
    fn unreadable_preferences_stay_untouched() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Groups::new(root.path());
        std::fs::write(&store.path, "{bad").unwrap();
        assert!(
            store
                .change(
                    0,
                    GroupChange::Make {
                        name: "Next".into()
                    },
                    &[]
                )
                .is_err()
        );
        assert_eq!(std::fs::read_to_string(&store.path).unwrap(), "{bad");
    }
}
