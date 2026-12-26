//! Steps through Geni's panel in the whole window.
use super::super::{Page, Tour, calendar::State};
use crate::geni::Thing;
use eframe::egui::{
    Event, Key, Modifiers,
    accesskit::{Action, ActionRequest},
};

/// The panel with its conversation known.
fn open() -> Option<Tour> {
    let mut tour = Tour::begin()?;
    tour.rest(1.5);
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.rest(1.5);
    Some(tour)
}

#[test]
#[ignore = "it draws pictures"]
fn tour_of_geni_beside_the_pages() {
    let Some(mut tour) = open() else {
        return;
    };
    tour.picture("geni-today");
    for (page, name) in [
        (Page::Inbox, "geni-inbox"),
        (Page::Meetings, "geni-calendar"),
        (Page::Tasks, "geni-tasks"),
        (Page::Agents, "geni-agents"),
    ] {
        tour.open(page);
        tour.window.geni.open = true;
        tour.rest(1.);
        tour.picture(name);
    }
    tour.size = [700., 900.].into();
    tour.open(Page::Tasks);
    tour.window.geni.open = true;
    tour.rest(1.);
    // A narrow window is still a desktop, so it can follow a meeting.
    tour.see("Live meeting");
    tour.picture("geni-narrow");
    println!("not answered: {:?}", tour.host.unknown());
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_asks_geni_and_sends_what_it_proposes() {
    let Some(mut tour) = open() else {
        return;
    };
    tour.window.geni.ask("What is left on Storefront?".into());
    tour.see("The export fix is ready.");
    let asked = tour.host.asked("ask_geni_workspace");
    assert_eq!(asked.len(), 1, "{asked:?}");
    tour.picture("geni-answer");
    tour.press("Review message");
    tour.see("Send message");
    tour.picture("geni-review");
    tour.press("Send message");
    tour.see("Sent to Storefront.");
    let applied = tour.host.asked("geni_work");
    assert!(applied.iter().any(|row| row.contains("\"op\":\"apply\"")));
}

/// A goal that someone saved before Tasks planned them stays above the
/// conversation until someone clears it.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_keeps_an_earlier_goal() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let title = "Ship the export for every city";
    tour.host.work.lock().unwrap().geni.goal = Some(title.into());
    tour.rest(1.5);
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.see(title);
    tour.picture("geni-earlier-goal");
    tour.press("1 session");
    tour.see("Linked sessions");
    tour.see("Open session Storefront");
    tour.picture("geni-earlier-goal-sessions");
    tour.press("Back to Ask Geni");
    tour.press("Edit goal");
    tour.see("1 of 12 selected");
    tour.press("Welcome screen");
    tour.see("2 of 12 selected");
    tour.picture("geni-earlier-goal-edit");
    tour.press("Clear goal");
    tour.see("Clear this goal?");
    tour.press("Keep goal");
    let cleared = |tour: &Tour| {
        let asked = tour.host.asked("geni_goal");
        asked.iter().any(|row| row.contains("\"op\":\"clear\""))
    };
    assert!(!cleared(&tour));
    tour.press("Clear goal");
    tour.press("Confirm clear");
    tour.until("the goal is gone", |tour| tour.count(title) == 0);
    assert!(cleared(&tour));
}

/// Geni never offers "Allow once" for a command that nobody can read there.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_refuses_a_command_that_does_not_fit() {
    let Some(mut tour) = open() else {
        return;
    };
    tour.window.geni.ask("Allow the cleanup".into());
    tour.press("Review request");
    tour.see(togle_session::whole::Unseen::Long.words());
    tour.see("Open session");
    assert_eq!(tour.count("Allow once"), 0);
    tour.picture("geni-review-in-part");
    tour.press("Refuse");
    tour.until("the refusal reached the host", |tour| {
        let sent = tour.host.asked("geni_work");
        sent.iter().any(|row| row.contains("\"op\":\"apply\""))
    });
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_stops_an_answer() {
    let Some(mut tour) = open() else {
        return;
    };
    tour.window.geni.ask("Compare everything in detail".into());
    tour.press("Stop");
    assert_eq!(tour.host.asked("geni_cancel").len(), 1);
    tour.see("Compare everything in detail");
}

