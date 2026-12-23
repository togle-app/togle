use super::*;
use serde_json::json;
fn hosts() -> Vec<(String, String)> {
    vec![
        ("desk".into(), "Home".into()),
        ("server".into(), "Home".into()),
    ]
}
fn inbox(urgent: bool) -> Report {
    serde_json::from_value(json!({"page":"inbox","data":{
        "items":[{"title":"Same title","urgent":urgent,"next":"Open","source":"Mail",
                  "access":{"grant":"same","target":{"job":1,"version":1,"update":{"job":1,"version":1,"checked_at":289,"index":0}}}}],
        "agents":[{"source":"Mail","access":{"grant":"same","target":{"job":1,"version":1}}}]
    }})).unwrap()
}

#[test]
fn inbox_is_merged_by_priority_but_actions_and_counts_keep_their_host() {
    let mut group = Feed::default();
    let at = Instant::now();
    group.open(Page::Inbox, &hosts());
    assert_eq!(group.next(at, Some("server")), Some("server"));
    assert!(group.received("desk", Some(inbox(false)), true, at));
    assert!(group.received("server", Some(inbox(true)), false, at));
    assert!(!group.received("unknown", Some(inbox(true)), false, at));
    let view = group.inbox(at);
    assert_eq!(view.open(), 2);
    assert_eq!(group.newer_count("server", at, at), Some(1));
    assert_eq!(
        group.newer_count(
            "server",
            at + Duration::from_secs(1),
            at + Duration::from_secs(2)
        ),
        None
    );
    assert_eq!(view.items[0].host.id, "server");
    assert_eq!(view.items[1].host.id, "desk");
    assert_ne!(view.items[0].host.name, view.items[1].host.name);
    for row in &view.agents {
        assert_eq!(view.pending_for(row), 1);
    }
    group.failed("server", at);
    assert_eq!(group.inbox(at).items[0].host.id, "desk");
    assert_eq!(group.unavailable(at).count(), 1);
    group.received("desk", None, false, at);
    assert_eq!(group.inbox(at).open(), 0);
    assert_eq!(group.newer_count("desk", at, at), Some(0));
    assert!(!group.available(at));
    group.received("server", Some(inbox(true)), false, at);
    assert!(group.inbox(at + EXPIRE).items.is_empty());
    group.open(Page::Meetings, &hosts());
    assert!(!group.received("server", Some(inbox(true)), false, at));
    assert!(group.inbox(at).items.is_empty());
}

#[test]
fn handled_items_are_chronological_even_if_some_used_to_be_urgent() {
    let Report::Inbox(mut first) = inbox(true) else {
        unreachable!()
    };
    let Report::Inbox(mut second) = inbox(false) else {
        unreachable!()
    };
    first.items[0].handled = true;
    first.items[0].checked_at = Some(400);
    second.items[0].handled = true;
    second.items[0].access = None;
    second.items[0].checked_at = Some(300);
    second.agents.clear();
    first.agents[0].source = "Email · Project".into();
    let desk = Origin {
        id: "desk",
        name: "Desk",
        preparation: false,
    };
    let server = Origin {
        id: "vps",
        name: "Office",
        preparation: false,
    };
    let report = InboxList::collect([(desk, &first), (server, &second)]);
    assert_eq!(report.open(), 0);
    assert_eq!(report.items[0].timestamp(), Some(300));
    assert_eq!(report.items[1].timestamp(), Some(289));
    assert_eq!(
        report.agents[0].service(),
        Some(togle_session::Service::Email)
    );
}

