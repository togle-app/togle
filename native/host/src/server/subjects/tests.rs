use super::*;
use crate::geni::subjects::{parse, public_line, settle};
use serde_json::{Value, json};
use togle_session::{GroupChange, SortedTask, SubjectFold};

fn row(id: u64, title: &str) -> Session {
    serde_json::from_value(json!({
        "id":id, "pid":id+111, "folder":"/private/work/Checkout",
        "cli":{"id":"profile-1","provider":"claude","name":"Personal"},
        "label":title
    }))
    .unwrap()
}

fn fixture() -> (AgentGroups, Vec<Session>, String) {
    let sessions = vec![
        row(1, "Refunds"),
        row(2, "Discounts"),
        row(3, "Reset password"),
        row(4, "More refunds"),
    ];
    let group = AgentGroups::home(&sessions[0]);
    let mut groups = AgentGroups::default();
    groups.subjects.enabled = true;
    groups.subjects.connection = Some("original".into());
    (groups, sessions, group)
}

#[test]
fn only_sends_safe_named_masters_and_generic_ids_for_their_own_project() {
    let (mut groups, mut sessions, group) = fixture();
    sessions[3].label = Some(sessions[3].cli.as_ref().unwrap().label());
    let mut shell = row(5, "ordinary shell");
    shell.parent = Some(1);
    let mut job = row(6, "daily report");
    job.background_job = Some(1);
    let mut found = row(10, "Started in a terminal");
    found.outside = Some(togle_session::Outside::Saved);
    sessions.extend([
        shell,
        job,
        found,
        row(7, "archive"),
        row(8, "manual"),
        row(9, "Mail jane@work.net"),
    ]);
    groups.archived.insert(7);
    groups.placed.insert(8, group.clone());
    let items = request::projects(&groups, &sessions, |id| match id {
        1 => Some("Edit /private/path".into()),
        2 => Some("Fix sales tax. A call is saved at /private/details".into()),
        _ => None,
    });
    let rows = &items[&group];
    let input = request::select(rows).unwrap();
    assert_eq!(input.selected.len(), 2);
    assert_eq!(
        serde_json::from_str::<Value>(&input.prompt).unwrap(),
        json!({"place":"project Checkout","tasks":[{"id":"t1","name":"Refunds"},
           {"id":"t2","name":"Discounts","asked":"Fix sales tax."}]})
    );
    for text in [
        "api_key=123456789",
        "https://private",
        "C:\\secret",
        "bad\u{202e}label",
    ] {
        assert!(public_line(text, 40).is_none());
    }
}

#[test]
fn sorting_waits_for_stable_names_and_has_per_project_backoff() {
    let (groups, mut rows, group) = fixture();
    let mut state = Sorting::default();
    let start = Instant::now();
    let data = request::projects(&groups, &rows, |_| None);
    assert_eq!(state.next_group(&data, start), None);
    assert_eq!(
        state.next_group(&data, start + Duration::from_secs(19)),
        None
    );
    let before = request::select(&data[&group]).unwrap();
    rows[0].label = Some("Loyalty card".into());
    let data = request::projects(&groups, &rows, |_| None);
    assert!(unchanged(&data[&group], &before.selected).is_none());
    assert_eq!(state.next_group(&data, start + SETTLE), None);
    let ready = start + SETTLE * 2;
    assert_eq!(state.next_group(&data, ready), Some(group.clone()));
    state.failed(&group, ready);
    assert_eq!(
        state.next_group(&data, ready + Duration::from_secs(599)),
        None
    );
    assert_eq!(
        state.next_group(&data, ready + Duration::from_secs(600)),
        Some(group.clone())
    );
    state.failed(&group, ready);
    assert_eq!(
        state.next_group(&data, ready + Duration::from_secs(1199)),
        None
    );
}

