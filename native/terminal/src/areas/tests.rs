//! The coordinators and the accounts' agents against made-up accounts.
use super::{Areas, Check, Place, Want, World, answers};
use crate::pages::{
    accounts::{
        Area,
        coordinator::Part,
        panel::{PanelAction, Tab},
        reply::{Event, Message, Results},
        scope::{self, Access, Reader, Source, Sources},
    },
    recover::{BACKGROUND, Failure, Recovery, Retry, Step},
    route::Issue,
};
use chrono::NaiveDate;
use togle_session::Service;

fn source(account: &str, service: Service) -> Source {
    Source {
        account: account.to_owned(),
        service,
        reader: Reader {
            host_name: "Studio PC".to_owned(),
            profile: format!("codex:{account}"),
            ..Reader::default()
        },
        version: format!("{account}-{}", service.label()),
        access: Access::Full,
        online: true,
        issue: None,
        stale: false,
    }
}

fn message(id: &str, account: &str, service: Service, sender: &str) -> Message {
    Message {
        id: id.to_owned(),
        account: account.to_owned(),
        service: Some(service),
        sender: Some(sender.to_owned()),
        title: format!("About {id}"),
        asks: true,
        ..Message::default()
    }
}

fn event(id: &str, account: &str, at: u32) -> Event {
    Event {
        id: id.to_owned(),
        account: account.to_owned(),
        day: 0,
        at,
        minutes: 30,
        title: format!("Meeting {id}"),
    }
}

fn world() -> World {
    World {
        page: Some(Area::Inbox),
        sources: Sources {
            sources: vec![
                source("Work", Service::Email),
                source("Work", Service::Slack),
                source("Personal", Service::Email),
                source("Work", Service::Calendar),
                source("Personal", Service::Calendar),
            ],
            ..Sources::default()
        },
        results: Results {
            messages: vec![
                message("ship", "Work", Service::Email, "Maya Chen"),
                message("demo", "Work", Service::Slack, "Sofia Reed"),
                message("dinner", "Personal", Service::Email, "Avery Lin"),
            ],
            events: vec![
                event("standup", "Work", 570),
                event("lunch", "Personal", 750),
            ],
            today: NaiveDate::from_ymd_opt(2026, 9, 15).unwrap(),
            now: 555,
            ..Results::default()
        },
        ..World::default()
    }
}

fn said(areas: &Areas) -> Vec<String> {
    let area = areas.area().unwrap();
    let context = areas.context(area).unwrap();
    let (turns, _) = answers::turns(&areas.world, &context, areas.chats.talk(&context.key));
    let parts = turns.into_iter().filter_map(|turn| turn.answer).flatten();
    let words = parts.flat_map(|part| match part {
        Part::Coverage { line, warnings } => std::iter::once(line).chain(warnings).collect(),
        Part::Sources(rows) => rows
            .into_iter()
            .map(|(account, sources)| format!("{account}: {sources}"))
            .collect(),
        Part::Title(words) | Part::Words(words) => vec![words],
        Part::Row { title, detail, .. } => vec![format!("{title} | {detail}")],
        Part::Button { words, .. } => vec![words],
        Part::Recover(one) => vec![format!("{}: {}", one.name(), one.problem)],
    });
    words.filter(|words| !words.is_empty()).collect()
}

fn areas() -> Areas {
    Areas {
        world: world(),
        loaded: true,
        ..Areas::default()
    }
}

#[test]
fn the_coordinator_combines_accounts_and_keeps_to_the_filter() {
    let mut areas = areas();
    areas.ask("What needs a reply?".to_owned());
    let all = said(&areas);
    assert!(all.contains(&"Work + Personal · Connected sources".to_owned()));
    assert!(all.contains(&"3 messages need a reply.".to_owned()));
    areas.world.filter = (Some("Work".to_owned()), Some(Service::Slack));
    areas.ask("What needs a reply?".to_owned());
    let narrow = said(&areas);
    assert!(narrow.contains(&"One message needs a reply.".to_owned()));
    assert!(narrow.iter().any(|words| words.contains("demo")));
    assert!(!narrow.iter().any(|words| words.contains("ship")));
    areas.ask("What needs a reply in Personal?".to_owned());
    assert!(said(&areas).contains(&"That request is outside the selected filter.".to_owned()));
    // Removing the filter brings the first answer back.
    areas.world.filter = (None, None);
    assert!(said(&areas).contains(&"3 messages need a reply.".to_owned()));
}