/// Older messages come when someone asks for them. They stay when someone
/// goes on writing.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_reads_older_messages_of_the_conversation() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let older = serde_json::json!({
        "id": "older", "at": 1, "question": "Which export failed?",
        "answer": "The invoice export failed on Monday.", "model": null,
    });
    tour.host.work.lock().unwrap().geni.older = vec![older];
    tour.rest(1.5);
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.rest(1.5);
    tour.window.geni.ask("What changed today?".into());
    tour.rest(3.);
    assert_eq!(tour.count("Which export failed?"), 0);
    tour.press("Show earlier messages");
    tour.see("Which export failed?");
    tour.press("Show answer");
    tour.see("The invoice export failed on Monday.");
    assert_eq!(tour.count("Show earlier messages"), 0);
    tour.picture("geni-older-messages");
    tour.window.geni.ask("What is next?".into());
    tour.rest(3.);
    tour.see("Which export failed?");
    assert_eq!(tour.count("What is next?"), 1, "{:#?}", tour.texts());
}

/// ASK-13 and ASK-14. A source without a connection says so and reports
/// nothing. The models are those of normal Geni, in the list of its accounts.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_explains_github_and_opens_the_models() {
    let Some(mut tour) = open() else {
        return;
    };
    let asked = tour.host.asked("ask_geni_workspace").len();
    tour.window.geni.ask("/github-agent".into());
    tour.see("No GitHub setup or request was started.");
    tour.picture("geni-github");
    tour.press("Connected tools");
    tour.rest(0.6);
    assert!(tour.window.page == Page::AiConnection);
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.rest(1.);
    tour.window.geni.ask("/models".into());
    tour.see("Chat & planning");
    tour.see("The usual model of this account");
    tour.picture("geni-models");
    tour.press("Close dialog");
    tour.window.geni.open = true;
    tour.rest(1.);
    tour.window.geni.ask("What do you know about me?".into());
    tour.see("When you repeat a request");
    tour.picture("geni-memory");
    tour.press("Close dialog");
    tour.window.geni.open = true;
    tour.rest(1.);
    tour.window.geni.ask("/skills".into());
    tour.see("Summarize the release");
    tour.picture("geni-skills");
    assert_eq!(tour.host.asked("ask_geni_workspace").len(), asked);
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_keeps_a_conversation_with_its_letter() {
    let Some(mut tour) = open() else {
        return;
    };
    tour.open(Page::Inbox);
    let letter = tour.window.inbox.your_turn();
    let letter = letter.iter().find(|row| row.title.starts_with("Can we"));
    let thing = Thing::Letter(letter.unwrap().key.clone());
    tour.window.geni.ask_about(thing, "Summarize this email");
    tour.see("Maya needs a release update");
    tour.picture("geni-letter");
    tour.press("Back to Inbox");
    tour.see("What needs attention?");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_prepares_the_next_meeting_in_one_step() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.host.work.lock().unwrap().calendar = State::full();
    tour.rest(1.5);
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.rest(1.5);
    tour.window.geni.ask("Prepare my next meeting".into());
    tour.see("Prepare me for this meeting");
    tour.picture("geni-next-meeting");
}

/// ASK-02. A calendar that failed could hold an earlier meeting, so someone
/// chooses which one to prepare.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_asks_which_meeting_when_a_calendar_did_not_answer() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    {
        let mut work = tour.host.work.lock().unwrap();
        work.calendar = State::full();
        let mut jobs = work.jobs()["jobs"].as_array().unwrap().clone();
        let personal = jobs.iter_mut().find(|job| job["id"] == 26).unwrap();
        personal["latest"]["state"] = "failed".into();
        work.settings.checks = Some(jobs);
    }
    tour.rest(1.5);
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.rest(1.5);
    tour.window.geni.ask("Prepare my next meeting".into());
    tour.see("Which meeting should I prepare?");
    tour.see("Release review");
    assert_eq!(tour.count("Prepare me for this meeting"), 0);
    tour.picture("geni-next-meeting-partial");
}

