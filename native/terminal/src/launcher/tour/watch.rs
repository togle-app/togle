//! What goes on while nobody is at the computer. All of it works on this
//! computer and without a Togle account.
use super::{
    Page, Tour,
    plans::known,
    sample::{Work, reply},
};
use eframe::egui::{Key, Modifiers};
use serde_json::{Value, json};
use togle_session::{Service, reading, service_agents::Candidate};

const AWAY: &str = "Keep checking while my laptop is closed";

const APP: &str = "northstar/storefront";
/// The ticket for the checks of the paired computer.
const TICKET: u64 = 61;

#[derive(Default)]
pub struct State {
    /// The paired computer reads mail, and its last check was long ago.
    pub paired: bool,
    /// Nobody reaches that computer.
    pub gone: bool,
}

/// What the host offers for GitHub: the MCP connection of the agent, or the
/// GitHub CLI of this computer.
fn github(now: i64, change: &Value) -> Option<Value> {
    if !change.is_null() {
        return reply(
            "service_agent",
            json!({"result": "accepted", "data": change}),
        );
    }
    let name = "Work · Codex";
    let choice = |letter: &str, name: &str, github: Option<&str>| {
        json!({
            "key": letter.repeat(64), "offer": letter.repeat(64), "name": name,
            "remaining": 80, "ready": true, "state": "available", "github": github,
        })
    };
    let choices = [
        choice("a", name, None),
        choice("b", &Candidate::through_github(name, APP), Some(APP)),
    ];
    let report = json!({
        "service": "github", "issued": now, "folder": "storefront",
        "timezone": "Europe/Berlin", "reading": false, "choices": choices,
        "tools": reading::tools(Service::Github), "cli": "ready",
    });
    reply(
        "service_agent",
        json!({"result": "options", "data": report}),
    )
}

/// Comes before the answers that all areas share.
pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    let now = work.now;
    if name == "service_agent" && action["request"]["service"] == "github" {
        return github(now, &action["request"]["confirm"]["change"]);
    }
    if !work.watch.paired {
        return None;
    }
    let ticket = action["ticket"].as_u64();
    match name {
        "start_device_read" | "start_paired_service" if work.watch.gone => {
            reply("error", json!("The computer does not answer."))
        }
        "device_read" if ticket == Some(1) => reply(
            "paired_sessions",
            json!({
                "sessions": [], "can_setup": true, "can_usage": true, "geni_sessions": true,
                "services": {"inbox": 0, "calendar": false},
            }),
        ),
        "start_paired_service" => reply("device_read_ticket", json!(TICKET)),
        "device_read" if ticket == Some(TICKET) => {
            let check = json!({
                "source": "Email · Ops", "service": "email", "state": "finished",
                "checked_at": now - 9000, "enabled": true, "next_at": now - 7200,
                "partial": false, "job": 5, "held": true,
            });
            let inbox = json!({"checks": [check], "items": [], "agents": []});
            let report = json!({"page": "inbox", "data": inbox});
            reply(
                "paired_service",
                json!({
                    "device": "vega", "scope": "work",
                    "response": {"operation": "list", "data": {"report": report, "preparation": false}},
                }),
            )
        }
        _ => None,
    }
}

/// Someone chooses GitHub CLI for a check. Nothing is chosen before that, and
/// the form says what the agent gets.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_chooses_github_cli_for_a_check() {
    const MCP: &str = "MCP connection of this agent";
    const CLI: &str = "GitHub CLI on this computer · northstar/storefront";
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    tour.open(Page::Inbox);
    tour.window.inbox.configure(Service::Email);
    tour.see("Add connection");
    tour.press("Agent: ");
    tour.press("Codex · Work");
    tour.see("Email tools: search_threads");
    assert_eq!(tour.count("Source: "), 0);
    tour.picture("watch-connect-email");
    tour.press_only("GitHub");
    tour.see("GitHub tools: get_me");
    tour.see(MCP);
    assert_eq!(tour.count(CLI), 0);
    tour.press("Source: ");
    tour.see(CLI);
    tour.press(CLI);
    tour.see("The agent gets the answers as text and no tools.");
    assert_eq!(tour.count("GitHub tools:"), 0);
    tour.picture("watch-connect-github");
    let confirmed = |tour: &Tour| {
        let asked = tour.host.asked("service_agent").into_iter();
        asked
            .filter(|one| one.contains("confirm"))
            .collect::<Vec<_>>()
    };
    assert!(confirmed(&tour).is_empty());
    tour.press("Connect and check");
    tour.see("GitHub is connected. The first check runs now.");
    let asked = confirmed(&tour);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains(&"b".repeat(64)) && asked[0].contains("check_once"));
    assert!(tour.host.asked("connect_service").is_empty());
}

/// SRC-02. A paired computer missed a check, and then nobody reaches it.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_says_that_a_paired_computer_is_offline() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.host.work.lock().unwrap().watch.paired = true;
    tour.rest(1.5);
    tour.open(Page::Inbox);
    tour.press("Check status");
    tour.see("Ops · VEGA");
    tour.see("Overdue");
    tour.picture("watch-paired-overdue");
    tour.press("Close dialog");
    tour.window.open_overview(&tour.ctx, true);
    tour.see("VEGA · Check overdue");
    tour.picture("watch-today-overdue");
    tour.press("Close dialog");
    tour.host.work.lock().unwrap().watch.gone = true;
    // The last answer counts for 20 seconds.
    tour.rest(24.);
    tour.press("Check status");
    tour.see("Ops · VEGA Email check status.");
    let offline = |text: &String| text.starts_with("Ops · VEGA") && text.ends_with("Offline");
    assert!(tour.texts().iter().any(offline), "{:#?}", tour.texts());
    tour.picture("watch-offline-list");
    tour.press("Ops · VEGA Email");
    tour.see("VEGA is offline. The latest status isn’t verified. The report from");
    tour.see("Reconnect the original computer to check this source.");
    tour.picture("watch-offline");
    tour.press("Close dialog");
    tour.window.open_overview(&tour.ctx, true);
    tour.see("VEGA · Offline");
    tour.picture("watch-today-offline");
}

