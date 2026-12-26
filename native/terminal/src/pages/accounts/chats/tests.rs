//! The rules of the direct chats and of the coordinators' contexts, on made-up
//! accounts.
use super::*;
use crate::pages::{
    accounts::{
        reply::{Answer, Event, Message, Results, reply},
        scope::{
            Access, Reader, Source, Sources, Standing, context, coverage, current, recipients,
        },
    },
    route::Issue,
};
use togle_session::{Provider, Service};

const NOW: i64 = 1_000_000;

fn pc() -> Reader {
    Reader {
        host: String::new(),
        host_name: "Studio PC".into(),
        provider: Some(Provider::Codex),
        profile: "codex".into(),
        label: "Codex".into(),
        folder: "made-up".into(),
    }
}

fn vps() -> Reader {
    Reader {
        host: "vps".into(),
        host_name: "Remote PC".into(),
        provider: Some(Provider::Claude),
        profile: "claude".into(),
        label: "Claude".into(),
        folder: "made-up".into(),
    }
}

fn source(account: &str, service: Service, reader: Reader) -> Source {
    Source {
        account: account.into(),
        service,
        version: format!("{account}/{}/1", service.label()),
        reader,
        access: Access::Full,
        online: true,
        issue: None,
        stale: false,
    }
}

/// Work with email, Slack, Jira and a calendar, and Personal with email and a
/// calendar, as this computer has them.
fn home() -> Sources {
    let mut sources = Vec::new();
    for service in [Service::Email, Service::Slack, Service::Jira] {
        sources.push(source("Work", service, pc()));
    }
    sources.push(source("Work", Service::Calendar, pc()));
    sources.push(source("Personal", Service::Email, pc()));
    sources.push(source("Personal", Service::Calendar, pc()));
    Sources {
        sources,
        grant: String::new(),
        temporary: false,
    }
}

fn set(sources: &mut Sources, account: &str, service: Service, change: impl Fn(&mut Source)) {
    let found = sources
        .sources
        .iter_mut()
        .find(|one| one.account == account && one.service == service)
        .unwrap();
    change(found);
}

/// Another agent reads this source now.
fn bind(sources: &mut Sources, account: &str, service: Service, reader: Reader) {
    set(sources, account, service, |one| {
        one.reader = reader.clone();
        one.version.push_str(".next");
    });
}

fn message(id: &str, account: &str, service: Service, sender: &str) -> Message {
    Message {
        id: id.into(),
        account: account.into(),
        service: Some(service),
        sender: Some(sender.into()),
        title: id.into(),
        asks: true,
        ..Message::default()
    }
}

fn event(id: &str, account: &str, at: u32) -> Event {
    Event {
        id: id.into(),
        account: account.into(),
        day: 0,
        at,
        minutes: 30,
        title: id.into(),
    }
}

fn results() -> Results {
    Results {
        messages: vec![
            message("ship", "Work", Service::Email, "Maya Chen"),
            message("launch", "Work", Service::Email, "Leo Park"),
            message("csv", "Work", Service::Email, "Mina Patel"),
            message("chat-launch", "Work", Service::Slack, "Maya Chen"),
            message("bug-218", "Work", Service::Jira, "Leo Park"),
            message("invoice", "Personal", Service::Email, "Avery Lin"),
        ],
        events: vec![
            event("standup", "Work", 9 * 60 + 30),
            event("design", "Work", 11 * 60),
            event("lunch", "Personal", 12 * 60 + 30),
            event("sync", "Work", 15 * 60),
        ],
        partial: Vec::new(),
        today: "2026-09-15".parse().unwrap(),
        now: 9 * 60 + 15,
    }
}

const ACCOUNTS: [&str; 2] = ["Work", "Personal"];

fn kinds(sources: &Sources, area: Area) -> Vec<(String, Vec<Service>)> {
    let found = recipients(sources, area).into_iter();
    found
        .map(|one| {
            let services = one.services();
            (one.account, services)
        })
        .collect()
}

fn find(sources: &Sources, area: Area, account: &str) -> Recipient {
    recipients(sources, area)
        .into_iter()
        .find(|one| one.account == account)
        .unwrap()
}

fn ids(answer: Answer) -> Vec<String> {
    match answer {
        Answer::Messages { items, .. } => items.into_iter().map(|item| item.id).collect(),
        Answer::Events { items, .. } => items.into_iter().map(|item| item.id).collect(),
        other => panic!("not a list: {other:?}"),
    }
}

