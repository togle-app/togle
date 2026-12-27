use super::*;
use crate::ui::AgentMark;
use togle_session::whole::Unseen;

type Row = Entry<u64, &'static str>;

/// Nobody has said anything yet.
struct Deaf;
impl Ears for Deaf {
    fn heard(&self, _: &Place) -> Option<&Heard> {
        None
    }
    fn trouble(&self, _: &Place) -> Option<&str> {
        None
    }
    fn answered(&self, _: &Place) -> bool {
        false
    }
}

fn agent(id: u64, state: State) -> Agent {
    Agent {
        place: Place::Local(id),
        title: format!("Agent {id}"),
        mark: Some(AgentMark::of("codex", "Codex")),
        maker: "Codex".into(),
        account: Some("Work".into()),
        state,
        archived: false,
        reads: true,
    }
}

fn here(agents: Vec<Agent>) -> Computer {
    Computer {
        device: None,
        name: "Studio PC".into(),
        system: "Windows 11".into(),
        server: false,
        online: true,
        connects: false,
        accounts: Vec::new(),
        routines: Vec::new(),
        agents,
    }
}

fn server() -> Computer {
    Computer {
        device: Some("server".into()),
        name: "Server".into(),
        server: true,
        ..here(Vec::new())
    }
}

fn task(id: u64, session: Option<u64>, waits: bool) -> Pending<u64> {
    Pending {
        name: id.to_string(),
        target: id,
        title: format!("Task {id}"),
        computer: None,
        offline: false,
        place: session.map(Place::Local),
        account: None,
        waits,
        carded: false,
    }
}

fn letter(service: Service) -> Letter<&'static str> {
    Letter {
        name: "one".into(),
        key: "one",
        title: "Friday release".into(),
        who: Some("Maya Fixture".into()),
        place: None,
        account: "Work".into(),
        service,
        due: Some("By 3 PM".into()),
        text: "She asks whether Friday works.".into(),
    }
}

fn problem(services: &[Service], offline: bool) -> Problem {
    Problem {
        name: "3".into(),
        account: "Work".into(),
        services: services.to_vec(),
        agent: "Codex · Work".into(),
        host: "Studio PC".into(),
        offline,
        text: "Sign in again.".into(),
    }
}

fn waiting(computers: &[Computer]) -> Waiting<'_, u64, &'static str> {
    Waiting {
        computers,
        tasks: Vec::new(),
        problems: Vec::new(),
        letters: Vec::new(),
    }
}

fn words(entry: &Row) -> Vec<(&str, Look, bool)> {
    let buttons = entry.request.buttons.iter();
    buttons
        .map(|button| (button.words.as_str(), button.look, button.enabled))
        .collect()
}

#[test]
fn questions_come_first_and_reviews_last() {
    let computers = [here(vec![
        agent(1, State::Waiting),
        agent(2, State::Waiting),
        agent(3, State::Working),
        agent(4, State::Idle),
        // It waits for a command and asks nobody.
        agent(5, State::Watching),
    ])];
    let rows = entries(
        Waiting {
            // The agent of this task is not listed a second time.
            tasks: vec![task(10, Some(1), true), task(11, Some(4), false)],
            problems: vec![problem(&[Service::Email], false)],
            letters: vec![letter(Service::Email)],
            ..waiting(&computers)
        },
        &Deaf,
    );
    let titles: Vec<_> = rows.iter().map(|row| row.request.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Task 10",
            "Agent 2",
            "Work Email needs attention",
            "Friday release",
            "Task 11"
        ]
    );
    let waits: Vec<_> = rows.iter().map(|row| row.waits).collect();
    assert_eq!(waits, [true, true, false, false, false]);
    for row in &rows {
        assert_eq!(row.request.buttons.len(), row.presses.len());
    }
    let mut keys: Vec<_> = rows.iter().map(|row| &row.request.key).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), rows.len());
}

