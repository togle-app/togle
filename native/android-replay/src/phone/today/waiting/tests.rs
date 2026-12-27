use super::*;
use crate::phone::{DeviceTasks, projects::Services};
use serde_json::{Value, json};

const HOUR: u64 = 3_600_000;

fn devices() -> Vec<(String, String)> {
    [("pc", "Studio PC"), ("vps", "VEGA")]
        .map(|(id, name)| (id.to_owned(), name.to_owned()))
        .into()
}

fn agents(rows: Value) -> Agents {
    let devices = devices();
    let mut agents = Agents::default();
    agents.configure(&devices, &devices, true);
    agents.receive("pc", &report(rows));
    agents
}

fn report(rows: Value) -> DeviceTasks {
    serde_json::from_value(json!({ "tasks": rows })).unwrap()
}

fn session(key: &str, state: &str, at: u64) -> Value {
    json!({"key": key, "agent": "claude", "title": "Agent", "folder": "/web", "state": state,
        "canRead": true, "remoteTerminal": true, "mine": true, "updatedAt": at,
        "nativeProfileLabel": "Work"})
}

fn personal(items: Value) -> PersonalTasks {
    let mut tasks = PersonalTasks::new("dev".into(), "account".into());
    let store = json!({"accounts": [{"scope": ["dev", "account"], "next_id": 9, "items": items}]});
    tasks.load(Some(&store.to_string()));
    assert!(tasks.available());
    tasks
}

fn own(id: u64, title: &str, done: bool, session: Option<&str>) -> Value {
    let link = session.map(|key| json!({"host": "pc", "session": key}));
    json!({"id": id, "title": title, "done": done, "link": link})
}

fn clock(now: u64) -> Clock {
    Clock {
        now: i64::try_from(now / 1000).unwrap(),
        zone: "UTC".parse().unwrap(),
    }
}

#[test]
fn a_question_comes_before_a_result_and_the_latest_before_the_others() {
    let rows = json!([
        session("1", "ready", HOUR),
        session("2", "waiting", 2 * HOUR),
        session("3", "ready", 3 * HOUR),
        session("4", "working", 4 * HOUR),
    ]);
    let agents = agents(rows);
    let tasks_of_phone = personal(json!([
        own(1, "First", false, Some("1")),
        own(2, "Asks", false, Some("2")),
        own(3, "Latest", false, Some("3")),
        own(4, "Works", false, Some("4")),
        own(5, "Nobody works on it", false, None),
        // A finished task no longer waits for its agent.
        own(6, "Done", true, Some("2")),
    ]));
    let found = tasks(&Feeds::default(), Some(&tasks_of_phone), &agents);
    let mut memory = Memory::default();
    let (waiting, done) = memory.follow(found, &clock(5 * HOUR), HOUR);
    let titles: Vec<_> = waiting
        .iter()
        .map(|row| (row.title.as_str(), row.waits))
        .collect();
    assert_eq!(
        titles,
        [("Asks", true), ("Latest", false), ("First", false)]
    );
    assert_eq!(waiting[0].computer.as_deref(), Some("Studio PC"));
    assert_eq!(waiting[0].account.as_deref(), Some("Claude Code · Work"));
    assert_eq!(waiting[0].place.as_ref().unwrap().name(), "pc/2");
    assert_eq!(done, [(Review::Personal(6), "Done".to_owned())]);
}

#[test]
fn a_task_of_an_archived_session_needs_nobody() {
    let archived = |key, state| {
        let mut row = session(key, state, HOUR);
        row["nativeArchived"] = json!(true);
        row
    };
    let agents = agents(json!([
        archived("1", "ready"),
        archived("2", "waiting"),
        session("3", "ready", HOUR),
    ]));
    let own = personal(json!([
        own(1, "Put away", false, Some("1")),
        own(2, "Asked", false, Some("2")),
        own(3, "Result", false, Some("3")),
    ]));
    let found = tasks(&Feeds::default(), Some(&own), &agents);
    let (waiting, _) = Memory::default().follow(found, &clock(5 * HOUR), HOUR);
    let titles: Vec<_> = waiting.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(titles, ["Result"]);
}

#[test]
fn what_a_computer_asked_stays_while_it_is_away() {
    let mut agents = agents(json!([
        session("2", "waiting", HOUR),
        session("3", "working", HOUR)
    ]));
    let own = personal(json!([
        own(2, "Asks", false, Some("2")),
        own(3, "Works", false, Some("3"))
    ]));
    let mut memory = Memory::default();
    let mut follow = |agents: &Agents| {
        let found = tasks(&Feeds::default(), Some(&own), agents);
        memory.follow(found, &clock(5 * HOUR), HOUR).0
    };
    assert!(!follow(&agents)[0].offline);
    agents.unavailable("pc");
    let waiting = follow(&agents);
    assert_eq!(waiting.len(), 1);
    assert!(waiting[0].offline && waiting[0].waits && waiting[0].title == "Asks");
    // It answers again, and the question is gone.
    agents.receive("pc", &report(json!([session("2", "working", 2 * HOUR)])));
    assert!(follow(&agents).is_empty());
}

