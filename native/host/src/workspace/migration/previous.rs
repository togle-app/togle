//! Bring a local Togle Dev checklist into this workspace. The old application
//! can keep running. Its file is never a sync destination.
use super::{ORIGINAL_AGENT_SESSION, Workspace};
use crate::{cli::found::Thread, workspace::TaskLinks};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use togle_session::Reply;

impl Workspace {
    pub(crate) fn previous_tasks(
        &mut self,
        threads: Vec<(u64, Thread)>,
        review: Option<&str>,
    ) -> Result<Reply> {
        let file = crate::local::earlier_dev()
            .context("Could not locate your earlier Togle Dev data.")?
            .join("to-do.md");
        let meta = file
            .symlink_metadata()
            .context("No earlier Togle Dev task list was found on this computer.")?;
        ensure!(meta.is_file(), "Choose a regular Togle Dev checklist.");
        let folder = file
            .parent()
            .context("Missing earlier task folder")?
            .canonicalize()?;
        ensure!(
            self.path
                .parent()
                .context("Missing workspace")?
                .canonicalize()?
                != folder,
            "This workspace already uses that checklist."
        );
        let data = Self::read_markdown(&file)?;
        self.copy_earlier_tasks(&data, threads, review)
    }

    fn copy_earlier_tasks(
        &mut self,
        data: &str,
        threads: Vec<(u64, Thread)>,
        review: Option<&str>,
    ) -> Result<Reply> {
        let (mut next, new, existing) = self.plan_markdown(data)?;
        // A title can be shared by several accounts. Even an exact reference
        // is ambiguous when two different sessions claim the same thread.
        let mut sessions = BTreeMap::new();
        for (id, thread) in threads {
            let provider = thread.provider.key();
            if thread.profile != provider
                && !thread
                    .profile
                    .strip_prefix(provider)
                    .is_some_and(|suffix| suffix.starts_with('-'))
            {
                continue;
            }
            let key = format!("{}:{}", thread.profile, thread.thread);
            let known = sessions.entry(key).or_insert(Some(id));
            if *known != Some(id) {
                *known = None;
            }
        }

        let mut added_links = BTreeMap::new();
        let mut missing = 0;
        for task in &mut next.tasks[self.records.tasks.len()..] {
            let Some(reference) = task.notes.strip_prefix(ORIGINAL_AGENT_SESSION) else {
                continue;
            };
            match sessions.get(reference) {
                Some(Some(id)) => {
                    added_links.insert(task.id, *id);
                    // The live link replaces the technical reference in the heading.
                    task.notes.clear();
                }
                _ => missing += 1,
            }
        }
        // Recompute against the same bytes we will import. No editor change,
        // device refresh or stale button can silently select different links.
        let selected = &next.tasks[self.records.tasks.len()..];
        let signature = serde_json::to_vec(&(data, selected, existing, &added_links))?;
        let key = format!("{:x}", Sha256::digest(signature));
        if let Some(review) = review {
            ensure!(
                key == review,
                "Tasks or agent links changed. Review the copy again."
            );
            if new != 0 {
                let mut links = self.links.clone();
                for (&task, &session) in &added_links {
                    links.insert(
                        task,
                        TaskLinks {
                            version: 1,
                            sessions: vec![session],
                            updated_at: None,
                        },
                    );
                }
                // Persist the links first. Recovery drops links to an absent
                // task, so a failed copy can never publish an unlinked task.
                if !added_links.is_empty() || self.links_need_save {
                    self.persist_links(&links)?;
                }
                if let Err(error) = self.persist(&next) {
                    self.links_need_save = true;
                    self.persist_pending_links()?;
                    return Err(error);
                }
                self.links = links;
                self.links_need_save = false;
                self.records = next;
            }
        }
        Ok(Reply::PreviousTasks {
            new,
            existing,
            linked: added_links.len(),
            missing,
            review: key,
            applied: review.is_some(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::Provider;

    const FILE: &str = concat!(
        "# Work\n- [ ] Edit <!-- togle:task=codex-p-11223344556677889900:doc --> ",
        "<!-- togle:id=0123456789abcdef0123456789abcdef -->\n",
        "- [x] Finish <!-- togle:task=claude:doc -->\n- [ ] Edit\n"
    );

    fn threads(id: u64) -> Vec<(u64, Thread)> {
        vec![(
            id,
            Thread {
                profile: "codex-p-11223344556677889900".into(),
                provider: Provider::Codex,
                thread: "doc".into(),
            },
        )]
    }

    #[test]
    fn review_is_read_only_and_commit_preserves_done_and_exact_account_links() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut work = Workspace::load(root.path())?;
        let Reply::PreviousTasks {
            review,
            new: 3,
            existing: 0,
            linked: 1,
            missing: 1,
            applied: false,
        } = work.copy_earlier_tasks(FILE, threads(14), None)?
        else {
            panic!("preview")
        };
        assert!(work.tasks().is_empty());
        assert!(
            work.copy_earlier_tasks(&FILE.replace("Edit", "Later"), threads(14), Some(&review))
                .is_err()
        );
        assert!(
            work.copy_earlier_tasks(FILE, threads(15), Some(&review))
                .is_err()
        );
        assert!(work.tasks().is_empty());
        work.copy_earlier_tasks(FILE, threads(14), Some(&review))?;
        let mut reopened = Workspace::load(root.path())?;
        let tasks = reopened.tasks();
        assert_eq!(tasks.len(), 3);
        assert_eq!(tasks[0].sessions, [14]);
        assert!(tasks[0].notes.is_empty());
        assert!(tasks[1].done && tasks[1].sessions.is_empty());
        assert!(tasks[1].notes.ends_with("claude:doc"));
        assert!(tasks[2].sessions.is_empty());
        assert!(matches!(
            reopened.copy_earlier_tasks(FILE, threads(14), None)?,
            Reply::PreviousTasks {
                new: 0,
                existing: 3,
                ..
            }
        ));
        assert!(
            reopened
                .copy_earlier_tasks(FILE, threads(14), Some(&review))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn ambiguous_thread_ids_never_guess_a_link() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut work = Workspace::load(root.path())?;
        let mut duplicate = threads(2);
        duplicate.extend(threads(9));
        assert!(matches!(
            work.copy_earlier_tasks(FILE, duplicate, None)?,
            Reply::PreviousTasks {
                new: 3,
                linked: 0,
                missing: 2,
                ..
            }
        ));
        Ok(())
    }
}