#[test]
fn a_missing_calendar_is_named_and_gives_no_free_time() {
    let mut areas = areas();
    areas.world.page = Some(Area::Calendar);
    areas.world.sources.sources[3].issue = Some(Issue::Said("Sign in again".to_owned()));
    areas.ask("Plan my day".to_owned());
    let day = said(&areas);
    assert!(day.contains(&"Personal · Partial results".to_owned()));
    assert!(day.contains(&"Work · Calendar · Unavailable. Check the connection.".to_owned()));
    assert!(!day.iter().any(|words| words.contains("standup")));
    areas.ask("Find 30 free minutes".to_owned());
    let free = said(&areas);
    assert!(
        free.iter()
            .any(|words| words.starts_with("I can’t confirm a free time"))
    );
}

#[test]
fn a_question_for_the_other_area_stays_out_of_this_one() {
    let mut areas = areas();
    areas.ask("Find 30 free minutes".to_owned());
    let words = said(&areas);
    assert!(words.contains(&"Continue in Calendar to use its accounts and history.".to_owned()));
    assert!(!words.iter().any(|words| words.contains("Maya")));
}

#[test]
fn the_next_meeting_skips_past_ones_and_never_guesses_a_tie() {
    let events = [event("past", "Work", 500), event("next", "Work", 570)];
    assert_eq!(answers::next_event(&events, 555).unwrap().id, "next");
    let tie = [event("a", "Work", 570), event("b", "Personal", 570)];
    assert!(answers::next_event(&tie, 555).is_none());
    assert!(answers::next_event(&events[..1], 555).is_none());
}

#[test]
fn back_leads_one_step_and_another_page_leaves_what_was_opened() {
    let mut areas = areas();
    areas.world.page = None;
    areas.manage(Area::Inbox);
    assert!(areas.manages(Area::Inbox));
    areas.pick(Area::Inbox, false);
    let listed = scope::recipients(&areas.world.sources, Area::Inbox);
    areas.direct.as_mut().unwrap().ticket = Some(listed[0].ticket.clone());
    assert_eq!(areas.way_back().as_deref(), Some("Back to Work agent"));
    assert!(areas.back());
    assert!(areas.direct.as_ref().unwrap().ticket.is_none());
    assert!(areas.back());
    assert!(areas.direct.is_none());
    areas.page(Some(Area::Calendar));
    assert!(!areas.manages(Area::Inbox));
    assert!(areas.holds());
    areas.page(None);
    assert!(!areas.holds());
}

#[test]
fn a_direct_chat_is_its_own_and_locks_when_its_agent_changes() {
    let mut areas = areas();
    let listed = scope::recipients(&areas.world.sources, Area::Inbox);
    let work = listed.iter().find(|one| one.account == "Work").unwrap();
    assert!(areas.post(Area::Inbox, &work.ticket, "What needs a reply?"));
    assert!(areas.chats.talks.is_empty());
    let personal = listed.iter().find(|one| one.account == "Personal").unwrap();
    assert!(areas.chats.turns(personal, 0).is_empty());
    assert_eq!(areas.chats.turns(work, 0).len(), 1);
    areas.world.sources.sources[0].version = "another".to_owned();
    assert!(!areas.post(Area::Inbox, &work.ticket, "And now?"));
}