#[test]
fn only_what_ended_today_counts_as_done_today() {
    let agents = agents(json!([]));
    let mut memory = Memory::default();
    let mut follow = |done: bool, now: u64| {
        let own = personal(json!([
            own(1, "Write", done, None),
            own(2, "Older", true, None)
        ]));
        let found = tasks(&Feeds::default(), Some(&own), &agents);
        memory.follow(found, &clock(now), 24 * HOUR).1
    };
    // Nobody knows when a task ended that was done before.
    assert!(follow(false, 25 * HOUR).is_empty());
    assert_eq!(
        follow(true, 26 * HOUR),
        [(Review::Personal(1), "Write".to_owned())]
    );
    assert_eq!(follow(true, 40 * HOUR).len(), 1);
}

fn services(inbox: Value) -> Services {
    let mut services = Services::default();
    services.configure(&devices(), true);
    let report = serde_json::from_value(json!({"page": "inbox", "data": inbox})).unwrap();
    services.receive("pc", Page::Inbox, Some(report));
    services
}

#[test]
fn an_urgent_letter_is_there_and_a_source_that_is_gone_is_not() {
    let item = |title: &str, source: &str, urgent: bool, handled: bool| {
        json!({"title": title, "next": "Reply today", "urgent": urgent, "handled": handled,
            "source": source, "checkedAt": 5})
    };
    let mut services = services(json!({"items": [
        item("Quote", "Email · Work", true, false),
        item("Newsletter", "Email · Work", false, false),
        item("Answered", "Email · Work", true, true),
        item("No service", "Morning", true, false),
        item("Quote", "Email · Work", true, false),
        {"title": "Demo", "next": "Name a screen", "urgent": false, "due": "Friday", "sender": "Sofia Reed",
            "channel": "#launch", "source": "Slack · Work", "checkedAt": 4},
        {"title": "Later", "next": "Wait", "urgent": true, "snoozed": 99_999_999_999_i64,
            "source": "Email · Work", "checkedAt": 4},
    ], "agents": [], "checks": []}));
    let found = letters(services.feed(Page::Inbox), &clock(0));
    assert_eq!(found.len(), 3);
    let demo = &found[2];
    assert_eq!(
        [&demo.who, &demo.place, &demo.due].map(Option::as_deref),
        [Some("Sofia Reed"), Some("#launch"), Some("By Friday")]
    );
    assert_eq!(
        (found[0].title.as_str(), found[0].account.as_str()),
        ("Quote", "Work")
    );
    assert!(found[0].service == Service::Email && found[0].key.host == "pc");
    assert_ne!(found[0].name, found[1].name);
    // The computer took the permission back.
    services.follow("pc", &report(json!([])), Instant::now());
    assert!(letters(services.feed(Page::Inbox), &clock(0)).is_empty());
}

#[test]
fn an_account_that_cannot_be_read_says_why() {
    let mut agents = agents(json!([]));
    let check = |source: &str, state: &str, enabled: bool| {
        json!({"source": source, "service": "email", "enabled": enabled, "state": state,
            "checked_at": 12, "partial": false})
    };
    let mut services = services(json!({"items": [], "agents": [], "checks": [
        check("Email · Work", "failed", true),
        check("Email · Home", "finished", true),
        check("Email · Old", "failed", false),
    ]}));
    let now = Instant::now();
    let found = |services: &Services, agents: &Agents| problems(&devices(), services, agents, now);
    let failed = found(&services, &agents);
    assert_eq!(failed.len(), 1);
    assert!(failed[0].account == "Work" && !failed[0].offline);
    assert!(
        failed[0].text.starts_with("The last check failed."),
        "{}",
        failed[0].text
    );
    agents.unavailable("pc");
    services.lost("pc", now);
    let away = found(&services, &agents);
    let accounts: Vec<_> = away.iter().map(|row| row.account.as_str()).collect();
    assert_eq!(accounts, ["Home", "Work"]);
    assert!(
        away.iter()
            .all(|row| row.offline && row.host == "Studio PC")
    );
}

#[test]
fn a_meeting_stays_until_it_ends_and_shows_once() {
    let mut services = Services::default();
    services.configure(&devices(), true);
    let event = |title: &str, start: u64, minutes: u64| {
        json!({"title": title, "source": "Calendar · Work", "when": "", "start": start / 1000,
            "minutes": minutes, "day": "", "time": ""})
    };
    let items = json!([
        event("Over", 8 * HOUR, 30),
        event("Runs", 9 * HOUR, 90),
        event("Later", 15 * HOUR, 30),
        event("Tomorrow", 34 * HOUR, 30),
    ]);
    for host in ["pc", "vps"] {
        let data = json!({"items": items, "checks": []});
        let report = serde_json::from_value(json!({"page": "meetings", "data": data})).unwrap();
        services.receive(host, Page::Meetings, Some(report));
    }
    let found = coming(services.feed(Page::Meetings), &clock(10 * HOUR));
    let titles: Vec<_> = found
        .iter()
        .map(|(_, event)| event.title.as_str())
        .collect();
    assert_eq!(titles, ["Runs", "Later"]);
    assert_eq!(found[0].1.account, "Work");
}
