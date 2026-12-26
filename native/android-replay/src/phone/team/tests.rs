//! Geni sessions on a phone, with a made-up computer.
use super::{Team, form::Form, reading};
use togle_native_terminal::pages::team::TeamAction;
use togle_session::{
    AgentProfile, AgentStatus, DeviceGeniRequest as Call, DeviceGeniResult as Answer,
    DeviceGeniScope, Provider, team as wire,
};

const HERE: &str = "desktop";

fn key(session: u64) -> wire::Key {
    wire::Key::here(session)
}

fn view(hidden: bool) -> wire::View {
    wire::View {
        lead: wire::Lead {
            session: 7,
            name: "Friday release".into(),
            purpose: String::new(),
            revision: 3,
            paused: false,
            missing: false,
            provider: Provider::Codex,
            account: Some("Work".into()),
            status: AgentStatus::Ready,
            members: vec![key(8)],
        },
        computer: "Studio PC".into(),
        project: "northstar".into(),
        origin: None,
        earlier: false,
        members: vec![wire::Member {
            agent: wire::Agent {
                key: key(8),
                title: "Storefront".into(),
                provider: Provider::Codex,
                account: Some("Work".into()),
                computer: "Studio PC".into(),
                project: "storefront".into(),
                status: AgentStatus::Ready,
                report: None,
                closed: None,
            },
            read_only: false,
        }],
        turns: Vec::new(),
        writes: true,
        read_only: false,
        hidden,
    }
}

fn places() -> wire::Response {
    wire::Response::Places {
        computer: "Studio PC".into(),
        folders: vec![String::new(), "storefront".into()],
        shared: "northstar".into(),
        profiles: vec![AgentProfile {
            provider: Provider::Codex,
            id: "work".into(),
            name: "Work".into(),
        }],
    }
}

/// The page, once the computer said that it has Geni sessions for this phone.
fn ready() -> Team {
    let mut team = Team::default();
    team.follow(Some(HERE));
    let (host, call) = team.next().expect("It looks first.");
    assert_eq!(host, HERE);
    assert!(matches!(call, Call::Status));
    let scope = DeviceGeniScope {
        grant: "grant".into(),
        connection: "connection".into(),
    };
    team.received(Answer::Ready {
        scope,
        skills: false,
        goals: false,
        models: false,
        memory: false,
        team: true,
        history: false,
        work: false,
        manage: false,
        model: None,
        checks: None,
        scheduling: None,
        choose_schedule_host: false,
        assistant: None,
    });
    team
}

fn asked(team: &mut Team) -> wire::Request {
    match team.next() {
        Some((_, Call::Team { request, .. })) => request,
        other => panic!("It asks about Geni sessions: {other:?}"),
    }
}

fn answer(team: &mut Team, response: wire::Response) {
    team.received(Answer::Team {
        data: Box::new(response),
    });
}

#[test]
fn the_list_tags_the_geni_sessions_of_that_computer() {
    let mut team = ready();
    assert_eq!(asked(&mut team), wire::Request::List);
    let lead = view(false).lead;
    let leads = vec![lead];
    answer(
        &mut team,
        wire::Response::Leads {
            leads,
            read_only: false,
            writes: true,
        },
    );
    assert_eq!(team.tagged().collect::<Vec<_>>(), [(HERE, 7)]);
    assert!(team.starts_on(Some(HERE)) && !team.starts_on(Some("vps")));
    // Another computer of Ask Geni keeps nothing of this one.
    team.follow(Some("vps"));
    assert_eq!(team.tagged().count(), 0);
}

#[test]
fn a_task_leads_to_the_geni_session_of_its_agent() {
    use crate::phone::{
        task_feeds::Feeds,
        task_list::{Navigation, to_geni},
    };
    let mut team = ready();
    assert_eq!(asked(&mut team), wire::Request::List);
    let mut lead = view(false).lead;
    lead.members.push(wire::Key {
        host: Some("vps".into()),
        session: 9,
    });
    answer(
        &mut team,
        wire::Response::Leads {
            leads: vec![lead],
            read_only: false,
            writes: true,
        },
    );
    let mut feeds = Feeds::default();
    feeds.set_led(team.led());
    let to = |host, key| to_geni(&feeds, Some((host, key)), None);
    for (host, key) in [(HERE, "7"), (HERE, "8"), ("vps", "9")] {
        assert!(matches!(to(host, key), Some(Navigation::Lead(7))));
    }
    // The same number on another computer is another agent.
    assert!(to("vps", "8").is_none());
    assert!(to(HERE, "9").is_none());
}

