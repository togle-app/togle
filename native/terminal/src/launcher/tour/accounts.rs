//! Ask Geni on the Inbox and the Calendar as a whole, and the agents of each
//! account, beside the made-up host.
use super::{Page, Tour, sample::Work};
use eframe::egui::{
    Event,
    accesskit::{Action, ActionRequest, Node},
};
use serde_json::{Value, json};
use togle_native_terminal::pages::accounts::Area;

/// Comes before the answers that all areas share.
pub fn answer(_work: &mut Work, name: &str, _action: &Value) -> Option<Value> {
    matches!(name, "set_schedule_enabled" | "run_scheduled_job").then(|| json!({"result": "ok"}))
}

impl Tour {
    /// Presses a tab of the panel. The side bar of the window has controls
    /// with the same names.
    fn press_tab(&mut self, name: &str) {
        self.rest(0.5);
        let named = |node: &Node| node.supports_action(Action::Click) && node.label() == Some(name);
        let right = |node: &Node| node.bounds().is_some_and(|bounds| bounds.x0 > 700.);
        let found = self
            .nodes
            .iter()
            .find(|(_, node)| named(node) && right(node));
        let target = found.expect("the control").0;
        self.frame(vec![Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target,
            data: None,
        })]);
        self.rest(0.4);
    }

    /// Opens the Inbox with "Manage Inbox".
    fn manage_inbox(&mut self) {
        self.open(Page::Inbox);
        let ctx = self.ctx.clone();
        self.window.manage(&ctx, Area::Inbox);
        self.rest(1.);
    }
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_asks_all_inbox_accounts_and_then_one() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.manage_inbox();
    tour.see("What needs attention?");
    tour.press("What needs a reply?");
    tour.see("5 messages need a reply.");
    tour.see("Work + Personal · Connected sources");
    tour.picture("accounts-coordinator");
    tour.press("Choose Inbox agent");
    tour.see("Account agents");
    tour.picture("accounts-manage");
    tour.press("Open Personal Inbox agent");
    tour.see("Personal · Inbox");
    tour.press("What needs a reply?");
    tour.see("Personal · 1 conversation");
    tour.picture("accounts-direct");
    tour.press("Back to Manage Inbox");
    tour.see("Account agents");
    tour.press("Back to Inbox Geni");
    tour.see("5 messages need a reply.");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_reviews_a_source_over_the_page_in_view() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.open(Page::Tasks);
    let ctx = tour.ctx.clone();
    tour.window.manage(&ctx, Area::Inbox);
    tour.rest(1.);
    tour.press("Choose Inbox agent");
    tour.press("Controls for Work Inbox agent");
    tour.picture("accounts-controls");
    tour.press("Review Email checks");
    tour.see("Checks only read.");
    tour.picture("accounts-check-status");
    assert!(tour.host.asked("set_schedule_enabled").is_empty());
    assert!(tour.host.asked("run_scheduled_job").is_empty());
    assert!(tour.window.page == Page::Tasks, "the page stays");
    tour.press("Close dialog");
    tour.press("Manage Email connection");
    tour.see("Email agent");
    tour.picture("accounts-connection");
    tour.press("Close dialog");
    // The panel still shows the controls of the same agent.
    tour.see("Work Inbox agent");
    assert!(tour.window.page == Page::Tasks, "the page stays");
}

/// RTE-10. Another agent reads Email of Work. It starts without the earlier
/// chat, and Slack and Jira stay with the first one.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_gives_one_source_to_another_agent() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.open(Page::Tasks);
    let ctx = tour.ctx.clone();
    tour.window.manage(&ctx, Area::Inbox);
    tour.rest(1.);
    tour.press("Choose Inbox agent");
    tour.press("Open Work Inbox agent");
    let more = eframe::egui::Event::Text("And what is new?".to_owned());
    tour.frame(vec![more]);
    tour.press("What needs a reply?");
    tour.see("Codex · Work");
    tour.press("Controls");
    tour.press("Manage Email connection");
    tour.press("Email agent: ");
    tour.press("Claude Code · Work");
    tour.picture("accounts-connection-other");
    tour.press("Use this agent");
    tour.rest(1.);
    let saved = tour.host.asked("save_scheduled_job");
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert!(saved[0].contains("claude:claude-work"), "{saved:?}");
    // The dialog closes by itself. The panel locks the earlier chat.
    tour.see("Agent access changed");
    tour.picture("accounts-changed");
    assert_eq!(tour.count("And what is new?"), 0, "{:#?}", tour.texts());
    let ctx = tour.ctx.clone();
    tour.window.pick_account(&ctx, Area::Inbox);
    tour.rest(0.8);
    tour.see("Slack · Jira");
    tour.see("These tools run on different agents.");
    tour.picture("accounts-split");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_plans_the_day_from_all_calendars() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.open(Page::Meetings);
    tour.window.geni.open = true;
    tour.see("How does your day look?");
    tour.press("Plan my day");
    tour.see("Team standup");
    tour.picture("accounts-calendar");
    tour.press("Clear conversation");
    tour.see("Clear saved conversation?");
    tour.picture("accounts-clear");
    tour.press("Clear saved chat");
    tour.see("How does your day look?");
    tour.press("Find 30 free minutes");
    tour.picture("accounts-free");
    tour.press("Check sources");
    tour.see("Checks only read.");
    tour.picture("accounts-calendar-checks");
}

/// Only an explicit press opens the conversation of one message.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_opens_one_thread_and_comes_back() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.open(Page::Inbox);
    tour.window.geni.open = true;
    tour.see("What needs attention?");
    tour.press("This thread");
    tour.see("This thread only");
    tour.picture("accounts-thread");
    tour.press("Back to Inbox");
    tour.see("What needs attention?");
    tour.press("Choose Inbox agent");
    tour.press("Open Work Inbox agent");
    tour.press("What needs a reply?");
    tour.press("SR Which screen goes in the demo?");
    tour.see("Back to Work agent");
    tour.picture("accounts-agent-thread");
    tour.press("Back to Work agent");
    tour.see("Work · 4 conversations");
}

/// The list of sessions asks about an area and leaves the page as it is.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_reaches_the_areas_from_the_sessions_list() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    let page = tour.window.page;
    tour.window.browse_leads(&tour.ctx.clone());
    tour.press_tab("Inbox");
    tour.press("Ask about Inbox");
    tour.see("What needs attention?");
    assert!(tour.window.page == page);
    tour.window.browse_leads(&tour.ctx.clone());
    tour.press_tab("Calendar");
    tour.press("Account agents");
    tour.see("Calendar agents");
    tour.picture("accounts-from-list");
    tour.press("Back to Geni sessions");
    tour.see("Ask about Calendar");
}

/// The coordinator turns the panel to the live meeting, and back to itself.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_reaches_the_live_meeting_from_a_coordinator() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.manage_inbox();
    tour.press("Live meeting");
    tour.rest(1.);
    tour.picture("accounts-live-meeting");
}