#[test]
fn opening_an_account_agent_is_quiet_and_each_has_its_own_chat() {
    let home = home();
    let inbox = kinds(&home, Area::Inbox);
    let all = vec![Service::Email, Service::Slack, Service::Jira];
    assert_eq!(
        inbox,
        [
            ("Work".to_owned(), all),
            ("Personal".to_owned(), vec![Service::Email])
        ]
    );
    let calendar = kinds(&home, Area::Calendar);
    assert_eq!(calendar.len(), 2);
    let mut chats = Chats::default();
    // Looking at the agents writes nothing.
    assert!(chats.chats.is_empty());
    let work = find(&home, Area::Inbox, "Work");
    let personal = find(&home, Area::Inbox, "Personal");
    let agenda = find(&home, Area::Calendar, "Work");
    assert_ne!(work.chat_key(), personal.chat_key());
    assert_ne!(work.chat_key(), agenda.chat_key());
    assert_ne!(personal.chat_key(), agenda.chat_key());
    let question = |chats: &mut Chats, id| {
        chats.post(
            &home,
            Area::Inbox,
            &work.ticket,
            id,
            "What needs a reply?",
            NOW,
        )
    };
    assert!(question(&mut chats, "one"));
    assert!(!question(&mut chats, "one"));
    assert_eq!(chats.chats.len(), 1);
    assert_eq!(chats.turns(&personal, NOW), []);
    assert_eq!(chats.turns(&agenda, NOW), []);
}

#[test]
fn a_direct_question_reaches_only_its_own_account_also_after_a_split() {
    let mut home = home();
    let before = find(&home, Area::Inbox, "Work");
    let mut chats = Chats::default();
    assert!(chats.post(&home, Area::Inbox, &before.ticket, "a", "Hello", NOW));
    bind(&mut home, "Work", Service::Email, vps());
    assert!(
        recipients(&home, Area::Inbox)
            .iter()
            .all(|one| one.ticket != before.ticket)
    );
    assert!(!chats.post(&home, Area::Inbox, &before.ticket, "b", "Late", NOW));
    let split = recipients(&home, Area::Inbox);
    let work: Vec<_> = split.iter().filter(|one| one.account == "Work").collect();
    assert_eq!(work.len(), 2);
    assert!(work.iter().all(|one| one.split));
    assert!(work.iter().all(|one| chats.turns(one, NOW).is_empty()));
    let results = results();
    let email = work
        .iter()
        .find(|one| one.services() == [Service::Email])
        .unwrap();
    let others = work
        .iter()
        .find(|one| one.services() == [Service::Slack, Service::Jira])
        .unwrap();
    let ask = |who, text| reply(Some(who), &results, &ACCOUNTS, text);
    assert_eq!(
        ids(ask(email, "Show all messages")),
        ["ship", "launch", "csv"]
    );
    assert_eq!(ask(others, "Draft an email"), Answer::Scope);
    for text in [
        "Read my personal email",
        "Summarize both accounts",
        "What is on my calendar?",
        "/updates",
    ] {
        assert_eq!(ask(others, text), Answer::Scope, "{text}");
    }
    assert_eq!(
        ask(others, "Pause Slack checks"),
        Answer::Controls(vec![Service::Slack])
    );
}

/// The same accounts as a paired phone has them.
fn phone(grant: &str) -> Sources {
    let mut sources = home();
    sources.grant = grant.into();
    sources
}

#[test]
fn a_right_and_the_identity_of_a_profile_are_checked_before_reading_or_sending() {
    let mut chats = Chats::default();
    let full = phone("1");
    let work = find(&full, Area::Inbox, "Work");
    assert!(chats.post(&full, Area::Inbox, &work.ticket, "a", "Hello", NOW));
    assert_eq!(chats.turns(&work, NOW).len(), 1);

    let mut summaries = phone("2");
    for source in &mut summaries.sources {
        source.access = Access::Summary;
    }
    let inbox = recipients(&summaries, Area::Inbox);
    assert!(inbox.is_empty());
    assert!(!chats.post(&summaries, Area::Inbox, &work.ticket, "b", "Late", NOW));

    // Granted again, it is not what the earlier question was written for.
    let again = phone("3");
    assert!(!chats.post(&again, Area::Inbox, &work.ticket, "c", "Late", NOW));
    let fresh = find(&again, Area::Inbox, "Work");
    assert!(chats.post(&again, Area::Inbox, &fresh.ticket, "d", "Now", NOW));

    // Another account behind the same tool ends the chat.
    let mut changed = phone("3");
    for service in [Service::Email, Service::Slack, Service::Jira] {
        set(&mut changed, "Work", service, |one| {
            one.issue = Some(Issue::Identity);
        });
    }
    let held = find(&changed, Area::Inbox, "Work");
    assert!(!held.ready());
    assert_eq!(chats.turns(&held, NOW), []);
    assert!(!chats.post(&changed, Area::Inbox, &fresh.ticket, "e", "Late", NOW));
    assert!(!chats.post(&changed, Area::Inbox, &held.ticket, "f", "Late", NOW));
    let answer = reply(Some(&held), &results(), &ACCOUNTS, "What needs a reply?");
    assert_eq!(answer, Answer::Unavailable);
}

