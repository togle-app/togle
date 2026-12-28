//! The account agent of a check: from the line that says a check failed, the
//! view that has nothing, the answer of Geni and the details of a good check to
//! its terminal, and back again.
use super::{Page, Tour, tasks::AGENT};
use eframe::egui::{
    Event,
    accesskit::{Action, ActionRequest, Node, Rect, Role},
};
use serde_json::{Value, json};
use togle_native_terminal::pages::accounts::Area;

const NO_SERVER: &str = "Togle couldn’t identify an MCP server for mail in this profile’s Codex settings. Review the profile’s MCP servers.";

fn check(id: u64, service: &str, account: &str, failed: bool, now: i64) -> Value {
    let label = match service {
        "email" => "Email",
        "slack" => "Slack",
        _ => "Calendar",
    };
    let profile = format!("codex-{}", account.to_lowercase());
    let state = if failed { "failed" } else { "finished" };
    let notice = failed.then(|| match service {
        "calendar" => NO_SERVER.replace("for mail in", "for calendars in"),
        _ => NO_SERVER.to_owned(),
    });
    json!({
        "id": id, "version": 1, "enabled": false, "next_at": null,
        "schedule": {
            "title": format!("{label} · {account}"), "instructions": "", "profile": profile,
            "folder": "/fixture", "first_day": "2026-09-01", "time": "08:00",
            "timezone": "Europe/Berlin", "repeat": "weekdays", "service": service,
        },
        "latest": {"id": id * 10, "at": now - 900, "state": state, "session": null, "notice": notice},
    })
}

impl Tour {
    /// These are the only checks of the computer, each with a conversation
    /// that Togle keeps.
    fn checks(&mut self, rows: &[(u64, &str, &str, bool)]) {
        let mut work = self.host.work.lock().unwrap();
        let now = work.now;
        work.settings.account_terminals = rows.iter().map(|row| row.0).collect();
        let rows = rows.iter();
        let rows =
            rows.map(|&(id, service, account, failed)| check(id, service, account, failed, now));
        work.settings.checks = Some(rows.collect());
    }

    fn change_check(&mut self, id: u64, change: impl FnOnce(&mut Value)) {
        let mut work = self.host.work.lock().unwrap();
        let mut rows = work.settings.checks.iter_mut().flatten();
        change(rows.find(|row| row["id"] == id).unwrap());
    }

    /// Waits for this many presses to reach the account agents, and returns
    /// the last one. Togle starts no session for them and types nothing.
    #[track_caller]
    fn opened(&mut self, count: usize) -> String {
        self.until("the account agent is asked for", |tour| {
            tour.host.asked("open_account_agent").len() >= count
        });
        self.rest(1.);
        let asked = self.host.asked("open_account_agent");
        assert_eq!(asked.len(), count, "{asked:?}");
        assert!(self.host.asked("launch_profile").is_empty());
        assert!(!self.host.names().iter().any(|name| name == "input"));
        asked.last().unwrap().clone()
    }

    /// The account agent of this check is in front.
    #[track_caller]
    fn agent_in_front(&mut self, job: u64, check: &str) {
        self.see(&format!("This is the agent for {check}."));
        assert!(self.window.page == Page::Agents);
        assert_eq!(self.window.desk.shown(), Some(AGENT + job));
        // Sessions does not list it.
        assert!(self.window.sessions.iter().all(|row| !row.account_agent));
    }

    /// No account agent is in front, and no line speaks of one.
    #[track_caller]
    fn left_the_agent(&mut self) {
        self.rest(1.5);
        assert_eq!(
            self.count("This is the agent for"),
            0,
            "{:#?}",
            self.texts()
        );
        assert!(self.window.desk.shown().is_none_or(|id| id < AGENT));
    }

    /// Someone chooses a session of this computer in the list.
    #[track_caller]
    fn choose(&mut self, title: &str, id: u64) {
        self.press(title);
        self.until("the session is in front", |tour| {
            tour.window.desk.shown() == Some(id) && !tour.window.paired.in_use()
        });
    }

    /// The first node on the side of the panel that passes.
    #[track_caller]
    fn in_panel(&mut self, what: &str, so: impl Fn(&Node) -> bool, action: Action) {
        self.rest(0.5);
        let right = |node: &Node| node.bounds().is_some_and(|bounds| bounds.x0 > 700.);
        let mut nodes = self.nodes.iter();
        let found = nodes.find(|(_, node)| so(node) && right(node));
        let Some(target) = found.map(|(id, _)| *id) else {
            panic!("no {what} in the panel: {:#?}", self.texts());
        };
        self.frame(vec![Event::AccessKitActionRequest(ActionRequest {
            action,
            target,
            data: None,
        })]);
        self.rest(0.4);
    }
}

