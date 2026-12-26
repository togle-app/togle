//! What the made-up host says while Geni works through the to-dos, and steps
//! through that and through a schedule from the panel.
use super::{Page, Tour, sample::Work, sample::reply};
use eframe::egui::{Event, Key, Modifiers};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

/// The made-up host keeps a stopped request stopped.
static STOPPED: AtomicBool = AtomicBool::new(false);

pub fn answer(_work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    if name != "geni_checks" {
        return None;
    }
    if action["command"]["op"] == "stop_work" {
        STOPPED.store(true, Ordering::Relaxed);
    }
    let more = !STOPPED.load(Ordering::Relaxed);
    reply(
        "geni_checks",
        json!({
            "at": "1", "frequency": "off", "next": null, "note": "", "open": 2, "queued": [],
            "starting": false, "folder": "Storefront",
            "items": [{"at": {"task": 71, "stamp": "1"}, "text": "Compare the export totals"}],
            "workers": [{"key": "codex", "name": "Codex", "remaining": 80, "automatic": true}],
            "reading_usage": false, "meeting": false,
            "automatic": {
                "request": "tour", "last": 1, "started": 1, "extra": 0, "more": more,
                "stopped": !more,
            },
        }),
    )
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_works_through_the_to_dos_and_schedules_from_the_panel() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.rest(1.5);
    tour.window.geni.ask("Work through my to-dos".into());
    tour.see("Stop after this task");
    tour.picture("automation-todos");
    tour.press("Stop after this task");
    tour.see("I won’t start another task.");
    let asked = tour.host.asked("geni_checks");
    assert!(
        asked.iter().any(|row| row.contains("\"op\":\"work\"")),
        "{asked:?}"
    );
    assert!(
        asked.iter().any(|row| row.contains("\"op\":\"stop_work\"")),
        "{asked:?}"
    );

    tour.window
        .geni
        .ask("Review builds every weekday at 9 AM".into());
    tour.see("View schedule");
    assert_eq!(tour.host.asked("save_scheduled_job").len(), 1);
    tour.picture("automation-scheduled");
    tour.press("View schedule");
    tour.see("Run history");
    tour.picture("automation-view-schedule");
    println!("not answered: {:?}", tour.host.unknown());
}

/// `/checks` has the interval and the to-dos for an agent on one page. Only
/// its last button sends something.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_reviews_the_automatic_tasks() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.rest(1.5);
    tour.window.geni.ask("/checks".into());
    tour.see("Give work to an agent");
    tour.press("Daily");
    tour.press("Compare the export totals");
    tour.see("Storefront · 80% left");
    tour.see("Choose folder…");
    tour.picture("automation-checks");
    let saves = |tour: &Tour| {
        let mut asked = tour.host.asked("geni_checks");
        asked.retain(|row| row.contains("\"op\":\"save\""));
        asked
    };
    assert!(saves(&tour).is_empty());
    tour.press("Start task");
    tour.until("the page closes", |tour| {
        tour.count("Give work to an agent") == 0
    });
    let sent = saves(&tour);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("\"frequency\":\"daily\""), "{sent:?}");
    assert!(sent[0].contains("\"task\":71"), "{sent:?}");
}

/// A request that names this computer opens the form for it, with what the
/// words say about the time.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_reviews_a_schedule_in_its_form() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    tour.open(Page::Tasks);
    let words = "Review builds every weekday at 9 AM on this computer";
    tour.window.tasks.schedule_task(words.into(), true);
    tour.see("Runs on this computer while it is awake");
    tour.see("Change the project folder");
    tour.picture("automation-schedule-form");
    tour.press("Daily");
    tour.press("+15 min");
    // Nothing that someone wrote goes without a question.
    tour.press("Cancel");
    tour.see("Discard schedule?");
    tour.picture("automation-schedule-discard");
    tour.press("Keep editing");
    tour.press("Save schedule");
    tour.see("Run history");
    let asked = tour.host.asked("save_scheduled_job");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("\"repeat\":\"daily\""), "{asked:?}");
    assert!(asked[0].contains("\"time\":\"09:15\""), "{asked:?}");
    assert_eq!(tour.count("Save schedule"), 0, "{:#?}", tour.texts());
}

