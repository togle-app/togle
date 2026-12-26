//! A host that started without files that a power loss broke.
use super::{Tour, sample::Work};
use togle_session::DamagedFile;

const SAID: &str = "Togle could not read these files and started without them.";

fn work() -> Work {
    let file = |what: &str, name: &str| DamagedFile {
        what: what.into(),
        kept: format!("/home/example/togle/{name}.damaged").into(),
    };
    Work {
        damaged: vec![
            file("Tasks, schedules and meetings", "workspace.json"),
            file("Session", "terminal-sessions/7.json"),
            file("Session", "terminal-sessions/9.json"),
            file("Goals", "plans.json"),
            file("Groups of agents", "agent-groups.json"),
        ],
        ..Work::new()
    }
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_names_the_files_that_the_host_could_not_read() {
    let Some(mut tour) = Tour::beside(work()) else {
        return;
    };
    tour.see(SAID);
    tour.see("Tasks, schedules and meetings: /home/example/togle/workspace.json.damaged");
    tour.see("And 2 more");
    tour.picture("damaged-files");
    tour.press("OK");
    tour.until("the bar is gone", |tour| {
        !tour.texts().iter().any(|text| text.contains(SAID))
    });
    assert_eq!(tour.host.asked("seen_damage").len(), 1);
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_shows_damaged_files_to_an_agent_without_a_button() {
    let work = Work {
        looks_only: true,
        ..work()
    };
    let Some(mut tour) = Tour::beside(work) else {
        return;
    };
    tour.see(SAID);
    assert!(!tour.texts().iter().any(|text| text == "OK"));
}
