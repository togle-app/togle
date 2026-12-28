//! A paired computer addresses a group by a visible member of the current
//! report. Only the owning host resolves a member to a local key or path.
use super::{
    super::{Access, Peer, shares},
    visible,
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use togle_session::{
    AgentGroups, GroupAccess, GroupChange, Provider, Session, SharedAgentGroup, SharedGroupChange,
    SharedGroupKind, project_folder,
};

const CHANGED: &str = "The shared groups or permissions changed. Refresh Sessions and try again.";
const UNAVAILABLE: &str = "This group cannot be changed from this device.";

pub(crate) enum Decision {
    Edit(GroupChange),
    Launch {
        provider: Provider,
        profile: String,
        folder: PathBuf,
    },
}

pub(crate) struct Authority {
    pub access: GroupAccess,
    keys: BTreeMap<u64, String>,
    projects: BTreeMap<u64, PathBuf>,
    members: BTreeMap<u64, u64>,
}

pub(crate) fn authority(
    access: &mut Access,
    peer: &Peer<'_>,
    folder: &crate::reach_setup::SharedFolder,
    groups: &AgentGroups,
    rows: &[Session],
    sections: &BTreeMap<u64, SharedAgentGroup>,
) -> Result<Option<Authority>> {
    let Some(grants) = access.group_grants(peer.book, peer.pass, folder)? else {
        return Ok(None);
    };
    let terminal = grants.terminal;
    let identity = (
        &peer.book.owner().device,
        &peer.pass.keys.device,
        peer.pass.membership(),
        grants,
    );
    let session_ids = rows
        .iter()
        .map(|row| (row.id, row.pid))
        .collect::<BTreeMap<_, _>>();
    let revision = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(
            identity,
            groups.version,
            session_ids,
            sections
        ))?)
    );
    let mut authority = Authority::build(groups, rows, sections, folder, revision);
    if !terminal {
        authority.access.projects.clear();
        authority.projects.clear();
    }
    Ok(Some(authority))
}

impl Authority {
    fn build(
        groups: &AgentGroups,
        rows: &[Session],
        sections: &BTreeMap<u64, SharedAgentGroup>,
        shared: &crate::reach_setup::SharedFolder,
        revision: String,
    ) -> Self {
        let mut keys = BTreeMap::new();
        let mut editable = Vec::new();
        let mut projects = BTreeMap::new();
        let mut members = BTreeMap::new();
        for (&id, section) in sections {
            members.insert(id, section.member);
            if id != section.member {
                continue;
            }
            let Some(row) = rows.iter().find(|s| s.id == id && s.agent_item()) else {
                continue;
            };
            let key = groups.group(row);
            // A rename or removal affects every task in the group. Disallow
            // it for masked names or when an explicit placement is absent.
            let complete = groups.placed.iter().all(|(placed, group)| {
                *group != key || sections.get(placed).is_some_and(|other| other.member == id)
            });
            if complete && groups.name(&key).is_none_or(|name| name == section.name) {
                editable.push(id);
            }
            if section.kind == SharedGroupKind::Project {
                // A moved row can be the first member. Recover the project
                // from the original folder of a visible task, never its alias.
                if let Some(path) = rows
                    .iter()
                    .filter(|s| s.agent_item() && AgentGroups::home(s) == key)
                    .filter_map(|s| {
                        Path::new(project_folder(s.folder.to_str()?))
                            .canonicalize()
                            .ok()
                    })
                    .find(|p| p.is_dir() && shares(shared, p))
                {
                    projects.insert(id, path);
                }
            }
            keys.insert(id, key);
        }
        let access = GroupAccess {
            revision,
            editable,
            projects: projects.keys().copied().collect(),
        };
        Self {
            access,
            keys,
            projects,
            members,
        }
    }

    fn decide(
        self,
        revision: &str,
        change: SharedGroupChange,
        rows: &[Session],
    ) -> Result<Decision> {
        ensure!(self.access.revision == revision, CHANGED);
        let member = change.member();
        let group = self.keys.get(&member).context(CHANGED)?.to_owned();
        let edit = match change {
            SharedGroupChange::Rename { name, .. } => {
                ensure!(self.access.editable.contains(&member), UNAVAILABLE);
                let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
                ensure!(
                    !name.is_empty()
                        && !name.contains(['/', '\\'])
                        && name.chars().count() <= 60
                        && !name.chars().any(char::is_control)
                        && crate::credentials::redacted(&name, 60) == name,
                    "Enter a group name without private details."
                );
                GroupChange::Rename { group, name }
            }
            SharedGroupChange::Remove { .. } => {
                ensure!(
                    self.access.editable.contains(&member) && group.starts_with("made:"),
                    UNAVAILABLE
                );
                GroupChange::Remove { group }
            }
            SharedGroupChange::Place { session, .. } => {
                let source = self.members.get(&session).context(CHANGED)?;
                ensure!(*source != member, CHANGED);
                let row = rows
                    .iter()
                    .find(|s| s.agent_item() && s.id == session)
                    .context(CHANGED)?;
                GroupChange::Place {
                    session,
                    group: (AgentGroups::home(row) != group).then_some(group),
                }
            }
            SharedGroupChange::Start {
                profile, provider, ..
            } => {
                let folder = self.projects.get(&member).context(UNAVAILABLE)?.to_owned();
                return Ok(Decision::Launch {
                    provider,
                    profile,
                    folder,
                });
            }
        };
        Ok(Decision::Edit(edit))
    }
}

pub(crate) fn authorize(
    access: &mut Access,
    peer: &Peer<'_>,
    folder: &crate::reach_setup::SharedFolder,
    groups: &AgentGroups,
    rows: &[Session],
    revision: &str,
    change: SharedGroupChange,
) -> Result<Decision> {
    let sections = visible(groups, rows, folder);
    authority(access, peer, folder, groups, rows, &sections)?
        .context(UNAVAILABLE)?
        .decide(revision, change, rows)
}

#[cfg(test)]
mod tests;