#[test]
fn check_status_is_independent_of_empty_results_and_lasts_only_until_revocation() {
    let mut group = Feed::default();
    let at = Instant::now();
    for (page, kind, service) in [
        (Page::Meetings, "meetings", "calendar"),
        (Page::Inbox, "inbox", "email"),
    ] {
        group.open(page, &hosts());
        let report = || {
            serde_json::from_value::<Report>(json!({"page":kind,"data":{"items":[],
         "checks":[{"source":"Work","service":service,"checked_at":100,"enabled":false,"state":"failed","partial":false}]}})).unwrap()
        };
        let empty = |group: &Feed, now| match page {
            Page::Inbox => group.inbox(now).checks.is_empty(),
            Page::Meetings => Calendar::collect(group.calendars(now)).checks.is_empty(),
        };
        assert!(report().valid());
        assert!(group.received("desk", Some(report()), false, at));
        assert!(!empty(&group, at));
        assert!(empty(&group, at + EXPIRE));
        group.received("desk", None, false, at);
        assert!(empty(&group, at));
    }
}

#[test]
fn calendars_share_a_clock_but_never_a_preparation_or_filter_key() {
    let mut group = Feed::default();
    let at = Instant::now();
    group.open(Page::Meetings, &hosts());
    for (id, zone, start, permission) in [
        ("desk", "America/Chicago", 1800003600, false),
        ("server", "UTC", 1800000000, true),
    ] {
        let list =
            serde_json::from_value(json!({"page":"meetings","data":{"timezone":zone,"items":[
            {"title":"Review","source":"Project","when":"Original","calendar":1,"start":start,
            "prepare":{"meeting":1,"working":false}}]}}))
            .unwrap();
        assert!(group.received(id, Some(list), permission, at));
    }
    let view = Calendar::collect(group.calendars(at));
    assert_eq!(view.sources, 2);
    assert_eq!(view.timezone, "Local time");
    assert_eq!(view.items[0].host.id, "server");
    assert!(view.items[0].host.preparation);
    assert!(!view.items[1].host.preparation);
    assert_ne!(view.items[0].calendar(), view.items[1].calendar());
    for item in &view.items {
        assert_ne!(item.data.when, "Original");
        assert!(item.data.day.parse::<chrono::NaiveDate>().is_ok());
    }
    let before = view.items[1].data.clone();
    let selection = EventKey::for_event("desk", &before);
    group.received("server", None, false, at);
    let view = Calendar::collect(group.calendars(at));
    assert_eq!(view.items.len(), 1);
    assert_eq!(view.items[0].host.id, "desk");
    assert!(!view.items[0].host.preparation);
    assert_eq!(view.timezone, "Local time");
    let after = &selection.resolve(&view).unwrap().data;
    assert_eq!(after.when, before.when);
    assert_eq!(after.day, before.day);
    assert_eq!(after.time, before.time);
}

#[test]
fn a_lone_remote_calendar_keeps_local_midnight_and_legacy_labels_separate() {
    let mut group = Feed::default();
    let at = Instant::now();
    group.open(Page::Meetings, &hosts());
    let start = 1800057639i64;
    let local = chrono::DateTime::from_timestamp(start, 0)
        .unwrap()
        .with_timezone(&chrono::Local);
    let list = serde_json::from_value(json!({"page":"meetings","data":{
        "timezone":"UTC","today":"1970-01-01","items":[
        {"title":"Old report","source":"Work","when":"Friday 11:00 UTC","day":"1970-01-02","time":"11:00 AM"},
        {"title":"Review","source":"Work","when":"Remote time","day":"1970-01-02","time":"12:00 AM","start":start}
        ]}})).unwrap();
    assert!(group.received("server", Some(list), false, at));
    let view = Calendar::collect(group.calendars(at));
    assert_eq!(view.timezone, "Local time");
    assert_ne!(view.today, "1970-01-01");
    let new = &view.items[0].data;
    assert_eq!(new.day, local.date_naive().to_string());
    assert_eq!(new.time, local.format("%-I:%M %p").to_string());
    let old = &view.items[1].data;
    assert_eq!(old.when, "Friday 11:00 UTC");
    assert!(old.day.is_empty() && old.time.is_empty());
}