/// CHT-02. Each profile keeps a conversation of its own, and choosing another
/// one changes no session, task, Inbox or Calendar assignment.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_gives_each_profile_its_own_conversation() {
    let Some(mut tour) = open() else {
        return;
    };
    let choose = |tour: &mut Tour, words: &str| {
        tour.press("Geni settings");
        tour.see("Normal Geni CLI");
        tour.picture("geni-choose-cli");
        tour.press("Normal Geni CLI");
        tour.press(words);
        tour.rest(0.5);
        tour.press("Close dialog");
        tour.window.geni.open = true;
        tour.rest(1.);
    };
    tour.window.geni.ask("What needs attention first?".into());
    tour.see("Maya needs a release update");
    choose(&mut tour, "Codex · Personal");
    let words = tour.texts();
    assert_eq!(tour.count("Maya needs a release update"), 0, "{words:#?}");
    tour.picture("geni-other-cli");
    tour.window.geni.ask("Write a draft for Maya".into());
    tour.see("I’ll send you an update before your call.");
    choose(&mut tour, "Codex · Work");
    tour.see("Maya needs a release update");
    assert_eq!(tour.count("I’ll send you an update before your call."), 0);
    tour.picture("geni-first-cli");
    let used = tour.host.asked("geni_connections");
    let used = used.iter().filter(|sent| sent.contains("\"op\":\"use\""));
    assert_eq!(used.count(), 2);
    for change in [
        "save_scheduled_job",
        "change_agent_groups",
        "set_task_agent",
        "launch_profile",
    ] {
        assert!(tour.host.asked(change).is_empty(), "{change}");
    }
}

impl Tour {
    /// Writes into the field with this name, in place of what it has.
    #[track_caller]
    pub(in crate::launcher::tour) fn fill(&mut self, field: &str, words: &str) {
        let mut nodes = self.nodes.iter();
        let found = nodes
            .find(|(_, node)| node.supports_action(Action::Focus) && node.label() == Some(field));
        let (target, _) = found.unwrap_or_else(|| panic!("no field “{field}”"));
        let focus = ActionRequest {
            action: Action::Focus,
            target: *target,
            data: None,
        };
        self.frame(vec![Event::AccessKitActionRequest(focus)]);
        self.key(Key::A, Modifiers::COMMAND);
        self.frame(vec![Event::Text(words.to_owned())]);
        self.rest(0.3);
    }

    /// Presses the one with exactly this name. The menu has a "Calendar" too,
    /// with its next event behind it.
    #[track_caller]
    fn switch(&mut self, name: &str) {
        let mut nodes = self.nodes.iter();
        let found = nodes
            .find(|(_, node)| node.label() == Some(name) && node.supports_action(Action::Click));
        let (target, _) = found.unwrap_or_else(|| panic!("no “{name}” to switch"));
        self.frame(vec![Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target: *target,
            data: None,
        })]);
        self.rest(0.4);
    }
}

/// SET-07: a name that is taken and a missing command keep the button off. A
/// complete one is saved, and no agent starts.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_adds_a_profile_with_a_name_and_a_command_of_its_own() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.);
    tour.open(Page::AiConnection);
    tour.see("Search settings");
    tour.press("Agent profiles");
    // It stands below all profiles.
    tour.scroll(4000.);
    tour.press("Add agent profile");
    tour.see("Profile name");
    assert!(!tour.offers("Add profile"));
    tour.fill("Profile name", "Work");
    tour.see("That name is already in use.");
    assert!(!tour.offers("Add profile"));
    tour.picture("profile-taken");

    tour.press("Agent: ");
    tour.press("Custom CLI");
    tour.fill("Profile name", "Sample tool");
    tour.see("Launch command");
    assert!(!tour.offers("Add profile"));
    tour.picture("profile-no-command");
    tour.fill("Launch command", "sample-tool --task {task}");
    assert!(tour.offers("Add profile"));
    tour.picture("profile-ready");

    // Cancel forgets the draft.
    tour.press("Cancel");
    assert_eq!(tour.host.asked("save_agent_program").len(), 0);
    // It stands below all profiles.
    tour.scroll(4000.);
    tour.press("Add agent profile");
    assert!(!tour.texts().iter().any(|text| text == "Sample tool"));
    tour.press("Agent: ");
    tour.press("Custom CLI");
    tour.fill("Profile name", "Sample tool");
    tour.fill("Launch command", "sample-tool --task {task}");
    tour.press("Add profile");
    tour.scroll(4000.);
    tour.see("Sample tool");
    tour.picture("profile-added");
    let saved = tour.host.asked("save_agent_program");
    assert_eq!(saved.len(), 1, "{saved:?}");
    for starts in [
        "start",
        "start_agent_program",
        "start_agent_task",
        "launch_profile",
        "sign_in_profile",
    ] {
        assert!(tour.host.asked(starts).is_empty(), "{starts}");
    }
}

