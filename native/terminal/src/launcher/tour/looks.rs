//! A window that an agent opened. The host answers its looks and refuses every
//! change, so the window says so and shows its pages as always.
use super::{Page, Tour, sample::Work};
use std::time::{Duration, Instant};

pub const REFUSED: &str = "The host refused this";
const SENTENCE: &str = "An agent opened this window, so it can only look.";
/// A frame that takes longer than this waited for the host.
const WAITED: Duration = Duration::from_secs(1);

#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_a_window_that_an_agent_opened() {
    let work = Work {
        looks_only: true,
        ..Work::new()
    };
    let Some(mut tour) = Tour::beside(work) else {
        return;
    };
    tour.rest(1.5);
    for (page, shows, name) in [
        (Page::Today, "Today", "today"),
        (Page::Tasks, "Tasks", "tasks"),
        (Page::Sessions, "Sessions", "sessions"),
        (Page::Inbox, "Inbox", "inbox"),
        (Page::Meetings, "Calendar", "calendar"),
        (Page::Devices, "Devices", "devices"),
        (Page::AiConnection, "Settings", "settings"),
    ] {
        tour.window.page = page;
        let mut slow = Duration::ZERO;
        for _ in 0..40 {
            let at = Instant::now();
            tour.frame(Vec::new());
            slow = slow.max(at.elapsed());
            std::thread::sleep(super::FRAME);
        }
        tour.see(SENTENCE);
        tour.see(shows);
        let texts = tour.texts();
        println!("{name}: {} texts, {slow:?}", texts.len());
        for text in texts.iter().filter(|text| text.contains(REFUSED)) {
            println!("{name} says {text}");
        }
        assert!(slow < WAITED, "{name} stood still for {slow:?}");
        assert!(texts.len() > 12, "{name} is empty: {texts:#?}");
        tour.picture(&format!("looks-{name}"));
    }
    let mut asked = tour.host.names();
    asked.sort();
    asked.dedup();
    println!("asked: {asked:?}");
}