#[test]
fn an_account_that_is_away_is_not_replaced_and_shows_nothing_of_another() {
    let mut home = home();
    bind(&mut home, "Work", Service::Calendar, vps());
    set(&mut home, "Work", Service::Calendar, |one| {
        one.online = false
    });
    let work = find(&home, Area::Calendar, "Work");
    assert!(!work.ready());
    assert_eq!(work.standing(), Standing::Offline);
    let mut chats = Chats::default();
    assert!(!chats.post(&home, Area::Calendar, &work.ticket, "a", "Plan my day", NOW));
    let personal = find(&home, Area::Calendar, "Personal");
    let results = results();
    let ask = |who: &Recipient, text| reply(Some(who), &results, &ACCOUNTS, text);
    assert_eq!(ids(ask(&personal, "Show my calendar")), ["lunch"]);
    assert!(matches!(
        ask(&personal, "Find 30 free minutes"),
        Answer::Free { .. }
    ));
    set(&mut home, "Personal", Service::Calendar, |one| {
        one.stale = true
    });
    let old = find(&home, Area::Calendar, "Personal");
    assert_eq!(
        ask(&old, "Find 30 free minutes"),
        Answer::Stale(vec![Service::Calendar])
    );
    set(&mut home, "Work", Service::Calendar, |one| {
        one.online = true
    });
    let back = find(&home, Area::Calendar, "Work");
    assert!(chats.post(&home, Area::Calendar, &back.ticket, "b", "Plan my day", NOW));
    assert_eq!(
        ids(ask(&back, "Plan my day")),
        ["standup", "design", "sync"]
    );
}

#[test]
fn a_temporary_chat_keeps_six_turns_and_stays_apart_from_saved_ones() {
    let mut chats = Chats::default();
    let desk = home();
    let own = find(&desk, Area::Inbox, "Work");
    assert!(chats.post(&desk, Area::Inbox, &own.ticket, "desk", "Desk", NOW));
    let mut without = phone("1");
    without.temporary = true;
    let phone = find(&without, Area::Inbox, "Work");
    assert!(phone.temporary);
    assert_eq!(chats.turns(&phone, NOW), []);
    for turn in 0..7 {
        let id = turn.to_string();
        assert!(chats.post(&without, Area::Inbox, &phone.ticket, &id, "Hello", NOW));
    }
    let kept: Vec<_> = chats
        .turns(&phone, NOW)
        .iter()
        .map(|turn| &turn.id)
        .collect();
    assert_eq!(kept, ["1", "2", "3", "4", "5", "6"]);
    assert_eq!(chats.turns(&own, NOW).len(), 1);
    assert_eq!(chats.turns(&phone, NOW + TEMPORARY), []);
    chats.sweep(&without, NOW + TEMPORARY);
    assert_eq!(chats.chats.len(), 1);
    assert!(chats.post(&without, Area::Inbox, &phone.ticket, "7", "Hello", NOW));
    // Sharing history again ends the temporary chat.
    let shared = self::phone("2");
    chats.sweep(&shared, NOW);
    assert_eq!(chats.chats.len(), 1);
    assert!(!chats.post(&shared, Area::Inbox, &phone.ticket, "8", "Late", NOW));
}

#[test]
fn direct_chat_respects_handled_snoozed_and_read_messages() {
    let home = home();
    let work = find(&home, Area::Inbox, "Work");
    let mut results = results();
    let ask = |results: &Results, text| ids(reply(Some(&work), results, &ACCOUNTS, text));
    let before = ask(&results, "Show unread messages");
    let hidden = ["ship", "launch", "csv"];
    assert!(hidden.iter().all(|id| before.iter().any(|one| one == id)));
    for one in &mut results.messages {
        match one.id.as_str() {
            "ship" => one.handled = true,
            "launch" => one.snoozed = true,
            "csv" => one.seen = true,
            _ => {}
        }
    }
    let now = ask(&results, "Show unread messages");
    assert_eq!(now, ["chat-launch", "bug-218"]);
    let all = ask(&results, "Show all messages");
    assert!(hidden.iter().all(|id| all.iter().any(|one| one == id)));
    assert_eq!(
        ask(&results, "What needs a reply?"),
        ["csv", "chat-launch", "bug-218"]
    );
    for one in &mut results.messages {
        one.snoozed = false;
    }
    assert!(ask(&results, "Show unread messages").contains(&"launch".to_owned()));
}