/// Someone asks for checks while the computer sleeps. The window says what is
/// true for every account, offers nothing to buy and starts nothing.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_says_that_a_sleeping_computer_checks_nothing() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    for (account, look) in [
        (json!({"standing": "signed_out"}), "watch-asleep-guest"),
        (
            known(&json!({}), &["hosted_monitoring"]),
            "watch-asleep-pro",
        ),
    ] {
        tour.has(account);
        tour.open(Page::Today);
        tour.window.today.draft = AWAY.into();
        tour.rest(0.3);
        tour.press("Submit to Geni");
        tour.see("can’t check anything while it sleeps");
        tour.see("When it wakes up");
        tour.picture(look);
        for words in ["Togle Pro", "waitlist", "osted", "monitor"] {
            assert_eq!(tour.count(words), 0, "{words}");
        }
        for name in ["ask_geni_workspace", "save_scheduled_job", "save_task"] {
            let asked = tour.host.asked(name);
            assert!(asked.is_empty(), "{asked:?}");
        }
        tour.press("View schedules");
        assert!(tour.window.page == Page::Tasks);
        tour.window.geni.open = false;
        tour.rest(0.5);
    }
}

/// PLN guest. A computer without a Togle account runs its schedules.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_schedules_without_a_togle_account() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let alone = json!({
        "available": true, "name": "My computer", "busy": false, "email": null,
        "paired": false, "membership_saved": false, "notice": null,
    });
    tour.host.work.lock().unwrap().settings.set_devices(alone);
    tour.has(json!({"standing": "signed_out"}));
    tour.rest(1.5);
    tour.open(Page::Tasks);
    tour.press("Scheduled");
    tour.window.geni.open = true;
    tour.rest(1.);
    tour.window.geni.keep_words("Check staging in 1 minute");
    tour.rest(0.3);
    tour.key(Key::Enter, Modifiers::NONE);
    tour.see("View schedule");
    let asked = tour.host.asked("save_scheduled_job");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("Check staging"), "{asked:?}");
    tour.picture("watch-guest-schedule");
    for words in ["Togle Pro", "waitlist", "Sign in"] {
        assert_eq!(tour.count(words), 0, "{words}");
    }
}

/// SRC-02. The computer slept through one check, and the tool of another one
/// had no access. Both keep their last report and say that it is old. A check
/// that runs after all settles it.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_says_which_status_nobody_verified() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let now = tour.host.work.lock().unwrap().now;
    let change = |tour: &mut Tour, edit: &dyn Fn(&mut Vec<Value>)| {
        let mut work = tour.host.work.lock().unwrap();
        let mut jobs = work.jobs();
        edit(jobs["jobs"].as_array_mut().unwrap());
        work.changes.jobs = Some(jobs);
    };
    let github = |jobs: &mut Vec<Value>| {
        let check = &mut jobs[2];
        check["schedule"]["title"] = json!("GitHub · Work");
        check["schedule"]["service"] = json!("github");
        check["latest"]["state"] = json!("failed");
        check["latest"]["notice"] = json!("Check the MCP sign-in for this profile");
    };
    change(&mut tour, &|jobs| {
        jobs[0]["next_at"] = json!(now - 7200);
        jobs[0]["latest"]["at"] = json!(now - 9000);
        github(jobs);
    });
    tour.rest(1.5);
    tour.open(Page::Inbox);
    tour.press("Check status");
    tour.see("Overdue");
    tour.see("Last check failed");
    tour.picture("watch-late-list");
    tour.press("Work · Studio PC GitHub");
    tour.see("The check failed. The latest status isn’t verified. The report from");
    tour.picture("watch-late-access");
    // The same check through GitHub CLI says what was in the way.
    let trouble = "GitHub can’t be reached from this computer.";
    {
        let mut work = tour.host.work.lock().unwrap();
        let mut jobs = work.changes.jobs.take().unwrap();
        jobs["jobs"][2]["latest"]["notice"] = json!(trouble);
        jobs["github"] = json!({"23": {"repository": APP, "trouble": "offline"}});
        work.changes.jobs = Some(jobs);
    }
    tour.see("GitHub CLI · northstar/storefront");
    tour.see("GitHub can’t be reached from Studio PC. The latest status isn’t verified.");
    tour.picture("watch-late-github");
    tour.press("All Inbox sources");
    tour.press("Work · Studio PC Email");
    tour.see("The check is overdue. The latest status isn’t verified. The report from");
    tour.picture("watch-late-overdue");
    for words in ["Togle Pro", "waitlist", "osted"] {
        assert_eq!(tour.count(words), 0, "{words}");
    }
    // The host ran the missed check once and moved on to the next time.
    change(&mut tour, &|jobs| {
        jobs[0]["latest"] = json!({
            "id": 211, "at": now, "state": "finished", "session": null, "notice": null,
        });
        github(jobs);
    });
    tour.rest(1.5);
    assert_eq!(tour.count("The check is overdue"), 0);
    tour.picture("watch-late-settled");
}
