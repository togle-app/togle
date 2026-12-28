//! A check that did not reach its account: from the line that says so, the view
//! that has nothing and the answer of Geni to its terminal, and back again.
use super::{Page, Tour};
use eframe::egui::{
    Event,
    accesskit::{Action, ActionRequest, Node, Rect, Role},
};
use serde_json::{Value, json};
use togle_native_terminal::pages::accounts::Area;

const NO_SERVER: &str = "Togle couldn’t identify an MCP server for mail in this profile’s Codex settings. A check leaves Codex apps off, so a Gmail app can work in a Codex terminal and still be missing here. Review the profile’s MCP servers.";

fn check(id: u64, service: &str, account: &str, failed: bool, now: i64) -> Value {
    let label = match service {
        "email" => "Email",
        "slack" => "Slack",
        _ => "Calendar",
    };
    let profile = format!("codex-{}", account.to_lowercase());
    let state = if failed { "failed" } else { "finished" };
    let calendars = || {
        let words = NO_SERVER.replace("for mail in", "for calendars in");
        words.replace("Gmail", "Google Calendar")
    };
    let notice = failed.then(|| match service {
        "calendar" => calendars(),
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
    /// These are the only checks of the computer.
    fn checks(&mut self, rows: &[(u64, &str, &str, bool)]) {
        let mut work = self.host.work.lock().unwrap();
        let now = work.now;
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

    /// Waits for this many new sessions, and returns what started the last.
    #[track_caller]
    fn terminals(&mut self, count: usize) -> String {
        self.until("a terminal opens", |tour| {
            tour.host.asked("launch_profile").len() >= count
        });
        self.rest(1.);
        let started = self.host.asked("launch_profile");
        assert_eq!(started.len(), count, "{started:?}");
        // Togle types nothing in it.
        assert!(!self.host.names().iter().any(|name| name == "input"));
        started.last().unwrap().clone()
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

/// Email and Calendar of Personal failed, and nothing else reads them. The view
/// with nothing in it leads to the terminal and back, shows how the check ran
/// and runs it again.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_leads_from_a_failed_check_to_its_terminal_and_back() {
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
    tour.see("This check ran in the background without a terminal.");
    tour.see("couldn’t identify an MCP server for mail");
    tour.picture("recover-unavailable");
    tour.press("Open terminal for Personal · Email");
    let started = tour.terminals(1);
    assert!(started.contains(r#""id":"codex-personal""#), "{started}");
    assert!(started.contains("fixture"), "{started}");
    tour.see("This terminal is for Personal · Email.");
    assert!(tour.window.page == Page::Agents);
    tour.picture("recover-terminal");
    tour.press("Back to Inbox");
    assert!(tour.window.page == Page::Inbox);
    tour.see("Inbox unavailable");
    assert_eq!(tour.count("This terminal is for"), 0);

    tour.press("Details of Personal · Email");
    tour.see("Codex · Personal");
    tour.see("Codex apps, plugins and project settings are off.");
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
    tour.terminals(2);
    tour.see("This terminal is for Personal · Calendar.");
    tour.press("Back to Calendar");
    assert!(tour.window.page == Page::Meetings);

    // A profile that left this computer gets no terminal, and the page stays.
    tour.change_check(25, |row| {
        row["schedule"]["profile"] = json!("codex-gone");
        row["version"] = json!(2);
    });
    tour.open(Page::Inbox);
    tour.rest(1.5);
    tour.press("Open terminal for Personal · Email");
    tour.see("The CLI profile of this check is gone from this computer");
    assert!(tour.window.page == Page::Inbox);
    assert_eq!(tour.host.asked("launch_profile").len(), 2);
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
    let started = tour.terminals(1);
    assert!(started.contains(r#""id":"codex-personal""#), "{started}");
    tour.press("Back to conversation");
    assert!(tour.window.page == Page::Inbox);
    assert!(tour.window.geni.open);
    tour.see("And the older ones?");
    tour.see("Partial results");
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

/// A terminal of a Codex check says how to see its tools, and Togle types
/// none of it. Another program gets no such words. The line and its buttons
/// stay inside a narrow window.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_tells_a_codex_terminal_how_to_see_its_tools() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.checks(&[
        (25, "email", "Personal", true),
        (24, "calendar", "Work", true),
    ]);
    tour.change_check(24, |row| {
        row["schedule"]["profile"] = json!("claude:claude-work");
    });
    tour.rest(1.5);
    tour.open(Page::Inbox);
    tour.press("Open terminal for Personal · Email");
    tour.terminals(1);
    let line = "This terminal is for Personal · Email. Type /mcp to see available tools.";
    tour.see(line);
    let wide = tour.place("Back to Inbox").height();
    for width in [700., 400.] {
        tour.size.x = width;
        tour.rest(1.);
        tour.picture(&format!("recover-mcp-{width}"));
        for words in [line, "Back to Inbox", "Dismiss"] {
            let at = tour.place(words);
            assert!(at.x0 >= 0. && at.x1 <= f64::from(width), "{words} {at:?}");
        }
        // A button that was squeezed breaks its words and grows.
        let back = tour.place("Back to Inbox").height();
        assert!(back <= wide + 1., "{width}: {back} {wide}");
        let dismiss = tour.place("Dismiss").height();
        assert!(dismiss <= wide + 1., "{width}: {dismiss} {wide}");
    }
    tour.size.x = 1440.;
    tour.rest(0.5);
    tour.press("Back to Inbox");

    tour.open(Page::Meetings);
    tour.press("Open terminal for Work · Calendar");
    let started = tour.terminals(2);
    assert!(started.contains("claude-work"), "{started}");
    tour.see("This terminal is for Work · Calendar.");
    assert_eq!(tour.count("Type /mcp"), 0, "{:#?}", tour.texts());

    // The longest line: a conversation to go back to, in the narrowest window.
    tour.size.x = 400.;
    tour.open(Page::Inbox);
    let ctx = tour.ctx.clone();
    tour.window.manage(&ctx, Area::Inbox);
    tour.rest(1.);
    tour.press("What needs a reply?");
    tour.press("Open terminal for Personal · Email");
    tour.terminals(3);
    tour.see(line);
    tour.picture("recover-conversation-400");
    for words in [line, "Back to conversation", "Dismiss"] {
        let at = tour.place(words);
        assert!(at.x0 >= 0. && at.x1 <= 400., "{words} {at:?}");
    }
    let back = tour.place("Back to conversation").height();
    assert!(back <= wide + 1., "{back} {wide}");
}

const PENDING: &str = "The terminal for this check has not opened yet.";
const MISSING: &str = "Togle could not confirm a new terminal for this check.";

impl Tour {
    /// No line names an account for the terminal in front.
    #[track_caller]
    fn names_no_account(&mut self) {
        self.rest(1.5);
        assert_eq!(self.count("This terminal is for"), 0, "{:#?}", self.texts());
    }

    /// Someone chooses a session of this computer in the list.
    #[track_caller]
    fn choose(&mut self, title: &str, id: u64) {
        self.press(title);
        self.until("the session is in front", |tour| {
            tour.window.desk.shown() == Some(id) && !tour.window.paired.in_use()
        });
    }
}

/// The account is named under the terminal that its check opened, and under no
/// other: not that of the same profile, of another computer, of a second check
/// or of a new process.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_names_an_account_only_under_its_own_terminal() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.checks(&[(21, "email", "Work", true), (25, "email", "Personal", true)]);
    tour.rest(1.5);
    tour.open(Page::Inbox);
    tour.press("Open terminal for Work · Email");
    tour.terminals(1);
    let work = "This terminal is for Work · Email.";
    tour.see(work);
    assert_eq!(tour.window.desk.shown(), Some(71));

    // Both of these run in Codex · Work too, or in another profile.
    for (title, id) in [("Storefront", 11), ("Welcome screen", 12)] {
        tour.choose(title, id);
        tour.names_no_account();
        assert_eq!(tour.count("Back to Inbox"), 0, "{:#?}", tour.texts());
        tour.choose("Checkout form", 71);
        tour.see(work);
    }

    tour.press("Release notes");
    tour.until("the other computer is in front", |tour| {
        tour.window.paired.in_use()
    });
    tour.names_no_account();
    tour.picture("recover-other-computer");
    tour.choose("Checkout form", 71);
    tour.see(work);

    // The same session runs in another process now.
    tour.host.work.lock().unwrap().changes.restarted = true;
    tour.until("the session has its new process", |tour| {
        let mut rows = tour.window.sessions.iter();
        rows.any(|row| (row.id, row.pid) == (71, 2071))
    });
    tour.names_no_account();
    tour.host.work.lock().unwrap().changes.restarted = false;
    tour.see(work);

    // A second check takes the place of the first.
    tour.open(Page::Inbox);
    tour.press("Open terminal for Personal · Email");
    tour.terminals(2);
    let personal = "This terminal is for Personal · Email.";
    tour.see(personal);
    assert_eq!(tour.window.desk.shown(), Some(72));
    tour.choose("Checkout form", 71);
    tour.names_no_account();
    tour.choose("Later start 1", 72);
    tour.see(personal);
}

/// Nothing names the account before the host has the session, and the way back
/// is there meanwhile. A second check does not take the answer to the first.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_waits_for_a_slow_terminal_before_naming_its_account() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.checks(&[(21, "email", "Work", true), (25, "email", "Personal", true)]);
    tour.rest(1.5);
    // Another agent is in front when someone asks.
    tour.open(Page::Agents);
    tour.choose("Storefront", 11);
    tour.host.work.lock().unwrap().changes.holds_start = true;
    tour.open(Page::Inbox);
    tour.press("Open terminal for Personal · Email");
    tour.see(PENDING);
    tour.picture("recover-pending");
    tour.names_no_account();
    assert!(tour.window.page == Page::Agents);
    tour.press("Back to Inbox");
    assert!(tour.window.page == Page::Inbox);
    tour.press("Open terminal for Personal · Email");
    tour.choose("Welcome screen", 12);
    tour.see(PENDING);
    tour.names_no_account();
    tour.host.work.lock().unwrap().changes.holds_start = false;
    tour.terminals(1);
    // Someone went on, so the new session waits in the list.
    assert_eq!(tour.window.desk.shown(), Some(12));
    tour.names_no_account();
    tour.choose("Checkout form", 71);
    tour.see("This terminal is for Personal · Email.");
    tour.press("Back to Inbox");

    // Work is asked for, then Personal while the host still works on Work.
    tour.host.work.lock().unwrap().changes.holds_start = true;
    tour.press("Open terminal for Work · Email");
    tour.press("Back to Inbox");
    tour.press("Open terminal for Personal · Email");
    tour.see(PENDING);
    tour.host.work.lock().unwrap().changes.holds_start = false;
    tour.terminals(3);
    // Work's terminal came to the front.
    assert_eq!(tour.window.desk.shown(), Some(72));
    tour.names_no_account();
    tour.choose("Later start 2", 73);
    tour.see("This terminal is for Personal · Email.");
}

/// A refused start and one that cannot be shown keep "Back" and "Dismiss",
/// with words that claim no terminal.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_keeps_the_way_back_when_no_terminal_opens() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.checks(&[(25, "email", "Personal", true)]);
    tour.rest(1.5);
    // Another agent stays in front of a start that fails.
    tour.open(Page::Agents);
    tour.choose("Storefront", 11);
    let refused = "This computer has no room for another terminal.";
    tour.host.work.lock().unwrap().changes.refuses_start = Some(refused);
    tour.open(Page::Inbox);
    tour.press("Open terminal for Personal · Email");
    tour.see(refused);
    tour.see(MISSING);
    tour.names_no_account();
    assert_eq!(tour.window.desk.shown(), Some(11));
    tour.picture("recover-refused");
    tour.press("Back to Inbox");
    assert!(tour.window.page == Page::Inbox);
    tour.press("Open terminal for Personal · Email");
    tour.see(MISSING);
    tour.press("Dismiss");
    assert!(tour.window.page == Page::Agents);
    assert_eq!(tour.count(MISSING), 0);

    let mut work = tour.host.work.lock().unwrap();
    work.changes.refuses_start = None;
    work.changes.loses_start = true;
    drop(work);
    tour.open(Page::Inbox);
    tour.press("Open terminal for Personal · Email");
    tour.see("The session changed.");
    tour.see(MISSING);
    tour.names_no_account();
    tour.press("Back to Inbox");
    assert!(tour.window.page == Page::Inbox);
}