/// Two computers read the calendar of one account, and so do two agents here.
/// The card of each one opens its own checks.
#[test]
fn the_same_source_of_another_computer_changes_nothing_here() {
    let mut areas = areas();
    let sources = &mut areas.world.sources.sources;
    sources.retain(|one| one.account == "Work" && one.service == Service::Calendar);
    "4".clone_into(&mut sources[0].version);
    let mut second = sources[0].clone();
    "9".clone_into(&mut second.version);
    let mut paired = sources[0].clone();
    "vps".clone_into(&mut paired.reader.host);
    "Studio VPS".clone_into(&mut paired.reader.host_name);
    "Calendar".clone_into(&mut paired.version);
    paired.online = false;
    sources.extend([paired, second]);
    let check = |job, state: &str| Check {
        account: "Work".into(),
        service: Some(Service::Calendar),
        job: Some(job),
        state: state.into(),
        ..Check::default()
    };
    areas.world.checks = vec![check(4, "Scheduled"), check(9, "Paused")];
    let places: Vec<Place> = areas.world.sources.sources.iter().map(Place::of).collect();
    let cards = areas.cards(&places, true).into_iter();
    let shown: Vec<_> = cards.map(|card| (card.title, card.state)).collect();
    let shown: Vec<_> = shown.iter().map(|(a, b)| (&**a, &**b)).collect();
    let own = "Work · Calendar";
    let away = ("Work · Calendar · Studio VPS", "Unavailable");
    assert_eq!(shown, [(own, "Scheduled"), away, (own, "Paused")]);
    for place in 0..3 {
        areas.card_press(&PanelAction::Review(place), &places);
        areas.card_press(&PanelAction::Connection(place), &places);
    }
    let review = |job, host: &str| Want::Check {
        service: Service::Calendar,
        account: "Work".into(),
        job,
        host: host.into(),
    };
    let wants = [
        review(Some(4), ""),
        Want::Connection(Service::Calendar, 4),
        review(None, "vps"),
        review(Some(9), ""),
        Want::Connection(Service::Calendar, 9),
    ];
    assert_eq!(areas.wants, wants);
}

#[test]
fn a_shared_source_opens_its_agent_where_it_runs() {
    let mut world = world();
    for source in &mut world.sources.sources {
        "desk".clone_into(&mut source.reader.host);
        source
            .service
            .label()
            .clone_into(&mut source.reader.profile);
    }
    let mut areas = Areas {
        world,
        ..Areas::default()
    };
    let listed = scope::recipients(&areas.world.sources, Area::Inbox);
    // On this computer its own agent talks in the panel.
    assert_eq!(areas.shared_agent(&listed[0]), None);
    areas.world.shared_only = true;
    let opens = Want::OpenAgent("desk".into(), "Work".into(), Service::Email);
    assert_eq!(areas.shared_agent(&listed[0]), Some(opens));
    let calendars = scope::recipients(&areas.world.sources, Area::Calendar);
    assert_eq!(areas.shared_agent(&calendars[0]), None);
}

#[test]
fn the_conversation_of_a_shared_agent_leads_back_to_its_list_and_controls() {
    let mut areas = areas();
    areas.manage(Area::Inbox);
    areas.pick(Area::Inbox, false);
    assert!(areas.lists_managed());
    let listed = scope::recipients(&areas.world.sources, Area::Inbox);
    areas.turn_to(listed[0].ticket.clone(), Tab::Controls);
    let direct = areas.direct.as_ref().unwrap();
    assert!(direct.tab == Tab::Controls && areas.recipient(direct).is_some());
    // The list comes first, and then the whole Inbox.
    assert!(areas.back() && areas.direct.is_some());
    assert!(areas.back() && areas.manages(Area::Inbox));
    areas.coordinating = None;
    areas.pick(Area::Inbox, false);
    assert!(!areas.lists_managed());
}

#[test]
fn agents_opened_from_the_list_go_back_to_it() {
    let mut areas = Areas {
        world: world(),
        ..Areas::default()
    };
    areas.manage(Area::Inbox);
    areas.pick_from_list(Area::Inbox);
    assert!(areas.over_list());
    // Choosing another agent from a chat keeps the list under it.
    areas.pick(Area::Inbox, false);
    assert!(areas.over_list());
    assert!(areas.back());
    assert!(!areas.over_list());
    areas.pick(Area::Inbox, false);
    assert!(!areas.over_list());
}