impl Tour {
    /// Where the first node with these words stands.
    #[track_caller]
    fn place(&self, words: &str) -> Rect {
        let said = |node: &Node| {
            let said = node.label().or_else(|| node.value());
            said.is_some_and(|said| said.starts_with(words))
        };
        let mut nodes = self.nodes.iter();
        let found = nodes.find(|(_, node)| said(node) && node.bounds().is_some());
        let Some((_, node)) = found else {
            panic!("“{words}” has no place: {:#?}", self.texts());
        };
        node.bounds().unwrap()
    }
}

/// Email and Calendar of Personal failed, and nothing else reads them. The view
/// with nothing in it leads to the account agent and back, shows how the check
/// ran and runs it again.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_leads_from_a_failed_check_to_its_agent_and_back() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.checks(&[
        (25, "email", "Personal", true),
        (26, "calendar", "Personal", true),
    ]);
    tour.rest(1.5);
    tour.open(Page::Inbox);
    tour.see("Inbox unavailable");
    tour.see("This check ran in the background. Where Togle keeps its conversation");
    tour.see("couldn’t identify an MCP server for mail");
    tour.picture("recover-unavailable");
    let email = "Open terminal for Personal · Email";
    tour.press(email);
    let asked = tour.opened(1);
    assert!(asked.contains(r#""job":25"#), "{asked}");
    tour.agent_in_front(25, "Personal · Email");
    tour.picture("recover-terminal");
    tour.press("Back to Inbox");
    assert!(tour.window.page == Page::Inbox);
    tour.see("Inbox unavailable");
    tour.left_the_agent();
    // The same agent again.
    tour.press(email);
    tour.opened(2);
    tour.agent_in_front(25, "Personal · Email");
    tour.press("Back to Inbox");

    tour.press("Details of Personal · Email");
    tour.see("Codex · Personal");
    tour.see("Plugins and project settings are off.");
    tour.picture("recover-details");
    tour.press("Close dialog");
    assert!(tour.host.asked("run_scheduled_job").is_empty());

    tour.press("Retry the check of Personal · Email");
    tour.see("Checking…");
    let asked = tour.host.asked("run_scheduled_job");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains(r#""id":25"#), "{asked:?}");
    let busy = "The service was temporarily unavailable";
    tour.change_check(25, |row| {
        row["latest"]["state"] = json!("failed");
        row["latest"]["notice"] = json!(busy);
    });
    tour.see(busy);

    // The week says which calendar is missing, and "Details" says why.
    tour.open(Page::Meetings);
    tour.see("Personal availability is missing");
    tour.picture("recover-calendar");
    tour.press("Details of Personal · Calendar");
    tour.see("couldn’t identify an MCP server for calendars");
    tour.picture("recover-calendar-details");
    tour.press("Close dialog");
    tour.press("Open terminal for Personal · Calendar");
    let asked = tour.opened(3);
    assert!(asked.contains(r#""job":26"#), "{asked}");
    tour.agent_in_front(26, "Personal · Calendar");
    tour.press("Back to Calendar");
    assert!(tour.window.page == Page::Meetings);

    // A profile that left this computer gets no terminal, and the page stays.
    tour.change_check(25, |row| {
        row["schedule"]["profile"] = json!("codex-gone");
        row["version"] = json!(2);
    });
    tour.open(Page::Inbox);
    tour.rest(1.5);
    tour.press(email);
    tour.see("The CLI profile of this check is gone from this computer");
    assert!(tour.window.page == Page::Inbox);
    tour.opened(3);
    tour.picture("recover-gone");
}

/// Email of both accounts failed while Slack works. Geni answers from what it
/// has and offers both, and the conversation and draft are there on the way back.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_comes_back_from_a_terminal_to_the_answer_and_draft() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.checks(&[
        (21, "email", "Work", true),
        (22, "slack", "Work", false),
        (25, "email", "Personal", true),
    ]);
    tour.rest(1.5);
    tour.open(Page::Inbox);
    tour.see("Personal · Email · Togle couldn’t identify an MCP server for mail");
    tour.picture("recover-warning");
    let ctx = tour.ctx.clone();
    tour.window.manage(&ctx, Area::Inbox);
    tour.rest(1.);
    tour.press("What needs a reply?");
    tour.see("Partial results");
    let field = |node: &Node| matches!(node.role(), Role::TextInput | Role::MultilineTextInput);
    tour.in_panel("box", field, Action::Focus);
    tour.frame(vec![Event::Text("And the older ones?".to_owned())]);
    tour.see("And the older ones?");
    tour.picture("recover-answer");
    let named = |name: &'static str| {
        move |node: &Node| node.supports_action(Action::Click) && node.label() == Some(name)
    };
    let work = "Open terminal for Work · Email";
    assert!(tour.count(work) > 0, "{:#?}", tour.texts());
    let personal = "Open terminal for Personal · Email";
    tour.in_panel(personal, named(personal), Action::Click);
    let asked = tour.opened(1);
    assert!(asked.contains(r#""job":25"#), "{asked}");
    tour.agent_in_front(25, "Personal · Email");
    tour.press("Back to conversation");
    assert!(tour.window.page == Page::Inbox);
    assert!(tour.window.geni.open);
    tour.see("And the older ones?");
    tour.see("Partial results");
}

/// The line under an account agent and its buttons stay inside a narrow window.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_keeps_the_line_of_an_account_agent_in_a_narrow_window() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.checks(&[(25, "email", "Personal", true)]);
    tour.rest(1.5);
    tour.open(Page::Inbox);
    tour.press("Open terminal for Personal · Email");
    tour.opened(1);
    tour.agent_in_front(25, "Personal · Email");
    let line = "This is the agent for Personal · Email.";
    let wide = tour.place("Back to Inbox").height();
    for width in [700., 400.] {
        tour.size.x = width;
        tour.rest(1.);
        tour.picture(&format!("recover-agent-{width}"));
        for words in [line, "Back to Inbox", "Details"] {
            let at = tour.place(words);
            assert!(at.x0 >= 0. && at.x1 <= f64::from(width), "{words} {at:?}");
        }
        // A button that was squeezed breaks its words and grows.
        let back = tour.place("Back to Inbox").height();
        assert!(back <= wide + 1., "{width}: {back} {wide}");
    }
}

/// The line of an account agent stands under it and under nothing else: not a
/// session of the same profile and not one of another computer.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_keeps_an_account_agent_out_of_sessions() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.checks(&[(21, "email", "Work", true), (25, "email", "Personal", true)]);
    tour.rest(1.5);
    tour.open(Page::Inbox);
    tour.press("Open terminal for Work · Email");
    tour.opened(1);
    tour.agent_in_front(21, "Work · Email");
    for (title, id) in [("Storefront", 11), ("Welcome screen", 12)] {
        tour.choose(title, id);
        tour.left_the_agent();
        assert_eq!(tour.count("Back to Inbox"), 0, "{:#?}", tour.texts());
    }
    tour.press("Release notes");
    tour.until("the other computer is in front", |tour| {
        tour.window.paired.in_use()
    });
    tour.rest(1.5);
    assert_eq!(
        tour.count("This is the agent for"),
        0,
        "{:#?}",
        tour.texts()
    );
    tour.picture("recover-other-computer");

    tour.open(Page::Inbox);
    tour.press("Open terminal for Personal · Email");
    tour.opened(2);
    tour.agent_in_front(25, "Personal · Email");
}

