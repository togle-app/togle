use super::vault::{Record, Vault};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::path::Path;
use togle_native_reach::{DeviceKind, Roster};
use togle_session::{PairedChatDraft, PairedChatReceipt, PairedDraftReply, PairedReplyState};

#[derive(Clone, Eq, PartialEq, Serialize)]
pub(super) struct PeerBinding {
    pub account: String,
    pub owner: String,
    pub local: String,
    pub local_membership: u64,
    pub remote: String,
    pub remote_membership: u64,
}

impl PeerBinding {
    pub(super) fn project_tasks_scope(&self) -> Result<String> {
        let scope = serde_json::to_vec(&("paired-project-tasks", self))?;
        Ok(format!("{:x}", Sha256::digest(scope)))
    }

    pub fn matches(&self, roster: &Roster, local: &str, account: &str, at: u64) -> bool {
        self.account == account
            && self.owner == roster.owner().device
            && self.local == local
            && roster.trusted(local, at).is_some_and(|pass| {
                pass.role == DeviceKind::Computer && pass.membership() == self.local_membership
            })
            && roster.trusted(&self.remote, at).is_some_and(|pass| {
                matches!(pass.role, DeviceKind::Computer | DeviceKind::Server)
                    && pass.membership() == self.remote_membership
            })
    }

    pub fn scope(&self, task: &str, runner: &str, conversation: &str) -> Result<String> {
        ensure!(
            (1..=200).contains(&task.len()) && !task.chars().any(char::is_control),
            "Invalid session ID"
        );
        ensure!(
            (1..=80).contains(&runner.len())
                && runner
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte)),
            "Invalid paired agent"
        );
        ensure!(
            conversation.len() == 64 && conversation.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "Invalid paired conversation identity"
        );
        Ok(format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(self, task, runner, conversation))?)
        ))
    }
}

#[derive(Deserialize, Serialize)]
struct Store {
    format: u16,
    revision: u64,
    entries: BTreeMap<String, Entry>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct Entry {
    version: u64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<togle_session::Quote>,
    pub pending: Option<PairedDraftReply>,
}

impl Store {
    fn new() -> Self {
        Self {
            format: 1,
            revision: 0,
            entries: BTreeMap::new(),
        }
    }

