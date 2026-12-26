use super::{Assignments, Part, source_name};
use crate::services::{
    InboxView, ServicePanel,
    group::Known,
    tests::{known, report, source},
};
use std::time::Instant;
use togle_session::{
    InboxItem, JobRun, JobState, Service, ServiceRows,
    group_reports::{CheckStatus, Page, ProjectInbox, Report},
};

pub(in crate::services) fn item(title: &str) -> InboxItem {
    InboxItem {
        title: title.into(),
        next: format!("Next for {title}"),
        ..InboxItem::default()
    }
}

pub(in crate::services) fn found_by(
    inbox: &mut InboxView,
    job: u64,
    at: i64,
    items: Vec<InboxItem>,
) {
    let mut cached = report(job, 1, at, "");
    cached.report.as_mut().unwrap().rows = ServiceRows::Inbox { items };
    inbox.reports.insert(job, cached);
}

pub(in crate::services) fn panel() -> ServicePanel {
    let mut email = source(3, Service::Email);
    email.schedule.title = "Email · Work · Codex".into();
    let mut slack = source(4, Service::Slack);
    slack.schedule.title = "Slack · Work · Claude Code".into();
    slack.schedule.profile = "claude:work".into();
    ServicePanel {
        jobs: Some(known(vec![email, slack, source(5, Service::Calendar)])),
        ..Default::default()
    }
}

pub(in crate::services) fn share(panel: &mut ServicePanel, inbox: serde_json::Value) {
    let inbox: ProjectInbox = serde_json::from_value(inbox).unwrap();
    let now = Instant::now();
    let feed = &mut panel.group.feed;
    feed.open(Page::Inbox, &[("vps".into(), "VEGA".into())]);
    assert!(feed.received("vps", Some(Report::Inbox(inbox)), false, now));
}

fn titles(panel: &ServicePanel) -> Vec<(Part, String)> {
    let found = panel.found().into_iter();
    found
        .map(|found| (found.part, found.title.to_owned()))
        .collect()
}

#[test]
fn what_asks_for_something_comes_first_on_the_page_and_on_today() {
    let mut panel = panel();
    let mail = vec![
        item("News"),
        InboxItem {
            draft: Some("Thanks!".into()),
            ..item("Reply")
        },
        InboxItem {
            handled: true,
            urgent: true,
            ..item("Done")
        },
    ];
    found_by(&mut panel.inbox, 3, 200, mail);
    let chat = vec![
        InboxItem {
            due: Some("Friday".into()),
            sender: Some("Sofia".into()),
            ..item("Deadline")
        },
        InboxItem {
            urgent: true,
            ..item("Outage")
        },
    ];
    found_by(&mut panel.inbox, 4, 100, chat);
    let shared = serde_json::json!({"items": [
        {"title": "Shared", "source": "Jira · Home", "next": "Look", "urgent": true, "checked_at": 150},
        {"title": "Calm", "source": "Inbox helper", "next": "Read", "urgent": false, "checked_at": 300},
        {"title": "Calm", "source": "Inbox helper", "next": "Read", "urgent": false, "checked_at": 300},
    ], "checks": [
        {"source": "Inbox helper", "service": "github", "state": "finished", "checked_at": 300,
         "enabled": true, "next_at": null, "partial": false},
    ]});
    share(&mut panel, shared);

    let order = [
        (Part::Turn, "Shared"),
        (Part::Turn, "Outage"),
        (Part::Turn, "Reply"),
        (Part::Turn, "Deadline"),
        (Part::Know, "Calm"),
        (Part::Know, "Calm"),
        (Part::Know, "News"),
        (Part::Handled, "Done"),
    ];
    assert_eq!(
        titles(&panel),
        order.map(|(part, title)| (part, title.into()))
    );

    let letters = panel.your_turn();
    let shown: Vec<_> = letters.iter().map(|letter| letter.title.as_str()).collect();
    assert_eq!(shown, ["Shared", "Outage", "Reply", "Deadline"]);
    let last = &letters[3];
    assert_eq!(last.who.as_deref(), Some("Sofia"));
    assert_eq!(last.due.as_deref(), Some("By Friday"));
    assert_eq!(
        (last.account.as_str(), last.service),
        ("Work", Service::Slack)
    );
    assert_eq!(last.text, "Next for Deadline");
    assert_eq!(
        (letters[0].account.as_str(), letters[0].service),
        ("Home", Service::Jira)
    );

    let found = panel.found();
    assert_eq!(
        found[4].service,
        Some(Service::Github),
        "its check names it"
    );
    let keys: std::collections::BTreeSet<_> = found.iter().map(|row| &row.key.0).collect();
    assert_eq!(keys.len(), found.len(), "every update has a key of its own");
}