#[test]
fn a_task_with_two_geni_sessions_asks_which_one() {
    use crate::phone::{
        task_feeds::Feeds,
        task_list::{Navigation, to_geni},
    };
    let mut team = ready();
    assert_eq!(asked(&mut team), wire::Request::List);
    let first = view(false).lead;
    let mut second = first.clone();
    second.session = 20;
    // The second one has the agent of the first, and that session as well.
    second.members.push(key(first.session));
    let leads = wire::Response::Leads {
        leads: vec![first, second],
        read_only: false,
        writes: true,
    };
    answer(&mut team, leads);
    let mut feeds = Feeds::default();
    feeds.set_led(team.led());
    let to = |key| to_geni(&feeds, Some((HERE, key)), None);
    let Some(Navigation::Leads(agent)) = to("8") else {
        panic!("a list to choose from")
    };
    assert_eq!((agent.host.as_str(), agent.session.as_str()), (HERE, "8"));
    assert_eq!(feeds.leads_of(HERE, "8"), [7, 20]);
    // A Geni session opens itself.
    assert!(matches!(to("7"), Some(Navigation::Lead(7))));
    assert!(matches!(to("20"), Some(Navigation::Lead(20))));
}

#[test]
fn a_change_that_was_not_confirmed_is_not_sent_again() {
    let mut team = ready();
    team.open(7);
    let pause = wire::Request::Pause {
        lead: 7,
        revision: 3,
        paused: true,
    };
    team.want(pause.clone());
    assert_eq!(asked(&mut team), pause);
    assert!(team.next().is_none(), "One request at a time.");
    team.failed();
    assert_eq!(asked(&mut team), wire::Request::Open { lead: 7 });
    assert!(team.notice.as_ref().is_some_and(|notice| notice.1));
}

#[test]
fn a_question_goes_out_once_and_leaves_the_field_when_the_session_has_it() {
    let mut team = ready();
    team.open(7);
    assert!(matches!(asked(&mut team), wire::Request::Open { lead: 7 }));
    let view = view(false);
    let open = wire::Response::Open {
        view: Box::new(view.clone()),
    };
    answer(&mut team, open);
    let words = "What is left before the release?";
    team.kept(7).draft = format!("{words} ");
    for (press, asks) in [
        (TeamAction::Ask, words),
        (TeamAction::Check, "What is the latest from each agent?"),
    ] {
        team.pressed(&view, press.clone());
        let request = asked(&mut team);
        let wire::Request::Ask { lead: 7, text, .. } = &request else {
            panic!("{request:?}");
        };
        assert_eq!(text, asks);
        // The computer has not answered. A second press only says so.
        team.pressed(&view, press);
        assert!(team.wanted.is_empty());
        let (says, problem) = team.notice.clone().expect("a word about the press");
        assert_eq!((says.as_str(), problem), (super::WORKING, false));
        answer(&mut team, wire::Response::Done);
        assert_eq!(team.kept(7).draft, "");
    }
}

#[test]
fn words_for_a_geni_session_wait_until_its_page_opens_again() {
    let mut team = ready();
    team.open(7);
    team.kept(7).draft = "Compare the three".into();
    team.kept(7).scope = Some(key(8));
    team.pressed(&view(false), TeamAction::Back);
    assert!(!team.shown());
    // Another Geni session has its own field.
    team.open(20);
    assert_eq!(team.kept(20).draft, "");
    team.start();
    // The computer was away for a moment.
    team.follow(None);
    team.follow(Some(HERE));
    team.open(7);
    let kept = team.kept(7);
    assert_eq!(kept.draft, "Compare the three");
    assert_eq!(kept.scope, Some(key(8)));
    // The same number on another computer is another session.
    team.follow(Some("vps"));
    assert_eq!(team.kept(7).draft, "");
}

/// The review of one message, open over its page.
fn reviewed(team: &mut Team, view: &wire::View) {
    team.open(7);
    team.kept(7).draft = "Update the labels".into();
    team.pressed(view, TeamAction::Assign);
    let request = asked(team);
    assert!(matches!(request, wire::Request::Prepare { lead: 7, .. }));
    answer(team, proposal(view));
    assert!(team.kept(7).review.as_ref().unwrap().shows());
}

fn proposal(view: &wire::View) -> wire::Response {
    wire::Response::Review {
        review: Box::new(wire::Review {
            ticket: "ticket".into(),
            lead: 7,
            from: None,
            agents: vec![wire::Recipient {
                agent: view.members[0].agent.clone(),
                text: "Update the labels".into(),
                chosen: true,
            }],
        }),
    }
}

#[test]
fn messages_that_nobody_confirmed_stay_in_their_review() {
    let view = view(false);
    // The answer gets lost, the computer has no Geni sessions at that moment,
    // or it takes back an old review.
    for case in 0..3 {
        let mut team = ready();
        reviewed(&mut team, &view);
        let page = team.kept(7).review.as_mut().unwrap();
        page.write("Update the labels on the start page");
        let send = page.send();
        team.want(send.clone());
        assert_eq!(asked(&mut team), send);
        // Someone leaves the page in the meantime.
        team.session = None;
        match case {
            0 => team.failed(),
            1 => team.received(Answer::NoConnection),
            _ => answer(&mut team, wire::Response::Refused { text: "Old".into() }),
        }
        team.open(7);
        let kept = team.kept(7);
        assert_eq!(kept.draft, "Update the labels");
        let page = kept.review.as_ref().expect("the review");
        assert!(page.shows());
        let (says, renews) = page.problem().expect("why it is still there");
        let expected = [super::UNCONFIRMED, super::UNCONFIRMED, "Old"][case];
        assert_eq!((says, renews), (expected, true));
        assert_eq!(
            page.messages()[0].text,
            "Update the labels on the start page"
        );
    }
}