#[test]
fn a_person_narrows_an_answer_only_among_the_account_s_own_messages() {
    let home = home();
    let work = find(&home, Area::Inbox, "Work");
    let results = results();
    let answer = reply(Some(&work), &results, &ACCOUNTS, "Draft a reply to Maya");
    let Answer::Messages {
        items,
        draft,
        description,
        ..
    } = answer
    else {
        panic!("not messages");
    };
    assert!(draft);
    assert_eq!(description, "Work · Maya Chen");
    assert_eq!(items.len(), 2);
    assert!(
        items
            .iter()
            .all(|item| item.sender.as_deref() == Some("Maya Chen"))
    );
}

fn shape(context: &crate::pages::accounts::scope::Context) -> Vec<(&str, Vec<Service>)> {
    let agents = context.agents.iter();
    agents
        .map(|one| {
            let services = one.inputs.iter().map(|input| input.service);
            (one.account.as_str(), services.collect())
        })
        .collect()
}

#[test]
fn inbox_and_calendar_each_have_one_participant_for_each_account() {
    let home = home();
    let inbox = context(&home, Area::Inbox, None, None).unwrap();
    let calendar = context(&home, Area::Calendar, None, None).unwrap();
    assert_eq!(
        shape(&inbox),
        [
            ("Work", vec![Service::Email, Service::Slack, Service::Jira]),
            ("Personal", vec![Service::Email])
        ]
    );
    assert_eq!(
        shape(&calendar),
        [
            ("Work", vec![Service::Calendar]),
            ("Personal", vec![Service::Calendar])
        ]
    );
    assert_ne!(inbox.key, calendar.key);
    assert!(context(&home, Area::Calendar, Some("Work"), Some(Service::Email)).is_none());
    assert!(context(&home, Area::Inbox, Some("Nobody"), None).is_none());
    assert!(
        inbox
            .participants(Some("Personal"), Some(Service::Jira))
            .is_empty()
    );
    let slack = coverage(&inbox, Some("Work"), Some(Service::Slack));
    assert!(slack.notices.is_empty());
    assert!(slack.allows("Work", Service::Slack));
    assert!(!slack.allows("Work", Service::Email));
    assert!(!slack.allows("Personal", Service::Email));
}

#[test]
fn a_replaced_account_a_revoked_right_and_summaries_never_reach_an_older_context() {
    let full = home();
    let inbox = context(&full, Area::Inbox, None, None).unwrap();
    let calendar = context(&full, Area::Calendar, None, None).unwrap();
    let mut summaries = phone("2");
    for source in &mut summaries.sources {
        if source.service != Service::Calendar {
            source.access = Access::Summary;
        }
    }
    let summary = context(&summaries, Area::Inbox, None, None).unwrap();
    assert!(
        summary
            .agents
            .iter()
            .all(|one| one.inputs.iter().all(|input| input.summary_only))
    );
    assert_ne!(summary.key, inbox.key);
    assert!(!current(&summaries, &inbox));
    let mut none = summaries.clone();
    for source in &mut none.sources {
        if source.service != Service::Calendar {
            source.access = Access::Denied;
        }
    }
    let empty = context(&none, Area::Inbox, None, None).unwrap();
    assert!(empty.agents.is_empty());
    let mut split = home();
    bind(&mut split, "Work", Service::Email, vps());
    assert!(!current(&split, &inbox));
    assert!(current(&split, &calendar));
}

#[test]
fn a_missing_account_or_a_failed_check_gives_partial_results() {
    let mut home = home();
    set(&mut home, "Work", Service::Calendar, |one| {
        one.issue = Some(Issue::Expired);
    });
    let calendar = context(&home, Area::Calendar, None, None).unwrap();
    let report = coverage(&calendar, None, None);
    assert_eq!(report.notices.len(), 1);
    assert_eq!(report.notices[0].account, "Work");
    assert!(!report.notices[0].stale);
    assert!(!report.allows("Work", Service::Calendar));
    assert!(report.allows("Personal", Service::Calendar));
    set(&mut home, "Work", Service::Email, |one| one.stale = true);
    let inbox = context(&home, Area::Inbox, None, None).unwrap();
    let report = coverage(&inbox, None, None);
    assert_eq!(report.notices.len(), 1);
    assert_eq!(report.notices[0].service, Service::Email);
    assert!(report.notices[0].stale);
    // What was read before the failure is still shown.
    assert!(report.allows("Work", Service::Email));
}