#[test]
fn a_task_says_where_it_runs_and_opens_itself_or_its_agent() {
    let computers = [here(vec![agent(1, State::Waiting), agent(4, State::Idle)])];
    let rows = entries(
        Waiting {
            tasks: vec![
                task(10, Some(1), true),
                task(11, Some(4), false),
                task(12, None, true),
            ],
            ..waiting(&computers)
        },
        &Deaf,
    );
    assert_eq!(rows[0].request.detail, "Work · Needs input");
    assert_eq!(
        words(&rows[0]),
        [
            ("Open task", Look::Primary, true),
            ("Open agent", Look::Quiet, true)
        ]
    );
    assert_eq!(rows[0].presses[0], Press::Task(10));
    assert_eq!(rows[0].presses[1], Press::Agent(Place::Local(1)));
    // Its words are on their way.
    assert_eq!(rows[0].request.text, "\u{a0}");

    let alone = &rows[1];
    assert_eq!(alone.request.title, "Task 12");
    assert_eq!(alone.request.detail, "Needs input");
    assert_eq!(words(alone), [("Open task", Look::Primary, true)]);
    assert_eq!(rows[2].request.detail, "Work · Ready for review");
    assert_eq!(words(&rows[2])[0].0, "Review task");

    // With another computer each line says where it runs.
    let agents = vec![agent(1, State::Waiting)];
    let computers = [here(agents), server()];
    let rows = entries(
        Waiting {
            tasks: vec![task(10, Some(1), true)],
            ..waiting(&computers)
        },
        &Deaf,
    );
    assert_eq!(rows[0].request.detail, "Studio PC · Work · Needs input");
}

#[test]
fn an_offline_computer_takes_no_answers() {
    let away = Pending {
        place: Some(Place::paired("server", 9)),
        computer: Some("Server".into()),
        account: Some("Claude · work".into()),
        offline: true,
        ..task(5, Some(9), true)
    };
    let computers = [here(Vec::new()), server()];
    let rows = entries(
        Waiting {
            tasks: vec![away],
            ..waiting(&computers)
        },
        &Deaf,
    );
    let request = &rows[0].request;
    assert_eq!(request.detail, "Server · Claude · work · Offline");
    assert_eq!(
        request.problem.as_deref(),
        Some("Reconnect to answer this request.")
    );
    assert_eq!(rows[0].place, Some(Place::paired("server", 9)));

    let mut keys = Keys::<u64, u64>::new(false);
    let choices = vec!["Yes".into(), "No".into()];
    keys.answers(&Place::paired("server", 9), Some(Wants::Choice(choices)));
    keys.leads("Open task", Press::Devices);
    let enabled: Vec<_> = keys.buttons.iter().map(|button| button.enabled).collect();
    assert_eq!(enabled, [false, false, true]);
}

#[test]
fn an_archived_agent_asks_for_nothing() {
    let mut away = agent(1, State::Waiting);
    away.archived = true;
    assert!(!away.asks() && away.active());
    let computers = [here(vec![away, agent(2, State::Waiting)])];
    let rows: Vec<Row> = entries(waiting(&computers), &Deaf);
    let titles: Vec<_> = rows.iter().map(|row| row.request.title.as_str()).collect();
    assert_eq!(titles, ["Agent 2"]);
}

#[test]
fn the_answers_of_an_agent_come_before_the_way_to_its_task() {
    let place = Place::Local(1);
    let looks = |wants| {
        let mut keys = Keys::<u64, u64>::new(true);
        keys.answers(&place, wants);
        keys.leads("Open task", Press::Devices);
        let buttons = keys.buttons.into_iter();
        let rows = buttons.map(|button| (button.words, button.look, button.leads));
        (rows.collect::<Vec<_>>(), keys.presses)
    };
    let row = |words: &str, look, leads| (words.to_owned(), look, leads);
    let (rows, presses) = looks(Some(Wants::Choice(vec!["New".into(), "Current".into()])));
    assert_eq!(
        rows,
        [
            row("New", Look::Primary, false),
            row("Current", Look::Outline, false),
            row("Open task", Look::Text, true),
        ]
    );
    assert_eq!(presses[1], Press::Say(place.clone(), Said::Choice(1)));
    let (rows, presses) = looks(Some(Wants::Decision));
    assert_eq!(
        (rows[0].0.as_str(), rows[1].0.as_str()),
        ("Approve", "Deny")
    );
    assert_eq!(presses[0], Press::Say(place.clone(), Said::Approve));
    let (rows, _) = looks(Some(Wants::Window));
    assert_eq!(rows, [row("Open task", Look::Primary, true)]);
}

