use super::super::storage;
use super::*;
use chrono::TimeZone;

fn task() -> Task {
    Task {
        id: 7,
        version: 1,
        title: "Review the copy".into(),
        notes: "Title\r\nFirst paragraph".into(),
        done: false,
        updated_at: None,
        sessions: Vec::new(),
        links_version: None,
        account: Default::default(),
    }
}

#[test]
fn only_exact_open_tasks_remain_eligible() {
    let mut item = task();
    let approved = candidate(&item).unwrap();
    assert_eq!(approved.text, "Review the copy\n\nTitle\nFirst paragraph");
    assert!(matched(std::slice::from_ref(&item), &approved.at).is_some());
    item.notes.push('!');
    assert!(matched(std::slice::from_ref(&item), &approved.at).is_none());
    item.notes.pop();
    item.version += 1;
    assert!(matched(std::slice::from_ref(&item), &approved.at).is_none());
    item.version -= 1;
    item.links_version = Some(2);
    assert!(matched(std::slice::from_ref(&item), &approved.at).is_none());
    item.sessions.push(1);
    assert!(candidate(&item).is_none());
    item.sessions.clear();
    item.done = true;
    assert!(candidate(&item).is_none());
    for text in [
        "/resume",
        "  !command",
        "Read my emails",
        "Company mail",
        "sub\nCheck E-mail",
        "Inbox audit",
    ] {
        let mut row = task();
        row.title = text.into();
        assert!(candidate(&row).is_none(), "{text}");
    }
    let mut row = task();
    row.notes = "📁".repeat(500);
    assert!(candidate(&row).is_none());
}

#[test]
fn daily_checks_keep_local_time_across_both_dst_transitions() {
    let tz = chrono_tz::Europe::Berlin;
    for (month, day, tomorrow, hours) in [(3, 28, 29, 23), (10, 24, 25, 25)] {
        let at = tz
            .with_ymd_and_hms(2026, month, day, 9, 30, 0)
            .unwrap()
            .timestamp();
        let expected = tz
            .with_ymd_and_hms(2026, month, tomorrow, 9, 30, 0)
            .unwrap()
            .timestamp();
        assert_eq!(next(Frequency::Daily, at, tz), Some(expected));
        assert_eq!(expected - at, hours * 3600);
        assert_eq!(next(Frequency::Hourly, at, tz), Some(at + 3600));
        assert_eq!(next(Frequency::Off, at, tz), None);
    }
}

#[test]
fn an_interrupted_claim_cannot_restart_the_same_task_or_reuse_a_review() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let identity = Identity {
        name: "Geni".into(),
        at: "author".into(),
    };
    let open = || Store::open(dir.path(), "one".into(), "saved".into(), identity.clone());
    let mut store = open()?;
    let row = candidate(&task()).unwrap();
    store.schedule(Frequency::Hourly, 100);
    store.plan.queue = Some(Queue {
        context: store.context.clone(),
        author: identity.at.clone(),
        phone: None,
        folder: dir.path().to_owned(),
        batch: Batch {
            worker: "a".repeat(64),
            items: vec![row.at],
        },
        previous: Some(Previous {
            task: ItemRef {
                task: 4,
                stamp: "b".repeat(64),
            },
            session: 80,
            pid: 1,
        }),
    });
    store.save("Waiting", true)?;
    assert!(!storage::words(&store.record).contains("Review the copy"));
    let mut store = open()?;
    let revision = store.at(None)?;
    assert!(!store.due(3699) && store.due(3700));
    assert!(store.plan.queue.is_some());
    let claim = store.claim()?;
    drop(store);
    let reopened = open()?;
    assert_eq!(reopened.at(None)?, claim);
    assert_ne!(revision, claim);
    assert!(reopened.plan.queue.is_none());
    assert_ne!(
        Store::open(
            dir.path(),
            "one".into(),
            "reconnected".into(),
            identity.clone()
        )?
        .at(None)?,
        claim
    );
    let peer = Phone {
        device: "phone".into(),
        grant: "grant1".into(),
    };
    assert_ne!(reopened.at(Some(&peer))?, claim);
    let another = Phone {
        device: "phone".into(),
        grant: "grant2".into(),
    };
    assert_ne!(reopened.at(Some(&peer))?, reopened.at(Some(&another))?);
    assert!(
        Store::open(dir.path(), "other".into(), "saved".into(), identity.clone())?
            .plan
            .queue
            .is_none()
    );
    Ok(())
}
