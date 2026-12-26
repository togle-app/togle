//! The groups that the list of agents shows.
//! Moving a session changes neither its working directory nor its identity.
pub(crate) mod list;
pub(crate) mod paired;
pub(crate) mod places;
use std::path::Path;
use togle_session::AgentGroups;

pub(crate) fn name(groups: &AgentGroups, key: &str, folder: Option<&Path>) -> String {
    groups
        .name(key)
        .map(str::to_owned)
        .unwrap_or_else(|| match folder {
            Some(path) => path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
            None if key == "scheduled" => "Scheduled".into(),
            None => "Everyday".into(),
        })
}

/// Shared group references only coordinate labels and fold state. Selection
/// always uses the paired computer and the session key.
pub(crate) fn shared(row: &togle_session::SharedSession) -> (String, &str) {
    if let Some(group) = &row.group {
        let key = if group.kind == togle_session::SharedGroupKind::Everyday {
            "everyday".into()
        } else {
            format!("group:{}", group.member)
        };
        return (key, &group.name);
    }
    if row.folder.is_empty() {
        ("everyday".into(), "Everyday")
    } else {
        (format!("folder:{}", row.folder), &row.folder)
    }
}