#[test]
fn stable_subjects_accept_only_complete_labels_and_preserve_a_heading_on_a_tie() {
    let before = vec![
        Some("Billing".into()),
        Some("Billing".into()),
        Some("Design".into()),
        None,
    ];
    let choices = parse(
        r#"{"subjects":[{"id":"t2","subject":null},{"id":"t1","subject":"Cards"},
        {"id":"t4","subject":"bILLING"},{"id":"t3","subject":"layout"}]}"#,
        4,
    )
    .unwrap();
    assert_eq!(
        settle(&before, choices),
        vec![
            Some("Billing".into()),
            Some("Billing".into()),
            Some("layout".into()),
            Some("Billing".into())
        ]
    );
    for invalid in [
        r#"{"subjects":[{"id":"t1","subject":"Cards"},{"id":"t1","subject":"Cards"}]}"#,
        r#"{"subjects":[{"id":"t1","subject":"Cards"},{"id":"t4","subject":"Cards"}]}"#,
        r#"{"subjects":[{"id":"t1","subject":"Cards"},{"id":"t2","subject":{}}]}"#,
        r#"{"subjects":[{"id":"t1","subject":"Cards"}],"screen":"agents"}"#,
    ] {
        assert!(parse(invalid, 2).is_err());
    }
}

#[test]
fn manuals_and_earlier_folds_follow_a_rename_without_splitting_the_project() {
    let (mut groups, sessions, group) = fixture();
    for id in [1, 2, 3] {
        groups.subjects.sorted.insert(
            id,
            SortedTask {
                subject: Some("Billing".into()),
                revision: 0,
                joined: id,
            },
        );
    }
    groups.placed.insert(4, group.clone());
    groups.subjects.placed.insert(4, "Billing".into());
    for (name, earlier) in [("Billing", true), ("Finance", true), ("Finance", false)] {
        groups.subjects.folded.push(SubjectFold {
            group: group.clone(),
            subject: name.into(),
            earlier,
        });
    }
    let data = request::projects(&groups, &sessions, |_| None);
    let subset = data[&group].iter().collect::<Vec<_>>();
    assert_eq!(subset.len(), 2);
    apply::labels(
        &mut groups,
        &sessions,
        &group,
        &subset,
        vec![Some("Finance".into()); 2],
    )
    .unwrap();
    for session in &sessions {
        assert_eq!(groups.subject(session), Some("Finance"));
    }
    assert_eq!(groups.subjects.folded.len(), 2);
    assert!(groups.subjects.folded(&group, "finance", false));
    assert!(groups.subjects.folded(&group, "FINANCE", true));
}

#[test]
fn user_placement_takes_precedence_and_an_account_switch_never_forwards_cached_headings() {
    let root = tempfile::tempdir().unwrap();
    let mut state = super::super::groups::Groups::new(root.path());
    let (mut groups, rows, group) = fixture();
    for id in [1, 2] {
        groups.subjects.sorted.insert(
            id,
            SortedTask {
                subject: Some("Pricing".into()),
                revision: 1,
                joined: 1,
            },
        );
    }
    state.save(groups).unwrap();
    let fold = GroupChange::FoldSubject {
        group: group.clone(),
        subject: "Pricing".into(),
        earlier: false,
        folded: true,
    };
    let current = state.change(1, fold, &rows).unwrap();
    assert!(current.subjects.folded(&group, "Pricing", false));
    let place = GroupChange::PlaceInSubject {
        session: 4,
        group: group.clone(),
        subject: "Pricing".into(),
        earlier: false,
    };
    let current = state.change(2, place, &rows).unwrap();
    assert_eq!(current.subject(&rows[3]), Some("Pricing"));
    assert!(!current.subjects.folded(&group, "Pricing", false));
    let loose = GroupChange::Place {
        session: 1,
        group: Some(group.clone()),
    };
    let current = state.change(3, loose, &rows).unwrap();
    assert_eq!(current.subject(&rows[0]), None);
    let current = state
        .change(4, GroupChange::SortSubjects { context: None }, &rows)
        .unwrap();
    assert_eq!(current.subject(&rows[1]), None);
    assert_eq!(current.subject(&rows[3]), Some("Pricing"));
    assert_eq!(current.subjects.sorted.len(), 2);
    let current = state
        .change(
            5,
            GroupChange::SortSubjects {
                context: Some("new".into()),
            },
            &rows,
        )
        .unwrap();
    assert!(current.subjects.sorted.is_empty());
    assert_eq!(current.subject(&rows[3]), Some("Pricing"));
    let mut reopened = super::super::groups::Groups::new(root.path());
    assert_eq!(&current, reopened.read().unwrap());
}
