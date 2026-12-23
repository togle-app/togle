//! Display a shared group only in the device report that supplied it. The
//! host checks both permission generations and report membership on dispatch.
use togle_session::{
    DeviceAgentRequest, GroupAccess, SharedAgentGroup, SharedGroupChange, SharedGroupKind,
    SharedSession,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub device: String,
    pub host: String,
    pub group: SharedAgentGroup,
    pub revision: String,
    pub edit: bool,
    pub start: bool,
}

impl Target {
    pub fn collect(
        device: &str,
        host: &str,
        rows: &[SharedSession],
        access: &GroupAccess,
    ) -> Vec<Self> {
        let mut result: Vec<_> = rows
            .iter()
            .filter_map(|row| {
                let group = row.group.as_ref()?;
                (row.key == group.member.to_string())
                    .then(|| Self::from_report(device, host, group, access))
            })
            .collect();
        result.sort_by_cached_key(|item| (item.group.name.to_lowercase(), item.group.member));
        result
    }

    pub fn label(&self, targets: &[Self]) -> String {
        let name = &self.group.name;
        if targets
            .iter()
            .any(|other| other.group.member != self.group.member && other.group.name == *name)
        {
            format!("{name} · #{}", self.group.member)
        } else {
            name.clone()
        }
    }

    pub fn from_report(
        device: &str,
        host: &str,
        group: &SharedAgentGroup,
        access: &GroupAccess,
    ) -> Self {
        Self {
            device: device.to_owned(),
            host: host.to_owned(),
            group: group.clone(),
            revision: access.revision.clone(),
            edit: access.editable.contains(&group.member),
            start: group.kind == SharedGroupKind::Project
                && access.projects.contains(&group.member),
        }
    }

    pub fn request(&self, change: SharedGroupChange) -> DeviceAgentRequest {
        DeviceAgentRequest::Organize {
            revision: self.revision.clone(),
            change,
        }
    }
}

pub(crate) enum Intent {
    Launch(Target),
    Rename(Target),
    Remove(Target),
    Move(Target, u64),
}