/// ASK-08: a goal from the command line starts nothing before its review.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_reviews_a_goal_from_the_command_line() {
    let Some(mut tour) = open() else {
        return;
    };
    let goal = "Review checkout labels for small screens.";
    tour.window.geni.ask(format!("/goal {goal}"));
    tour.see("Proposed steps");
    tour.picture("goal-steps");
    tour.press("Review plan");
    tour.see("Review goal");
    tour.see(goal);
    tour.press("Customize plan");
    tour.picture("goal-customize");
    tour.press("Cancel");
    let plans = tour.host.asked("plans");
    assert!(!plans.iter().any(|row| row.contains("\"op\":\"start\"")));
}

/// The window on a computer that nobody set up yet.
fn fresh() -> Option<Tour> {
    let mut tour = Tour::begin()?;
    tour.host.work.lock().unwrap().geni.fresh = true;
    tour.window.geni.renew_start();
    tour.see("What would you like to do?");
    Some(tour)
}

/// SET-02: the first steps can be left out. Nothing is connected then, and
/// Geni still offers the setup.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_leaves_the_setup_of_geni_out() {
    let Some(mut tour) = fresh() else {
        return;
    };
    tour.picture("start");
    tour.press("Only use the terminal");
    assert!(!tour.window.geni.open);
    tour.rest(1.);
    assert!(!tour.window.geni.open, "it is offered once");
    for action in ["connect_service", "save_scheduled_job", "start"] {
        assert!(tour.host.asked(action).is_empty(), "{action}");
    }
    for (page, name) in [
        (Page::Inbox, "start-inbox"),
        (Page::Meetings, "start-calendar"),
    ] {
        tour.open(page);
        tour.rest(1.);
        tour.picture(name);
    }
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.rest(1.);
    tour.see("Connect my inbox and calendar");
    tour.picture("start-later");
}

/// SET-03: a goal needs no account.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_tries_a_goal_before_geni_has_accounts() {
    let Some(mut tour) = fresh() else {
        return;
    };
    tour.press("Try a two-agent goal");
    tour.see("Improve checkout on small screens");
    tour.see("Customize plan");
    tour.picture("start-goal");
    tour.press("Start plan");
    tour.see("Plan started");
    tour.picture("start-goal-works");
    assert!(tour.host.asked("connect_service").is_empty());
}

/// SET-04: only the tools that someone chose are connected, and nothing
/// starts to repeat.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_connects_the_tools_that_someone_gives_geni() {
    let Some(mut tour) = fresh() else {
        return;
    };
    tour.press("Connect Inbox and Calendar");
    tour.see("Connect selected tools");
    tour.picture("start-tools");
    tour.press("Account");
    tour.switch("Personal");
    tour.switch("Calendar");
    tour.picture("start-personal");
    tour.press("Connect selected tools");
    tour.rest(1.);
    let asked = tour.host.asked("connect_service");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("\"service\":\"email\""), "{asked:?}");
    assert!(asked[0].contains("\"profile\":\"codex-personal\""));
    assert!(asked[0].contains("\"recurring\":false"));
    assert!(tour.host.asked("save_scheduled_job").is_empty());
    assert!(tour.host.asked("start").is_empty());
    assert!(tour.window.page == Page::Today && !tour.window.geni.open);
    tour.picture("start-connected");
}

/// SET-05: a briefing needs both sources, and is one schedule with the time
/// that someone reviewed.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_gives_geni_a_weekday_briefing() {
    let Some(mut tour) = fresh() else {
        return;
    };
    tour.press("Connect Inbox and Calendar");
    tour.press("Weekday briefing");
    tour.see("Connect and schedule");
    tour.picture("start-briefing");
    // Without the calendar there is no briefing.
    tour.switch("Calendar");
    assert!(!tour.offers("Connect and schedule") && !tour.offers("Weekday briefing"));
    tour.switch("Calendar");
    tour.press("Weekday briefing");
    tour.press("Connect and schedule");
    tour.rest(1.);
    assert_eq!(tour.host.asked("connect_service").len(), 2);
    let saved = tour.host.asked("save_scheduled_job");
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert!(saved[0].contains("\"time\":\"08:30\""), "{saved:?}");
    assert!(saved[0].contains("\"repeat\":\"weekdays\""));
    assert!(saved[0].contains("\"timezone\":\"Europe/Berlin\""));
    assert!(tour.window.page == Page::Today && !tour.window.geni.open);
    tour.open(Page::Tasks);
    tour.press("Scheduled");
    tour.rest(1.);
    tour.picture("start-scheduled");
}
