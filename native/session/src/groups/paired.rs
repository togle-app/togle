//! Remote group commands refer only to members in an authorized desktop
//! report. A display name or a client-supplied path is never a destination.
use super::SharedGroupKind;
use crate::{Provider, SharedSession};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupAccess {
    pub revision: String,
    pub editable: Vec<u64>,
    pub projects: Vec<u64>,
}

impl GroupAccess {
    pub fn valid(&self, rows: &[SharedSession]) -> bool {
        let check = |keys: &[u64], project: bool| {
            keys.len() <= 60
                && keys.windows(2).all(|pair| pair[0] < pair[1])
                && keys.iter().all(|&member| {
                    rows.iter().any(|row| {
                        row.key == member.to_string()
                            && row.group.as_ref().is_some_and(|group| {
                                group.member == member
                                    && (!project || group.kind == SharedGroupKind::Project)
                            })
                    })
                })
        };
        self.revision.len() == 64
            && self.revision.bytes().all(|c| c.is_ascii_hexdigit())
            && check(&self.editable, false)
            && check(&self.projects, true)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SharedGroupChange {
    Rename {
        member: u64,
        name: String,
    },
    Remove {
        member: u64,
    },
    Place {
        session: u64,
        member: u64,
    },
    Start {
        member: u64,
        provider: Provider,
        profile: String,
    },
}

impl SharedGroupChange {
    pub fn member(&self) -> u64 {
        match self {
            Self::Rename { member, .. }
            | Self::Remove { member }
            | Self::Place { member, .. }
            | Self::Start { member, .. } => *member,
        }
    }
}