#[test]
fn a_review_that_did_not_arrive_says_so_and_can_be_asked_for_again() {
    let mut team = ready();
    let view = view(false);
    team.open(7);
    team.kept(7).draft = "Update the labels".into();
    team.pressed(&view, TeamAction::Assign);
    assert!(matches!(asked(&mut team), wire::Request::Prepare { .. }));
    team.failed();
    let (says, problem) = team.notice.clone().expect("a word about the review");
    assert_eq!((says.as_str(), problem), (super::UNPREPARED, true));
    // Nothing covers the page, so its way back works.
    assert!(team.kept(7).review.is_none());
    assert_eq!(team.kept(7).draft, "Update the labels");
    // A new one keeps what someone changed in it when the next one fails.
    reviewed(&mut team, &view);
    let page = team.kept(7).review.as_mut().unwrap();
    page.write("Only the first label");
    let again = page.prepare();
    team.want(again.clone());
    assert_eq!(asked(&mut team), again);
    team.failed();
    let page = team.kept(7).review.as_ref().expect("the open review");
    assert_eq!(page.problem(), Some((super::UNPREPARED, true)));
    assert_eq!(page.messages()[0].text, "Only the first label");
}

#[test]
fn earlier_messages_come_in_parts_and_stay_with_the_newer_ones() {
    let turn = |id: &str, at| wire::Turn {
        id: id.into(),
        at,
        asked: format!("Question {id}"),
        from: None,
        answer: None,
        items: Vec::new(),
    };
    let mut team = ready();
    team.open(7);
    assert!(matches!(asked(&mut team), wire::Request::Open { lead: 7 }));
    let mut open = view(false);
    open.earlier = true;
    open.turns = vec![turn("c", 30), turn("d", 40)];
    let said = |view: &wire::View| wire::Response::Open {
        view: Box::new(view.clone()),
    };
    answer(&mut team, said(&open));
    let shown = |team: &Team| {
        let session = team.session.as_ref().unwrap();
        let view = session.view.as_ref().unwrap();
        let left = reading::Left {
            list: false,
            inspect: None,
            origin: false,
        };
        let mut chat = reading::chat(view, &left, &|_| false);
        session.before.show(view, &mut chat);
        (chat.turns.len(), chat.earlier)
    };
    assert_eq!(shown(&team), (2, true));
    team.pressed(&open, TeamAction::Earlier);
    let wire::Request::Earlier { lead: 7, before } = asked(&mut team) else {
        panic!("expected the part before")
    };
    assert_eq!(before, "c");
    let part = wire::Response::Earlier {
        turns: vec![turn("a", 10), turn("b", 20)],
        more: false,
    };
    answer(&mut team, part);
    assert_eq!(shown(&team), (4, false));
    // The oldest of the newest ones makes room for another one.
    open.turns = vec![turn("d", 40), turn("e", 50)];
    team.session.as_mut().unwrap().read = None;
    assert!(matches!(asked(&mut team), wire::Request::Open { lead: 7 }));
    answer(&mut team, said(&open));
    assert_eq!(shown(&team), (5, false));
}

#[test]
fn a_hidden_child_counts_toward_the_minimum() {
    let mut form = Form::manage(&view(true));
    form.choose(key(8), false);
    let (request, _) = form.request().expect("The hidden child stays.");
    let wire::Request::Save {
        revision, settings, ..
    } = request
    else {
        panic!("{request:?}");
    };
    assert_eq!((revision, settings.links.len()), (3, 0));
    let mut form = Form::manage(&view(false));
    form.choose(key(8), false);
    assert_eq!(form.request().unwrap_err(), wire::CHILD_REQUIRED);
}

#[test]
fn settings_that_changed_elsewhere_open_again() {
    let mut view = view(false);
    let form = Form::manage(&view);
    assert!(!form.changed(Some(&view)));
    view.lead.revision += 1;
    assert!(form.changed(Some(&view)));
    assert!(!Form::new().changed(Some(&view)));
}

#[test]
fn a_new_geni_session_starts_with_a_child_on_that_computer() {
    let mut form = Form::new();
    let choices = form.places(places());
    assert!(matches!(
        choices,
        Some(wire::Request::Choices { lead: None, .. })
    ));
    assert_eq!(form.request().unwrap_err(), wire::CHILD_REQUIRED);
    form.child();
    let (request, _) = form.request().unwrap();
    let wire::Request::Create {
        folder,
        settings,
        children,
        ..
    } = request
    else {
        panic!("{request:?}");
    };
    assert_eq!(
        (folder.as_str(), settings.name.as_str()),
        ("", "Northstar team")
    );
    let [child] = children.as_slice() else {
        panic!("{children:?}");
    };
    assert_eq!(
        (child.title.as_str(), child.host.as_deref()),
        ("northstar", None)
    );
    assert_eq!(child.account.id, "work");
}