/// ASK-05. Someone chose to start an agent at once and then wrote a time. Only
/// the later run is saved, and nothing starts now.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_drops_the_start_at_once_when_a_task_gets_a_time() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.rest(1.5);
    tour.window.geni.ask("Add a task to Review builds".into());
    tour.see("Task name");
    tour.press("Details");
    tour.press("Start an agent");
    tour.see("Choose an agent");
    assert_eq!(tour.count("New session · "), 0, "{:#?}", tour.texts());
    tour.type_in(" tomorrow at 11 AM");
    tour.see("Scheduled run · ");
    assert_eq!(tour.count("Start an agent now"), 0, "{:#?}", tour.texts());
    tour.picture("automation-start-then-time");
    tour.press("Schedule");
    tour.see("Scheduled with Geni");
    tour.rest(1.);
    let asked = tour.host.asked("save_scheduled_job");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("\"repeat\":\"once\""), "{asked:?}");
    assert!(asked[0].contains("Review builds"), "{asked:?}");
    for action in ["save_task", "start_agent_task", "start_codex", "start"] {
        assert!(tour.host.asked(action).is_empty(), "{action}");
    }
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_schedules_a_new_task_that_names_a_time() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.5);
    tour.open(Page::Tasks);
    let write = |tour: &mut Tour, words: &str| {
        tour.frame(vec![Event::Text(words.to_owned())]);
        tour.rest(0.3);
    };
    tour.press("New task");
    tour.see("Task name");
    write(&mut tour, "Review builds every weekday at 9 AM");
    tour.see("Scheduled run · ");
    tour.picture("automation-new-scheduled");
    // Someone who types faster than the schedules load asks only once.
    tour.window.tasks.job_panel_mut().forget();
    tour.key(Key::Enter, Modifiers::NONE);
    tour.see("Scheduled with Geni");
    tour.see("Run history");
    let asked = tour.host.asked("save_scheduled_job");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("\"repeat\":\"weekdays\""), "{asked:?}");
    tour.picture("automation-new-saved");

    // A name without a time is a task as before.
    tour.press("New task");
    write(&mut tour, "Call Kim");
    tour.key(Key::Enter, Modifiers::NONE);
    tour.rest(1.);
    assert_eq!(tour.host.asked("save_scheduled_job").len(), 1);
    assert_eq!(tour.host.asked("save_task").len(), 1);

    // A task is for work until someone says that it is private.
    tour.press("New task");
    write(&mut tour, "Plan the weekend trip");
    tour.see("Work · Studio PC");
    tour.press("Details");
    tour.press("Account");
    tour.press("Personal");
    tour.see("Personal · Studio PC");
    tour.picture("automation-new-personal");
    tour.press("Create task");
    tour.rest(1.);
    let saved = tour.host.asked("save_task");
    assert_eq!(saved.len(), 2, "{saved:?}");
    assert!(saved[0].contains("\"account\":\"work\""), "{saved:?}");
    assert!(saved[1].contains("\"account\":\"personal\""), "{saved:?}");

    // New task on Today opens the same dialog over that page.
    tour.open(Page::Today);
    tour.press("New task");
    write(&mut tour, "Check the backups every weekday at 8 AM");
    tour.see("Scheduled run · ");
    assert!(tour.window.page == Page::Today);
    tour.picture("automation-new-from-today");
    tour.key(Key::Enter, Modifiers::NONE);
    tour.see("Scheduled with Geni");
    assert!(tour.window.page == Page::Tasks);
    assert_eq!(tour.host.asked("save_scheduled_job").len(), 2);

    // So does New task in Jump, over whatever page shows.
    tour.open(Page::Today);
    tour.key(Key::K, Modifiers::COMMAND);
    tour.press("New task");
    tour.see("Task name");
    assert!(tour.window.page == Page::Today);
    tour.press("Cancel");

    // Geni opens the same dialog for a new task that names a time.
    tour.window.geni.open = true;
    tour.rest(1.5);
    tour.window
        .geni
        .ask("New task: Check PDF export daily at 9 AM".into());
    tour.see("Scheduled run · ");
    tour.picture("automation-new-from-geni");
    println!("not answered: {:?}", tour.host.unknown());
}