/// The words that the coordinator of the page answers this with.
fn answered(areas: &mut Areas, question: &str) -> Vec<String> {
    areas.ask(question.to_owned());
    said(areas)
}

#[test]
fn a_plain_request_goes_straight_to_the_one_meeting_or_message_it_means() {
    let mut areas = areas();
    areas.world.page = Some(Area::Calendar);
    let next = "Prepare my next meeting";
    areas.ask(next.to_owned());
    let event = Want::AskEvent("standup".into(), next.into());
    assert_eq!(std::mem::take(&mut areas.wants), [event]);
    assert!(
        areas.chats.talks.is_empty(),
        "the event has that conversation"
    );
    // Two that start together need a choice, and so does a missing calendar.
    let choice = "Which meeting should I prepare?".to_owned();
    areas.world.results.events.push(event_at("review", 570));
    assert!(answered(&mut areas, next).contains(&choice));
    areas.world.results.events.pop();
    areas.world.sources.sources[4].stale = true;
    assert!(answered(&mut areas, next).contains(&choice));
    assert!(areas.wants.is_empty());

    let mut areas = self::areas();
    let maya = "Draft a reply to Maya";
    areas.ask(maya.to_owned());
    let letter = Want::AskLetter("ship".into(), maya.into());
    assert_eq!(std::mem::take(&mut areas.wants), [letter]);
    let known = message("launch", "Work", Service::Email, "Maya Chen");
    areas.world.results.messages.push(known);
    let words = answered(&mut areas, maya);
    assert!(words.contains(&"Which conversation should I use?".to_owned()));
    let rows = words.iter().filter(|words| words.contains(" | ")).count();
    assert_eq!(rows, 2, "only the ones from Maya: {words:?}");
    let words = answered(&mut areas, "Reply to Nobody");
    assert!(
        words[0].starts_with("I couldn’t find that person"),
        "{words:?}"
    );
    assert!(areas.wants.is_empty());
}

fn event_at(id: &str, at: u32) -> Event {
    event(id, "Personal", at)
}

#[test]
fn a_free_time_can_be_planned_where_meetings_are_made() {
    let mut areas = areas();
    areas.world.page = Some(Area::Calendar);
    let words = answered(&mut areas, "Find 30 free minutes");
    assert!(
        words.contains(&"Available for 30 minutes".to_owned()),
        "{words:?}"
    );
    assert!(
        words.contains(&"10:00 – 10:30 AM | ".to_owned()),
        "{words:?}"
    );
    let context = areas.context(Area::Calendar).unwrap();
    let asked = ["Find 30 free minutes".to_owned()];
    let (_, presses) = answers::turns(&areas.world, &context, &asked);
    areas.press(&context, presses[0].clone());
    assert_eq!(
        std::mem::take(&mut areas.wants),
        [Want::Plan(0, 600, 30, None)]
    );
    // A phone names the times and plans nothing.
    areas.world.shared_only = true;
    let (_, presses) = answers::turns(&areas.world, &context, &asked);
    assert!(presses.is_empty());
}