/// A slow answer is said, a second press is the same one, and someone who went
/// on stays where they are.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_waits_for_a_slow_account_agent() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.checks(&[(25, "email", "Personal", true)]);
    tour.rest(1.5);
    tour.open(Page::Agents);
    tour.choose("Storefront", 11);
    tour.host.work.lock().unwrap().changes.holds_start = true;
    tour.open(Page::Inbox);
    let email = "Open terminal for Personal · Email";
    tour.press(email);
    tour.see("Opening the terminal for Personal · Email.");
    tour.picture("recover-pending");
    tour.press(email);
    tour.open(Page::Meetings);
    tour.host.work.lock().unwrap().changes.holds_start = false;
    tour.opened(1);
    assert!(tour.window.page == Page::Meetings);
    assert_eq!(tour.window.desk.shown(), Some(11));
    assert_eq!(
        tour.count("This is the agent for"),
        0,
        "{:#?}",
        tour.texts()
    );
    tour.open(Page::Inbox);
    tour.press(email);
    tour.opened(2);
    tour.agent_in_front(25, "Personal · Email");
}

/// A refusal, a conversation that can't open and a check without one each say
/// so, and nothing else starts.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_says_why_no_terminal_opens() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.checks(&[(25, "email", "Personal", true)]);
    tour.rest(1.5);
    let refused = "A check of this account is running. Open the terminal when it ends.";
    tour.host.work.lock().unwrap().changes.refuses_start = Some(refused);
    tour.open(Page::Inbox);
    let email = "Open terminal for Personal · Email";
    tour.press(email);
    tour.opened(1);
    tour.see(refused);
    assert!(tour.window.page == Page::Inbox);
    tour.picture("recover-refused");

    let mut work = tour.host.work.lock().unwrap();
    work.changes.refuses_start = None;
    work.changes.agents_gone = true;
    drop(work);
    tour.press(email);
    tour.opened(2);
    tour.see("Togle can’t open the saved conversation of this account agent again.");
    assert!(tour.window.page == Page::Inbox);
    tour.picture("recover-conversation-gone");
    tour.press("Start again");
    let asked = tour.opened(3);
    assert!(asked.contains(r#""again":true"#), "{asked}");
    tour.agent_in_front(25, "Personal · Email");
    tour.press("Back to Inbox");

    tour.host.work.lock().unwrap().changes.no_conversation = true;
    tour.press(email);
    tour.opened(4);
    tour.see("There is no conversation to open for this check.");
    tour.see("Codex · Personal");
    assert!(tour.window.page == Page::Inbox);
    tour.left_the_agent();
    tour.picture("recover-no-conversation");
}

/// A good check with nothing to show still leads to its agent, from "Check
/// status" and the source.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_opens_the_agent_of_a_good_check_from_its_details() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.checks(&[(25, "email", "Personal", false)]);
    tour.host.work.lock().unwrap().settings.account_terminals = vec![25];
    tour.rest(1.5);
    tour.open(Page::Inbox);
    let source = "Personal · Studio PC Email";
    tour.press("Check status");
    tour.press(source);
    tour.see("Open terminal");
    tour.picture("recover-good-details");
    tour.press("Open terminal");
    let asked = tour.opened(1);
    assert!(asked.contains(r#""job":25"#), "{asked}");
    tour.agent_in_front(25, "Personal · Email");
    tour.press("Back to Inbox");
    assert!(tour.window.page == Page::Inbox);

    // A check of which Togle keeps no conversation says so instead.
    tour.host
        .work
        .lock()
        .unwrap()
        .settings
        .account_terminals
        .clear();
    tour.rest(3.);
    tour.press("Check status");
    tour.press(source);
    tour.see("There is no conversation to open for this check.");
    assert_eq!(tour.count("Open terminal"), 0, "{:#?}", tour.texts());
}

/// A check waits until the person picks the mailbox. Nothing reads as
/// unavailable, and no terminal is offered where Togle keeps no conversation.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_asks_which_mailbox_to_check() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.checks(&[(25, "email", "Personal", true)]);
    let choice = |key: &str, name: &str| json!({"key": key, "name": name});
    let link = json!({"state": "choose", "offer": "shown", "choices": [
        choice("first", "ada@example.org"), choice("second", "bo@example.org"),
    ]});
    let mut work = tour.host.work.lock().unwrap();
    work.settings.account_terminals.clear();
    work.settings.source_links.insert("25".into(), link);
    drop(work);
    tour.rest(1.5);
    tour.open(Page::Inbox);
    tour.see("Choose a mailbox");
    tour.see("Pick one to run the check.");
    tour.see("Personal · Email · Choose a mailbox");
    tour.see("Use ada@example.org");
    assert_eq!(tour.count("Inbox unavailable"), 0, "{:#?}", tour.texts());
    assert_eq!(tour.count("Open terminal"), 0, "{:#?}", tour.texts());
    tour.picture("recover-choose-mailbox");
}

/// A host from before an update has no account agent. The window says where to
/// finish the update and starts nothing else.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_asks_an_older_host_for_no_terminal() {
    let mut work = super::sample::Work::new();
    work.older_host = true;
    let Some(mut tour) = Tour::beside(work) else {
        return;
    };
    tour.checks(&[(25, "email", "Personal", true)]);
    tour.rest(1.5);
    tour.open(Page::Inbox);
    let words = "Finish the Togle update to use the account terminal. See Settings → Updates.";
    tour.see(words);
    tour.picture("recover-older-host");
    assert_eq!(tour.count("Open terminal"), 0, "{:#?}", tour.texts());
    assert!(tour.host.asked("open_account_agent").is_empty());
    assert!(tour.host.asked("launch_profile").is_empty());

    tour.change_check(25, |row| row["latest"]["state"] = json!("finished"));
    tour.rest(3.);
    tour.press("Check status");
    tour.press("Personal · Studio PC Email");
    tour.see(words);
    assert_eq!(tour.count("Open terminal"), 0, "{:#?}", tour.texts());
}