    fn write(&mut self, scope: &str, mut next: Entry) -> Result<Entry> {
        self.revision = self
            .revision
            .checked_add(1)
            .context("Paired draft revision exhausted")?;
        if next.text.is_empty() && next.quote.is_none() && next.pending.is_none() {
            self.entries.remove(scope);
            next.version = 0;
        } else {
            next.version = self.revision;
            self.entries.insert(scope.into(), next.clone());
        }
        Ok(next)
    }
}

impl Entry {
    fn snapshot(self, scope: String, runner: String, conversation: String) -> PairedChatDraft {
        PairedChatDraft {
            scope,
            runner,
            conversation,
            version: self.version,
            text: self.text,
            quote: self.quote,
            pending: self.pending,
        }
    }
}

pub(super) fn edit(
    root: &Path,
    scope: String,
    runner: String,
    conversation: String,
    version: u64,
    change: impl FnOnce(&mut Entry) -> Result<()>,
) -> Result<PairedChatDraft> {
    with_store(root, &scope, |store, mut entry| {
        ensure!(
            entry.version == version,
            "This draft changed in another window. Check it and save again."
        );
        change(&mut entry)?;
        Ok((
            store
                .write(&scope, entry)?
                .snapshot(scope.clone(), runner, conversation),
            true,
        ))
    })
}

pub(super) fn reconcile(
    root: &Path,
    scope: String,
    runner: String,
    conversation: String,
    receipts: &[PairedChatReceipt],
) -> Result<PairedChatDraft> {
    with_store(root, &scope, |store, mut entry| {
        let confirmed = entry.pending.as_ref().is_some_and(|pending| {
            receipts.iter().any(|receipt| {
                receipt.id == pending.id
                    && matches!(
                        receipt.state,
                        PairedReplyState::Queued | PairedReplyState::Delivered
                    )
            })
        });
        if confirmed {
            entry.pending = None;
            entry = store.write(&scope, entry)?;
        }
        Ok((
            entry.snapshot(scope.clone(), runner, conversation),
            confirmed,
        ))
    })
}

fn with_store<T>(
    root: &Path,
    scope: &str,
    change: impl FnOnce(&mut Store, Entry) -> Result<(T, bool)>,
) -> Result<T> {
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("reach-paired-chat-drafts.lock"))?;
    lock.lock()?;
    let vault = Vault::new(root)?;
    let mut store = match vault.read(Record::PairedChatDrafts)? {
        Some(value) => serde_json::from_str::<Store>(&value)
            .context("Could not read the saved paired drafts")?,
        None => Store::new(),
    };
    ensure!(
        store.format == 1,
        "This version cannot open the saved paired drafts"
    );
    let entry = store.entries.get(scope).cloned().unwrap_or_default();
    let (result, changed) = change(&mut store, entry)?;
    if changed {
        vault.save(
            Record::PairedChatDrafts,
            &zeroize::Zeroizing::new(serde_json::to_string(&store)?),
        )?;
        #[cfg(target_os = "linux")]
        std::fs::File::open(root)?.sync_all()?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_changes_with_the_agent_session_and_both_memberships() {
        let binding = PeerBinding {
            account: "fixture-account".into(),
            owner: "fixture-owner".into(),
            local: "local-device".into(),
            local_membership: 1,
            remote: "first-remote".into(),
            remote_membership: 2,
        };
        let thread = "f".repeat(64);
        let scope = binding.scope("41", "codex", &thread).unwrap();
        assert_ne!(scope, binding.scope("42", "codex", &thread).unwrap());
        assert_ne!(scope, binding.scope("41", "acp", &thread).unwrap());
        assert_ne!(
            scope,
            binding.scope("41", "codex", &"e".repeat(64)).unwrap()
        );
        for different in [
            PeerBinding {
                local_membership: 4,
                ..binding.clone()
            },
            PeerBinding {
                remote_membership: 4,
                ..binding.clone()
            },
            PeerBinding {
                remote: "second-remote".into(),
                ..binding.clone()
            },
            PeerBinding {
                owner: "new-owner".into(),
                ..binding.clone()
            },
            PeerBinding {
                account: "new-account".into(),
                ..binding.clone()
            },
        ] {
            assert_ne!(scope, different.scope("41", "codex", &thread).unwrap());
        }
    }

    #[test]
    fn a_quote_is_a_draft_even_before_typing_and_survives_a_restart() {
        let mut store = Store::new();
        let quote = togle_session::Quote::from_visible_text("A visible line").unwrap();
        let entry = store
            .write(
                "scope",
                Entry {
                    quote: Some(quote.clone()),
                    ..Entry::default()
                },
            )
            .unwrap();
        assert_ne!(entry.version, 0);
        let mut reopened: Store =
            serde_json::from_slice(&serde_json::to_vec(&store).unwrap()).unwrap();
        assert_eq!(reopened.entries["scope"].quote.as_ref(), Some(&quote));
        assert_eq!(
            reopened.write("scope", Entry::default()).unwrap().version,
            0
        );
        assert!(reopened.entries.is_empty());
        let old: Entry =
            serde_json::from_str(r#"{"version":12,"text":"legacy","pending":null}"#).unwrap();
        assert!(old.quote.is_none());
    }

    #[test]
    fn different_drafts_have_independent_revisions_and_a_recreated_row_is_new() {
        let mut store = Store::new();
        let entry = || Entry {
            text: "fixture".into(),
            ..Entry::default()
        };
        let first = store.write("one", entry()).unwrap();
        let second = store.write("two", entry()).unwrap();
        assert_ne!(first.version, second.version);
        assert_eq!(store.entries["one"].version, first.version);
        assert_eq!(store.write("one", Entry::default()).unwrap().version, 0);
        assert_ne!(store.write("one", entry()).unwrap().version, first.version);
        assert_eq!(store.entries["two"].version, second.version);
    }
}