#[test]
fn a_source_is_reviewed_before_anything_about_it_changes() {
    let mut areas = areas();
    areas.world.checks = vec![Check {
        account: "Work".into(),
        service: Some(Service::Email),
        job: Some(7),
        state: "Scheduled".into(),
        updated: "9:14 AM".into(),
        next: Some("Tomorrow at 9:00 AM".into()),
        ..Check::default()
    }];
    let sources = &mut areas.world.sources.sources;
    let own = sources.iter_mut().filter(|one| one.account == "Work");
    for source in own.filter(|one| one.service == Service::Email) {
        "7".clone_into(&mut source.version);
    }
    let place = |service| {
        let mut sources = areas.world.sources.sources.iter();
        let found = sources.find(|one| one.account == "Work" && one.service == service);
        Place::of(found.unwrap())
    };
    let email = place(Service::Email);
    let places = [email.clone(), place(Service::Slack)];
    let cards = areas.cards(&places, false);
    assert_eq!(cards[0].state, "Scheduled");
    let updated = "Last update · 9:14 AM · Next Tomorrow at 9:00 AM";
    assert_eq!(cards[0].updated, updated);
    assert!(cards[0].connection && !cards[1].connection);
    // Every press only opens what shows the source.
    areas.card_press(&PanelAction::Review(0), &places);
    areas.card_press(&PanelAction::Connection(0), &places);
    areas.card_press(&PanelAction::Connection(1), &places);
    areas.check_sources(Area::Inbox, None);
    let review = Want::Check {
        service: Service::Email,
        account: "Work".into(),
        job: Some(7),
        host: String::new(),
    };
    let wants = [
        review,
        Want::Connection(Service::Email, 7),
        Want::Checks(Area::Inbox, None),
    ];
    assert_eq!(std::mem::take(&mut areas.wants), wants);
    // A computer that is away names what brings the source back.
    areas.world.sources.sources[0].online = false;
    let card = areas.card(0, &email, false);
    assert_eq!(
        (&*card.state, &*card.review),
        ("Unavailable", "Check status")
    );
    let away = "Reconnect the original computer to check this source.";
    assert_eq!(card.problem.as_deref(), Some(away));
    // A phone has no such dialog, so it says where the checks change.
    areas.world.shared_only = true;
    areas.card_press(&PanelAction::Review(0), &places);
    areas.check_sources(Area::Inbox, None);
    assert!(areas.wants.is_empty());
    assert!(areas.card(0, &email, false).note.is_some());
    assert!(areas.checking == Some(Area::Inbox));
}

#[test]
fn the_status_of_a_source_leads_to_the_agent_that_reads_it() {
    let mut areas = areas();
    areas.pick(Area::Inbox, false);
    areas.seek("Work".into(), Service::Slack);
    areas.find_sought();
    assert_eq!(areas.way_back().as_deref(), Some("Back to Work agent"));
    // Nobody reads Jira there, so the list of the agents stays.
    areas.pick(Area::Inbox, false);
    areas.seek("Work".into(), Service::Jira);
    areas.find_sought();
    assert_eq!(areas.way_back().as_deref(), Some("Back to Inbox"));
}