#[test]
fn a_check_that_brought_nothing_says_why_and_what_helps() {
    let mut panel = panel();
    let mut run = |job: usize, state, notice: Option<&str>| {
        panel.jobs.as_mut().unwrap().jobs[job].latest = Some(JobRun {
            id: 9,
            at: 0,
            state,
            session: None,
            notice: notice.map(str::to_owned),
        });
    };
    run(
        0,
        JobState::Failed,
        Some("Check the MCP sign-in for this profile"),
    );
    run(
        1,
        JobState::Skipped,
        Some("The scheduled time passed while the host was away."),
    );
    run(2, JobState::Interrupted, None);
    panel.here = Some("Studio PC".into());
    let problems = panel.account_problems();
    let said: Vec<_> = problems
        .iter()
        .map(|problem| {
            let of = (problem.account.as_str(), problem.agent.as_str());
            (of, problem.services[0], problem.text.as_str())
        })
        .collect();
    let again = "Check again to see what is new.";
    assert_eq!(
        said,
        [
            (
                ("Work", "Codex"),
                Service::Email,
                "Check the MCP sign-in for this profile."
            ),
            (
                ("Work", "Claude Code"),
                Service::Slack,
                &*format!("The scheduled time passed while the host was away. {again}")
            ),
            (
                ("Calendar", "Codex"),
                Service::Calendar,
                &*format!("The last check was interrupted. {again}")
            ),
        ]
    );
    assert!(
        problems
            .iter()
            .all(|row| row.host == "Studio PC" && !row.offline)
    );
    panel.jobs.as_mut().unwrap().jobs[0]
        .latest
        .as_mut()
        .unwrap()
        .state = JobState::Working;
    assert_eq!(
        panel.account_problems().len(),
        2,
        "a check that runs may repair it"
    );
}

#[test]
fn an_offline_computer_is_one_problem_for_each_account() {
    let mut panel = ServicePanel::default();
    let check = |source: &str, service, state| CheckStatus {
        source: source.into(),
        service,
        state: Some(state),
        checked_at: Some(100),
        enabled: true,
        next_at: None,
        partial: false,
        assignment: 0,
        job: None,
        paused: false,
        github: None,
        held: true,
    };
    let checks = vec![
        check("Email · Work", Service::Email, JobState::Finished),
        check("Slack · Work", Service::Slack, JobState::Failed),
        check("Email · Home", Service::Email, JobState::Finished),
    ];
    let known = |away| Known {
        name: "VEGA".into(),
        checks: checks.clone(),
        away,
        scope: "scope".into(),
    };
    panel.group.known.insert("vps".into(), known(true));
    let problems = panel.account_problems();
    let of: Vec<_> = problems
        .iter()
        .map(|problem| (problem.account.as_str(), &problem.services[..]))
        .collect();
    assert_eq!(
        of,
        [
            ("Home", &[Service::Email][..]),
            ("Work", &[Service::Email, Service::Slack][..]),
        ]
    );
    assert!(problems.iter().all(|row| row.offline && row.host == "VEGA"));
    assert_ne!(problems[0].job, problems[1].job);

    panel.group.known.insert("vps".into(), known(false));
    let problems = panel.account_problems();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].services, [Service::Slack]);
    assert!(!problems[0].offline && problems[0].text.contains("on VEGA"));
}

/// MCP-05. A paired computer says when another agent took a source over.
#[test]
fn a_pin_belongs_to_the_agent_that_found_the_message() {
    let now = |times| {
        let names = [("pc/Email · Work", times), ("pc/Email · Work/2", 0)];
        Assignments(names.map(|(name, times)| (name.to_owned(), times)).into())
    };
    let key = |times| format!("{}/letter", source_name("pc", "Email · Work", times));
    assert_eq!(key(0), "pc/Email · Work/letter");
    for (times, kept) in [(0, [true, false]), (1, [false, true]), (2, [false, false])] {
        let have = [0, 1].map(|found| now(times).have(&key(found)));
        assert_eq!(have, kept, "{times}");
    }
    // Another source, and a computer that has not said anything.
    assert!(now(1).have("pc/Email · Work/2/letter"));
    assert!(now(1).have("other/Email · Work/letter") && now(1).have("21/letter"));
}
