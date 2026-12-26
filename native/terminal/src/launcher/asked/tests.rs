use super::*;
use crate::made_up_host::Held;
use togle_session::Provider;

const HERE: Stand = (Page::Agents, None, false);

fn alert(session: u64, request: u64, unread: bool) -> Attention {
    Attention {
        id: AttentionId { session, request },
        label: String::new(),
        provider: None,
        question: false,
        unread,
    }
}

/// A request that is gone never gives its place to another one, not even to
/// one of the same agent.
#[test]
fn only_the_request_that_someone_chose_opens() {
    let id = AttentionId {
        session: 12,
        request: 5,
    };
    let pressed = Review { id, notice: false };
    let clicked = Review { id, notice: true };
    let it = || alert(12, 5, true);
    for (alerts, by_press, by_click) in [
        (vec![it()], true, true),
        (vec![it(), alert(91, 5, false)], true, true),
        // A notification about several leads to all of them.
        (vec![it(), alert(91, 5, true)], true, false),
        (vec![alert(12, 5, false)], true, false),
        (vec![alert(12, 6, true)], false, false),
        (vec![alert(91, 5, true)], false, false),
        (Vec::new(), false, false),
    ] {
        assert_eq!(pressed.waits(&alerts), by_press, "{alerts:?}");
        assert_eq!(clicked.waits(&alerts), by_click, "{alerts:?}");
    }
}

#[test]
fn no_frame_waits_for_the_requests_that_are_there() {
    let host = Held::start(|action| {
        Some(match action {
            Action::List => Reply::Sessions(vec![session()]),
            Action::Attention => Reply::Attention(vec![alert(41, 5, true)]),
            _ => panic!("nobody asked for this"),
        })
    });
    let (mut client, _window) = host.client();
    let course = Listed::ask(&mut client, true, false);
    assert!(course.take(&client).is_none(), "the host still works");
    host.hold(false);
    let listed = Held::until(|| course.take(&client)).unwrap();
    assert!(matches!(listed.sessions, Ok(Reply::Sessions(_))));
    assert!(matches!(listed.alerts, Some(Ok(Reply::Attention(alerts))) if alerts.len() == 1));
    assert!(listed.tasks.is_none());
    assert_eq!(host.asked(), ["List", "Attention"]);
}

fn start(id: &str) -> Action {
    Action::LaunchProfile {
        provider: Provider::Codex,
        id: id.into(),
        folder: "Project".into(),
    }
}

fn session() -> Session {
    serde_json::from_value(serde_json::json!({
        "id": 41, "pid": 52, "folder": "Project",
        "cli": {"provider": "codex", "id": "work", "name": "Work"},
    }))
    .unwrap()
}

/// A press waits for a slow host in no frame, and a second one is the same.
#[test]
fn a_start_goes_out_once_and_its_place_rests_meanwhile() {
    let host = Held::start(|action| {
        Some(match action {
            Action::LaunchProfile { .. } => Reply::Started(session()),
            Action::List => Reply::Sessions(vec![session()]),
            _ => panic!("nobody asked for this"),
        })
    });
    let (mut client, _window) = host.client();
    let mut asked = Asked::default();
    for _ in 0..3 {
        asked.send(&mut client, Origin::Page.into(), HERE, start("work"));
        assert!(asked.take(&mut client).is_empty(), "the host still works");
    }
    assert_eq!(asked.says(Origin::Page), Some("Starting…"));
    assert_eq!(asked.says(Origin::Agents), None);
    assert!(!asked.idle());
    host.hold(false);
    let (press, stand, end) = Held::until(|| asked.take(&mut client).pop());
    assert_eq!((press.from, stand), (Origin::Page, HERE));
    let Ok(Did::Started(started)) = end else {
        panic!("the session started")
    };
    assert_eq!((started.session.id, started.session.pid), (41, 52));
    assert!(matches!(&started.sessions, Ok(Reply::Sessions(rows)) if rows.len() == 1));
    assert!(asked.idle() && asked.take(&mut client).is_empty());
    assert_eq!(host.asked(), ["LaunchProfile", "List"]);
}

#[test]
fn another_press_in_the_same_place_follows_the_first() {
    let host = Held::start(|action| {
        Some(match action {
            Action::LaunchProfile { id, .. } => Reply::Error(format!("No {id}")),
            _ => panic!("nothing started"),
        })
    });
    let (mut client, _window) = host.client();
    let mut asked = Asked::default();
    for id in ["work", "home", "work", "home"] {
        asked.send(&mut client, Origin::Page.into(), HERE, start(id));
    }
    // Another place doesn't wait for this one.
    asked.send(&mut client, Origin::Dialog.into(), HERE, start("other"));
    Held::until(|| (host.asked().len() == 2).then_some(()));
    host.hold(false);
    let mut said = Vec::new();
    Held::until(|| {
        said.extend(asked.take(&mut client).into_iter().map(|(press, _, end)| {
            let Err(problem) = end else {
                panic!("the host refused")
            };
            (press.from, problem)
        }));
        (said.len() == 3).then_some(())
    });
    let mut page = said.iter().filter(|(from, _)| *from == Origin::Page);
    assert_eq!(page.next().unwrap().1, "No work");
    assert_eq!(page.next().unwrap().1, "No home");
    assert!(said.contains(&(Origin::Dialog, "No other".into())));
    assert_eq!(host.asked().len(), 3);
}

/// The host took the press and went away. Nothing sends it again.
#[test]
fn a_press_without_an_answer_says_that_it_is_unconfirmed() {
    let host = Held::start(|_| None);
    host.hold(false);
    let (mut client, _window) = host.client();
    let mut asked = Asked::default();
    let install = Action::InstallAgent {
        provider: Provider::Claude,
    };
    for (from, action, words) in [
        (
            Origin::Page,
            start("work"),
            "The start is unconfirmed. Check Sessions before trying again.",
        ),
        (
            Origin::Agents,
            install,
            "The installation is unconfirmed. Check the agent before trying again.",
        ),
    ] {
        asked.send(&mut client, from.into(), HERE, action);
        let (press, _, end) = Held::until(|| asked.take(&mut client).pop());
        assert_eq!(press.from, from);
        assert_eq!(end.err().as_deref(), Some(words));
    }
    assert_eq!(host.asked(), ["LaunchProfile", "InstallAgent"]);
}

/// The agents and profiles come with the answer that changed them.
#[test]
fn a_saved_account_comes_with_the_accounts_from_after_it() {
    let host = Held::start(|action| {
        Some(match action {
            Action::SaveProfile { provider, name, .. } => {
                Reply::Profile(togle_session::AgentProfile {
                    provider,
                    id: "new".into(),
                    name,
                })
            }
            Action::LocalSetup => Reply::LocalSetup(LocalSetup::default()),
            _ => panic!("this host has no other agents"),
        })
    });
    let (mut client, _window) = host.client();
    let mut asked = Asked::default();
    let save = Action::SaveProfile {
        provider: Provider::Codex,
        id: None,
        name: "Work".into(),
    };
    asked.send(&mut client, Origin::Agents.into(), HERE, save);
    assert_eq!(asked.says(Origin::Agents), Some("Saving…"));
    host.hold(false);
    let (_, _, end) = Held::until(|| asked.take(&mut client).pop());
    let Ok(Did::Changed(known)) = end else {
        panic!("the account is saved")
    };
    assert!(known.setup.is_ok() && known.directory.is_none());
    assert_eq!(host.asked(), ["SaveProfile", "LocalSetup"]);
}