#[test]
fn clearing_names_what_goes_and_the_kept_questions_stay_apart() {
    let mut areas = areas();
    areas.world.computer = "Studio PC".into();
    let clears = answers::clears("Inbox · All accounts", &areas.world);
    assert_eq!(clears.title, "Clear saved conversation?");
    let text = "Inbox · All accounts · This clears this conversation on Studio PC. Your drafts and other conversations stay in place.";
    assert_eq!(clears.text, text);
    areas.ask("What needs a reply?".to_owned());
    let kept = serde_json::to_string(&areas.chats).unwrap();
    let kept: super::Chats = serde_json::from_str(&kept).unwrap();
    assert_eq!(kept, areas.chats);
    // A file of before had only the direct chats.
    let old: super::Chats = serde_json::from_str(r#"{"chats":{}}"#).unwrap();
    assert!(old.talks.is_empty());
}

/// A failed check of this computer for an account, as the window tells of it.
fn failed(account: &str, service: Service, job: u64) -> Recovery {
    Recovery {
        terminal: true,
        choose: None,
        failure: Failure {
            job,
            run: 1,
            source: job,
            setup: job,
        },
        account: account.to_owned(),
        service,
        problem: "Check the MCP sign-in for this profile.".to_owned(),
        note: None,
        open: true,
        retry: Retry::Ready,
    }
}

/// The failed checks that the last answer offers.
fn offered(areas: &Areas) -> Vec<String> {
    let area = areas.area().unwrap();
    let context = areas.context(area).unwrap();
    let (turns, _) = answers::turns(&areas.world, &context, areas.chats.talk(&context.key));
    let last = turns.into_iter().filter_map(|turn| turn.answer).next_back();
    let cards = last.into_iter().flatten().filter_map(|part| match part {
        Part::Recover(one) => Some(one.name()),
        _ => None,
    });
    cards.collect()
}

fn with_failures() -> Areas {
    let mut areas = areas();
    areas.world.recover = vec![
        failed("Work", Service::Email, 1),
        failed("Personal", Service::Email, 2),
        failed("Work", Service::Calendar, 3),
    ];
    areas
}

#[test]
fn an_answer_offers_each_failed_account_that_it_covers() {
    let mut areas = with_failures();
    areas.ask("What needs a reply?".to_owned());
    // All accounts offers every account of this area, and none of the other.
    assert_eq!(offered(&areas), ["Work · Email", "Personal · Email"]);
    assert!(said(&areas).contains(&BACKGROUND.to_owned()));
    areas.world.filter = (Some("Personal".to_owned()), None);
    areas.ask("What needs a reply?".to_owned());
    assert_eq!(offered(&areas), ["Personal · Email"]);
    areas.world.filter = (None, None);
    areas.world.page = Some(Area::Calendar);
    areas.ask("Plan my day".to_owned());
    assert_eq!(offered(&areas), ["Work · Calendar"]);
}

#[test]
fn an_answer_that_reads_nothing_offers_the_way_forward() {
    let mut areas = with_failures();
    for source in &mut areas.world.sources.sources {
        source.issue = Some(Issue::Missing);
    }
    areas.ask("What needs a reply?".to_owned());
    let words = said(&areas);
    assert!(words.contains(&"Check the sources before trying again.".to_owned()));
    assert_eq!(offered(&areas), ["Work · Email", "Personal · Email"]);
}

#[test]
fn a_press_in_an_answer_asks_the_window_for_that_failure() {
    let mut areas = with_failures();
    let calendar = areas.world.recover[2].failure;
    areas.recover(Step::Terminal, calendar);
    let asked = Want::Recover(Step::Terminal, Service::Calendar, calendar);
    assert_eq!(std::mem::take(&mut areas.wants), [asked]);
    // Nothing is known of a schedule that the window no longer lists.
    areas.recover(Step::Retry, failed("Work", Service::Email, 9).failure);
    assert!(areas.wants.is_empty());
}

#[test]
fn the_agent_of_an_account_shows_its_own_failed_check() {
    let mut areas = with_failures();
    // A source of this computer carries the number of its schedule.
    "1".clone_into(&mut areas.world.sources.sources[0].version);
    let listed = scope::recipients(&areas.world.sources, Area::Inbox);
    let of = |account: &str| {
        let one = listed.iter().find(|one| one.account == account).unwrap();
        let failed = areas.failed_of(one).into_iter();
        failed.map(|one| one.name()).collect::<Vec<_>>()
    };
    assert_eq!(of("Work"), ["Work · Email"]);
    assert_eq!(of("Personal"), [""; 0]);
}

#[test]
fn the_same_conversation_shows_again_after_a_terminal() {
    let mut areas = areas();
    areas.manage(Area::Inbox);
    areas.pick(Area::Inbox, false);
    let listed = scope::recipients(&areas.world.sources, Area::Inbox);
    let ticket = listed[0].ticket.clone();
    areas.turn_to(ticket.clone(), Tab::Chat);
    areas.hold();
    // The terminal is on another page, which leaves what was opened here.
    areas.page(None);
    assert!(!areas.holds());
    areas.page(Some(Area::Inbox));
    let direct = areas.direct.as_ref().unwrap();
    assert_eq!(direct.ticket.as_ref(), Some(&ticket));
    // Only once, and not after the panel closed.
    areas.page(None);
    areas.page(Some(Area::Inbox));
    assert!(areas.direct.is_none());
    areas.pick(Area::Inbox, false);
    areas.hold();
    areas.close();
    areas.page(None);
    areas.page(Some(Area::Inbox));
    assert!(areas.direct.is_none());
}
