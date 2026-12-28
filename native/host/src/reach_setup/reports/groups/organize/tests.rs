use super::*;
use serde_json::json;
use togle_session::AgentGroup;

fn row(id: u64, folder: &Path) -> Session {
    serde_json::from_value(json!({"id":id,"pid":id+41,"folder":folder,
        "cli":{"id":"sample","provider":"claude","name":"Studio"}}))
    .unwrap()
}

fn snapshot(groups: &AgentGroups, rows: &[Session], shared: &Path) -> Authority {
    let sections = visible(
        groups,
        rows,
        &crate::reach_setup::SharedFolder::test(shared),
    );
    Authority::build(
        groups,
        rows,
        &sections,
        &crate::reach_setup::SharedFolder::test(shared),
        "a".repeat(64),
    )
}

#[test]
fn edits_are_scoped_to_visible_members_and_a_session_moved_to_a_project_is_not_a_launch_path()
-> Result<()> {
    let root = tempfile::tempdir()?;
    let shared = root.path().canonicalize()?;
    let target = shared.join("project");
    let other = shared.join("other");
    std::fs::create_dir(&target)?;
    std::fs::create_dir(&other)?;
    let rows = [row(9, &other), row(1, &other), row(2, &target)];
    let desired = AgentGroups::home(&rows[2]);
    let mut groups = AgentGroups::default();
    groups.placed.insert(1, desired.clone());
    let report = snapshot(&groups, &rows, &shared);
    assert_eq!(report.access.projects, vec![1, 9]);
    let offer = serde_json::to_string(&report.access)?;
    assert!(!offer.contains("other") && !offer.contains("Studio"));
    let revision = report.access.revision.clone();
    let launch = SharedGroupChange::Start {
        member: 1,
        profile: "sample".into(),
        provider: Provider::Claude,
    };
    let Decision::Launch { folder, .. } = report.decide(&revision, launch.clone(), &rows)? else {
        panic!("launch was not available")
    };
    assert_eq!(folder, target);
    let reply = |c| snapshot(&groups, &rows, &shared).decide(&revision, c, &rows);
    assert!(
        matches!(reply(SharedGroupChange::Place{session:9,member:1})?,Decision::Edit(GroupChange::Place{session:9,group:Some(key)}) if key==desired)
    );
    assert!(
        snapshot(&groups, &rows, &shared)
            .decide("stale", launch, &rows)
            .is_err()
    );
    assert!(reply(SharedGroupChange::Remove { member: 1 }).is_err());
    assert!(
        reply(SharedGroupChange::Place {
            session: 99,
            member: 1
        })
        .is_err()
    );
    assert!(
        reply(SharedGroupChange::Place {
            session: 9,
            member: 2
        })
        .is_err()
    );
    assert!(
        reply(SharedGroupChange::Rename {
            member: 1,
            name: "password=private-fixture".into()
        })
        .is_err()
    );
    assert!(
        reply(SharedGroupChange::Rename {
            member: 1,
            name: "/private/path".into()
        })
        .is_err()
    );
    Ok(())
}

#[test]
fn shared_aliases_cannot_be_renamed_or_removed_while_a_member_is_unreported() -> Result<()> {
    let root = tempfile::tempdir()?;
    let shared = root.path().canonicalize()?;
    let rows = [row(3, &shared), row(4, &shared)];
    let mut groups = AgentGroups::default();
    let key = "made:17".to_owned();
    groups.made.push(AgentGroup {
        key: key.clone(),
        name: "Review".into(),
    });
    groups.placed.insert(3, key.clone());
    groups.placed.insert(8, key);
    let report = snapshot(&groups, &rows, &shared);
    let revision = report.access.revision.clone();
    assert!(!report.access.editable.contains(&3));
    assert!(
        report
            .decide(&revision, SharedGroupChange::Remove { member: 3 }, &rows)
            .is_err()
    );
    assert!(
        snapshot(&groups, &rows, &shared)
            .decide(
                &revision,
                SharedGroupChange::Rename {
                    member: 3,
                    name: "Changed".into()
                },
                &rows
            )
            .is_err()
    );
    groups.placed.remove(&8);
    let ok = snapshot(&groups, &rows, &shared);
    assert!(ok.access.editable.contains(&3));
    assert!(!ok.access.projects.contains(&3));
    assert!(
        matches!(ok.decide(&revision,SharedGroupChange::Remove{member:3},&rows)?,Decision::Edit(GroupChange::Remove{group}) if group=="made:17")
    );
    Ok(())
}
