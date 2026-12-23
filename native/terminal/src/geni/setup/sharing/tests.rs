use super::*;
#[test]
fn reading_never_enables_controls_and_removing_it_clears_its_dependents() {
    let mut allow = Rights::new();
    toggle(&mut allow, Right::ScheduleCreation, true);
    assert!(allow.is_empty());
    toggle(&mut allow, Right::Inbox, true);
    assert_eq!(allow, Rights::from([Right::Inbox]));
    for r in Right::ALL {
        toggle(&mut allow, r, true);
    }
    toggle(&mut allow, Right::Tasks, false);
    assert!(!allow.contains(&Right::ScheduleControl) && !allow.contains(&Right::ScheduleCreation));
    assert!(allow.contains(&Right::CalendarAgents));
    toggle(&mut allow, Right::Inbox, false);
    assert_eq!(
        allow,
        Rights::from([Right::Calendar, Right::CalendarAgents])
    );
}
#[test]
fn a_different_pairing_or_unexpected_receipt_cannot_complete_a_save() {
    let recipient = Recipient {
        device: "phone".into(),
        name: "My phone".into(),
        phone: true,
        binding: "one".into(),
    };
    let host: PairedHost = serde_json::from_value(serde_json::json!({
        "name":"Cloud","device":"server","server":true,"project_task_scope":"pairing"
    }))
    .unwrap();
    let link = Link::new(&host, &recipient).unwrap();
    let mut status = DeviceSetup {
        hosts: vec![host],
        server_recipients: vec![recipient],
        ..Default::default()
    };
    assert!(link.current(&status));
    status.hosts[0].project_task_scope = Some("changed".into());
    assert!(!link.current(&status));
    status.hosts[0].project_task_scope = Some("pairing".into());
    status.server_recipients[0].binding = "new membership".into();
    assert!(!link.current(&status));
    let request = serde_json::to_string(&link.request(None)).unwrap();
    assert!(!request.contains("phone"));
    let review = Review {
        review: "a".repeat(32),
        project: "Shared project".into(),
        automation: true,
        allow: Rights::new(),
    };
    let mut sharing = Sharing::default();
    sharing.receive(Some(review.clone()));
    assert!(!sharing.saved && !sharing.edited());
    sharing.choices.insert(Right::Inbox);
    sharing.saving = true;
    assert!(sharing.edited());
    sharing.receive(Some(Review {
        review: "b".repeat(32),
        ..review.clone()
    }));
    assert!(!sharing.saved && sharing.review.is_none());
    sharing.receive(Some(review.clone()));
    sharing.choices.insert(Right::Inbox);
    sharing.saving = true;
    sharing.receive(Some(Review {
        review: "c".repeat(32),
        allow: sharing.choices.clone(),
        ..review
    }));
    assert!(sharing.saved && !sharing.edited());
}