/// The page shows only a part of it, so nothing on the page says yes.
#[test]
fn a_command_that_does_not_show_whole_opens_its_session_or_is_refused() {
    let place = Place::Local(1);
    let mut keys = Keys::<u64, u64>::new(false);
    keys.answers(&place, Some(Wants::Refusal));
    keys.leads("Open task", Press::Devices);
    let buttons = keys.buttons.iter();
    let buttons: Vec<_> = buttons
        .map(|button| (button.words.as_str(), button.look, button.enabled))
        .collect();
    assert_eq!(
        buttons,
        [
            ("Open session", Look::Primary, true),
            // Its computer is offline.
            ("Refuse", Look::Outline, false),
            ("Open task", Look::Text, true),
        ]
    );
    assert_eq!(
        keys.presses[..2],
        [Press::Agent(place.clone()), Press::Say(place, Said::Deny)]
    );

    /// Every agent waits with such a command.
    struct Part(Heard);
    impl Ears for Part {
        fn heard(&self, _: &Place) -> Option<&Heard> {
            Some(&self.0)
        }

        fn trouble(&self, _: &Place) -> Option<&str> {
            None
        }

        fn answered(&self, _: &Place) -> bool {
            false
        }
    }
    let ears = Part(Heard::part(
        "7".into(),
        "It wants to run a command.",
        Unseen::Hidden,
        true,
    ));
    let computers = [here(vec![
        agent(1, State::Waiting),
        agent(2, State::Waiting),
    ])];
    let rows = entries(
        Waiting {
            tasks: vec![task(10, Some(1), true)],
            ..waiting(&computers)
        },
        &ears,
    );
    let shown: Vec<Vec<&str>> = rows
        .iter()
        .map(|row| {
            assert!(row.request.text.contains(Unseen::Hidden.words()));
            words(row).into_iter().map(|(words, ..)| words).collect()
        })
        .collect();
    // An agent without a task has one way into its session.
    assert_eq!(
        shown,
        [
            vec!["Open session", "Refuse", "Open task"],
            vec!["Open session", "Refuse"],
        ]
    );
}

#[test]
fn a_letter_opens_where_it_came_from() {
    let of = |service| -> Row { of_letter(&letter(service)) };
    let entry = of(Service::Email);
    assert_eq!(entry.request.detail, "Maya Fixture · Work · By 3 PM");
    assert_eq!(
        words(&entry),
        [
            ("Open email", Look::Primary, true),
            ("Draft with Geni", Look::Quiet, true)
        ]
    );
    assert_eq!(entry.presses[0], Press::Letter("one"));
    let Press::Geni(ask) = &entry.presses[1] else {
        panic!("Geni was not asked");
    };
    assert_eq!(
        ask,
        "Draft a reply to “Friday release” from Maya Fixture in Email (Work)."
    );
    assert_eq!(words(&of(Service::Slack))[0].0, "Open Slack");
    assert_eq!(words(&of(Service::Jira))[0].0, "Open Jira");
    let nobody: Row = of_letter(&Letter {
        who: None,
        place: Some("WEB-218".into()),
        ..letter(Service::Jira)
    });
    assert_eq!(nobody.request.detail, "WEB-218 · Work · By 3 PM");
}

#[test]
fn an_account_problem_names_what_stopped() {
    let one: Row = of_problem(&problem(&[Service::Email], true));
    assert_eq!(one.request.title, "Work Email needs attention");
    assert_eq!(one.request.detail, "Codex · Work · Studio PC");
    assert_eq!(one.presses, [Press::Devices]);
    let all: Row = of_problem(&problem(&[Service::Email, Service::Calendar], true));
    assert_eq!(all.request.title, "Work agent is offline");
    assert_eq!(
        all.request.detail,
        "Codex · Work · Studio PC · Email · Calendar"
    );
    assert_eq!(words(&all), [("View device", Look::Primary, true)]);
    let signed_out: Row = of_problem(&problem(&[Service::Calendar], false));
    assert_eq!(words(&signed_out), [("Check agent", Look::Primary, true)]);
    assert_eq!(signed_out.presses, [Press::Accounts(Service::Calendar)]);
}

/// 9:15 in the morning in Berlin.
fn clock() -> Clock {
    Clock {
        now: 1_789_456_500,
        zone: chrono_tz::Europe::Berlin,
    }
}

#[test]
fn the_title_counts_what_waits() {
    assert_eq!(time_and_place(&clock()), "9:15 AM · Berlin");
    assert_eq!(title(0), "You’re all caught up");
    assert_eq!(title(1), "One thing needs you");
    assert_eq!(title(7), "7 things need you");
}
