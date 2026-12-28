//! Project labels are only a presentation detail of a desktop report.
//! A local project key often contains an absolute path. Never put it on
//! the wire or reveal groups through members outside the shared folder.
pub(crate) mod organize;
use super::{Session, redacted, shares};
use std::collections::BTreeMap;
use std::path::Path;
use togle_session::{AgentGroups, SharedAgentGroup, SharedGroupKind, project_folder};

pub(super) fn visible(
    groups: &AgentGroups,
    sessions: &[Session],
    shared: &crate::reach_setup::SharedFolder,
) -> BTreeMap<u64, SharedAgentGroup> {
    // Only accept a project placement when an existing authorized agent
    // actually belongs to that project. Never consult a placed path on disk.
    let homes: BTreeMap<_, _> = sessions
        .iter()
        .filter(|s| s.agent_item())
        .filter_map(|s| {
            let home = AgentGroups::home(s);
            let folder = project_folder(s.folder.to_str()?);
            let path = Path::new(folder);
            // in_scope already checked the session folder. Windows can
            // retain a drive path even though the grant has a verbatim
            // prefix. Only worktrees ascend to a different directory,
            // which must independently resolve inside the grant.
            if !home.starts_with("project:") || (path != s.folder && !shares(shared, path)) {
                return None;
            }
            Some((home, path.file_name()?.to_str()?))
        })
        .collect();
    let mut sections = BTreeMap::<String, (SharedAgentGroup, Vec<u64>)>::new();
    for row in sessions.iter().filter(|s| s.agent_item()) {
        let key = groups.group(row);
        let (kind, default) =
            if key.starts_with("made:") && groups.made.iter().any(|g| g.key == key) {
                (SharedGroupKind::Custom, "Your group")
            } else if key == "everyday" {
                (SharedGroupKind::Everyday, "Everyday")
            } else if let Some(name) = homes.get(&key) {
                (SharedGroupKind::Project, *name)
            } else {
                // An unavailable placement falls back to the existing row's
                // shared folder label. It must not disclose another project.
                continue;
            };
        let (group, members) = sections.entry(key.clone()).or_insert_with(|| {
            let display = groups.name(&key).unwrap_or(default);
            let mut group = SharedAgentGroup {
                member: row.id,
                kind,
                name: redacted(display, 120),
            };
            if !group.valid() || group.name != display {
                group.name = match kind {
                    SharedGroupKind::Custom => "Your group",
                    SharedGroupKind::Project => "Shared project",
                    SharedGroupKind::Everyday => "Everyday",
                }
                .into();
            }
            (group, Vec::new())
        });
        group.member = group.member.min(row.id);
        members.push(row.id);
    }
    let mut out = BTreeMap::new();
    for (group, members) in sections.into_values() {
        for id in members {
            out.insert(id, group.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use togle_session::AgentGroup;

    fn agent(id: u64, path: &str) -> Session {
        serde_json::from_value(json!({"id":id,"pid":42,"folder":path,
            "cli":{"provider":"claude","id":"a","name":"Test"}}))
        .unwrap()
    }

    #[test]
    fn only_present_groups_contribute_and_two_same_named_folders_stay_distinct() {
        let mut groups = AgentGroups::default();
        groups.made.push(AgentGroup {
            key: "made:2".into(),
            name: "Private department".into(),
        });
        let temp = tempfile::tempdir().unwrap();
        let share = temp.path().join("Shared area");
        let left = share.join("left/same");
        let right = share.join("right/same");
        let nested = left.join(".claude/worktrees/work");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(&right).unwrap();
        let rows = [
            agent(41, left.to_str().unwrap()),
            agent(42, right.to_str().unwrap()),
            agent(31, nested.to_str().unwrap()),
            agent(45, right.to_str().unwrap()),
        ];
        let foreign = AgentGroups::home(&agent(50, "/root/private/client"));
        groups.placed.insert(45, foreign.clone());
        groups.names.insert(foreign, "Hidden project".into());
        let canonical = share.canonicalize().unwrap();
        let root = canonical.as_path();
        assert!(
            rows.iter()
                .all(|s| super::super::in_scope(s, &crate::reach_setup::SharedFolder::test(root)))
        );
        let narrower = nested.canonicalize().unwrap();
        assert!(
            visible(
                &groups,
                &rows[2..3],
                &crate::reach_setup::SharedFolder::test(&narrower)
            )
            .is_empty()
        );
        let sections = visible(
            &groups,
            &rows,
            &crate::reach_setup::SharedFolder::test(root),
        );
        assert_eq!(sections[&41].member, 31);
        assert_eq!(sections[&41], sections[&31]);
        assert_ne!(sections[&41], sections[&42]);
        assert_eq!(sections[&42].name, "same");
        assert!(!sections.contains_key(&45));
        let text = serde_json::to_string(&sections).unwrap();
        assert!(!text.contains("root") && !text.contains("Hidden") && !text.contains("Private"));
        groups.placed.insert(41, "made:2".into());
        groups.made[0].name = "Review".into();
        assert_eq!(
            visible(
                &groups,
                &rows,
                &crate::reach_setup::SharedFolder::test(root)
            )[&41]
                .name,
            "Review"
        );
        for invalid in ["password=dummy", "C:\\Private\\Client", "/home/secret"] {
            groups.made[0].name = invalid.into();
            assert_eq!(
                visible(
                    &groups,
                    &rows,
                    &crate::reach_setup::SharedFolder::test(root)
                )[&41]
                    .name,
                "Your group"
            );
        }
    }
}
