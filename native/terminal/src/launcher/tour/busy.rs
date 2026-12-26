//! A host that takes long to look through its journals. Typing must go on
//! beside it, so no frame of the window waits for an answer.
use super::{
    super::SettingsSection,
    Page, Tour,
    sample::{Work, reply},
};
use eframe::egui::{Event, pos2};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const SCAN: Duration = Duration::from_millis(600);
/// A frame that takes longer than this waited for the host.
const WAITED: Duration = Duration::from_millis(300);
/// The ticket of the terminal on the other computer.
const TERMINAL: u64 = 90;

/// The terminal on the other computer. It shows what someone types.
pub(super) fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    match name {
        "acquire" => reply("acquired", json!({"next_input": 0})),
        "input" => Some(json!({"result": "queued"})),
        "release" | "resize" => Some(json!({"result": "ok"})),
        "open_paired_terminal" => reply("device_read_ticket", json!(TERMINAL)),
        "device_read" if action["ticket"] == TERMINAL => {
            reply("paired_terminal", terminal(&work.typed))
        }
        "paired_terminal" => match action["request"]["kind"].as_str()? {
            "input" => {
                work.typed += action["request"]["text"].as_str()?;
                work.echoes = true;
                Some(json!({"result": "ok"}))
            }
            "follow" if std::mem::take(&mut work.echoes) => {
                reply("paired_terminal", terminal(&work.typed))
            }
            "follow" => Some(json!({"result": "device_read_pending"})),
            _ => Some(json!({"result": "ok"})),
        },
        _ => None,
    }
}

fn terminal(typed: &str) -> Value {
    let taken = typed.len();
    json!({
        "handle": 5, "panes": [], "live": true, "taken": taken, "agent_status": "working",
        "screen": {
            "cols": 60, "rows": 20, "history": 0, "scrolled": 0, "kept": 0, "taken": taken,
            "ansi": format!("Release notes\r\n\r\n> {typed}"),
        },
    })
}

impl Tour {
    /// Draws for a while and types meanwhile. It returns every frame that
    /// waited, with what the window asked in it.
    fn draw_beside(&mut self, place: &str, seconds: u64, types: bool) -> Vec<String> {
        let (began, mut frames, mut waits) = (Instant::now(), 0, Vec::new());
        let mut longest = Duration::ZERO;
        while began.elapsed() < Duration::from_secs(seconds) {
            let asked = self.host.drawing().len();
            let letter = types && frames % 8 == 0;
            let events = letter.then(|| Event::Text("a".into()));
            let at = Instant::now();
            self.frame(events.into_iter().collect());
            let took = at.elapsed();
            frames += 1;
            longest = longest.max(took);
            // The first frame of a page takes long in this slow build. It only
            // waited if it asked something that needs the session table.
            let asked = self.host.drawing().split_off(asked);
            if took > WAITED && !asked.is_empty() {
                waits.push(format!("{place}: {} ms, {asked:?}", took.as_millis()));
            }
            std::thread::sleep(super::FRAME);
        }
        println!(
            "{place}: {frames} frames, {} waited, the longest took {} ms",
            waits.len(),
            longest.as_millis()
        );
        waits
    }
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_draws_beside_a_terminal_while_the_host_is_busy() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.open(Page::Agents);
    tour.rest(3.);
    tour.host.work.lock().unwrap().scan = SCAN;
    let middle = pos2(tour.size.x * 0.6, tour.size.y * 0.4);
    tour.click(middle);
    let mut waits = tour.draw_beside("a terminal", 12, true);
    let window = &mut tour.window;
    let paired = &mut window.paired;
    paired.reveal_master(&mut window.client, "vega".into(), 41, true);
    waits.extend(tour.draw_beside("opening a paired terminal", 5, false));
    tour.click(middle);
    waits.extend(tour.draw_beside("a paired terminal", 12, true));
    let typed = tour.host.work.lock().unwrap().typed.clone();
    assert!(typed.len() > 9, "the keys did not arrive: {typed:?}");
    for (page, name) in [
        (Page::Tasks, "Tasks"),
        (Page::Inbox, "Inbox"),
        (Page::Meetings, "Calendar"),
        (Page::Agents, "the paired terminal again"),
    ] {
        tour.window.page = page;
        waits.extend(tour.draw_beside(name, 8, false));
    }
    // The AI accounts come once the host has time for them.
    let window = &mut tour.window;
    window.settings_jump = Some(SettingsSection::Connection);
    window.page = Page::AiConnection;
    waits.extend(tour.draw_beside("the accounts in Settings", 8, false));
    tour.see("Live meeting AI");
    assert!(
        waits.is_empty(),
        "{} frames waited: {waits:#?}",
        waits.len()
    );
}
