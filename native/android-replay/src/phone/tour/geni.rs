//! What the made-up computers say about Geni, pairing and the first setup, and steps through it.
use super::{
    Tour,
    sample::{HERE, SERVER, Work},
};
use crate::phone::{Operation, Update};
use anyhow::{Result, anyhow};
use eframe::egui::{Event, Modifiers, MouseWheelUnit, vec2};
use std::collections::BTreeMap;
use togle_session::{DeviceGeniRequest as Call, DeviceGeniResult as Reply, DeviceGeniScope};

/// What the first computer keeps for this phone, and how it stands with the
/// second one.
#[derive(Default)]
pub struct State {
    /// The second computer answers, and is not connected now.
    away: bool,
    /// An answer waits until this is false again.
    slow: bool,
    count: u64,
    asked: BTreeMap<String, String>,
}

/// Comes before the answers that all areas share. It hands back what it does
/// not answer.
pub fn answer(work: &mut Work, operation: Operation) -> Result<Result<Update>, Box<Operation>> {
    if let Some(computers) = &mut work.computers {
        return computers.answer(operation);
    }
    match operation {
        Operation::GeniDiscover(host) if host == HERE => {
            Ok(Ok(Update::GeniDiscovery(host, ready(work.team))))
        }
        Operation::Geni(host, request) if host == SERVER && work.geni.away => {
            assert!(matches!(request, Call::Status), "a question went to it");
            Ok(Err(anyhow!("This computer is not connected.")))
        }
        Operation::Geni(host, request) if host == HERE => {
            let reply = match &request {
                Call::Status => ready(work.team),
                Call::Workspace { prompt, .. } => {
                    work.geni.count += 1;
                    let ticket = format!("{:032}", work.geni.count);
                    work.geni.asked.insert(ticket.clone(), prompt.text.clone());
                    Reply::Started { ticket }
                }
                Call::Answer { .. } if work.geni.slow => Reply::Pending,
                Call::Answer { ticket, .. } => match work.geni.asked.remove(ticket) {
                    Some(words) => Reply::Answer {
                        text: said(&words),
                        receipt: None,
                        work: None,
                    },
                    None => Reply::Unavailable,
                },
                Call::Cancel { ticket, .. } => {
                    work.geni.asked.remove(ticket);
                    Reply::Canceled
                }
                _ => return Err(Box::new(Operation::Geni(host, request))),
            };
            Ok(Ok(Update::Geni(host, request, reply)))
        }
        operation => Err(Box::new(operation)),
    }
}

fn said(words: &str) -> String {
    match words.starts_with("What needs") {
        true => "Two things wait for you:\n\n- **Storefront** asks which currency the export uses.\n- Maya needs the release notes by 4 PM.".into(),
        false => format!("The answer to “{words}”."),
    }
}

/// A computer that answers this phone and shares no history with it.
pub(super) fn ready(team: bool) -> Reply {
    Reply::Ready {
        scope: DeviceGeniScope {
            grant: "tour".into(),
            connection: "tour".into(),
        },
        skills: false,
        goals: false,
        models: false,
        memory: false,
        history: false,
        assistant: None,
        checks: None,
        scheduling: None,
        choose_schedule_host: false,
        manage: false,
        model: None,
        work: false,
        team,
    }
}

fn open() -> Option<Tour> {
    let mut tour = Tour::begin()?;
    tour.rest(2.);
    tour.press("Ask Geni");
    tour.see("Temporary chat");
    tour.rest(1.);
    Some(tour)
}

impl Tour {
    fn ask(&mut self, words: &str) {
        self.focus("Ask on Studio PC…");
        self.write(words);
        self.press("Send to Geni");
    }

    /// Goes to the start of the conversation.
    fn scroll_up(&mut self) {
        self.frame(vec![
            Event::PointerMoved((self.size / 2.).to_pos2()),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., 9000.),
                modifiers: Modifiers::NONE,
            },
        ]);
        self.rest(0.6);
        self.frame(vec![Event::PointerGone]);
    }

    fn shows(&self, words: &str) -> bool {
        self.texts().iter().any(|text| text == words)
    }
}

#[test]
#[ignore = "it draws pictures"]
fn tour_of_the_geni_page() {
    let Some(mut tour) = open() else {
        return;
    };
    // Its header starts below the clock of the phone.
    let mut nodes = tour.nodes.iter();
    let close = nodes.find(|(_, node)| node.label() == Some("Close Ask Geni"));
    let top = close
        .and_then(|(_, node)| node.bounds())
        .expect("a place")
        .y0;
    assert!(top > 24., "the header starts at {top}");
    // Ask Geni covers the places at the bottom.
    assert!(!tour.shows("Calendar") && tour.shows("How can I help?"));
    tour.picture("geni");

    tour.work.lock().unwrap().geni.slow = true;
    tour.press("What needs my attention?");
    tour.see("Working…");
    tour.picture("geni-working");
    tour.work.lock().unwrap().geni.slow = false;
    tour.see("Two things wait for you");
    tour.picture("geni-answer");

    // HST-01: only the last six exchanges stay.
    for count in 1..=6 {
        tour.ask(&format!("Question {count}"));
        tour.see(&format!("The answer to “Question {count}”."));
    }
    tour.scroll_up();
    assert!(tour.shows("Question 1") && !tour.shows("What needs my attention?"));
    tour.picture("geni-six");

    // ASK-06 and ASK-12: an unknown command and one for the computer itself.
    tour.ask("/nothing");
    tour.see("Geni commands");
    assert!(
        !tour
            .texts()
            .iter()
            .any(|text| text.contains("/connect-profile"))
    );
    tour.picture("geni-commands");
    tour.press("Close dialog");
    tour.ask("/connect-profile");
    tour.see("Use the managing computer");
    tour.picture("geni-managed");
    tour.press("Close dialog");
    // The phone knows its sessions, so the computer hears nothing of this.
    tour.ask("/updates codex");
    tour.see("2 matching sessions");
    tour.rest(0.5);
    tour.picture("geni-updates");
    let sent = tour
        .asked("geni")
        .iter()
        .filter(|line| line.contains("\"workspace\""))
        .count();
    assert_eq!(sent, 7);

    tour.press("Review connected tools");
    tour.see("hared connections");
    tour.picture("geni-tools");

    tour.press("Clear conversation");
    tour.see("Clear temporary chat?");
    tour.picture("geni-clear");
    tour.press("Cancel");
    tour.see("hared connections");
    tour.press("Clear conversation");
    tour.press("Clear temporary chat");
    tour.see("How can I help?");
    let work = tour.work.lock().unwrap();
    println!("not answered: {:?}", work.unknown);
}

/// HST-04 and HST-05: a draft stays with its computer, and nothing goes out
/// while that one is away.
#[test]
#[ignore = "it draws pictures"]
fn tour_keeps_a_draft_with_its_computer() {
    let Some(mut tour) = open() else {
        return;
    };
    tour.work.lock().unwrap().geni.away = true;
    tour.focus("Ask on Studio PC…");
    tour.write("Is the export ready?");
    let server = tour.phone.agents.host(SERVER).name.to_owned();
    tour.press("Geni computer");
    tour.picture("geni-computers");
    tour.press(&server);
    tour.see(&format!("Switch to {server}?"));
    tour.picture("geni-switch");
    tour.press("Keep my draft");
    assert!(
        tour.texts()
            .iter()
            .any(|text| text.contains("Is the export ready?"))
    );
    tour.press("Geni computer");
    tour.press(&server);
    tour.press("Discard draft and switch");
    tour.see("Reconnect this computer to continue the same conversation.");
    assert!(
        !tour
            .texts()
            .iter()
            .any(|text| text.contains("Is the export ready?"))
    );
    tour.focus(&format!("Draft for {server}…"));
    tour.write("Check the backups");
    tour.see("Draft only.");
    tour.picture("geni-offline");
    assert!(
        !tour
            .asked("geni")
            .iter()
            .any(|line| line.contains("\"workspace\""))
    );
}

/// ASK-12 on the phone: the ways out of the page.
#[test]
#[ignore = "it draws pictures"]
fn tour_leaves_geni_for_its_sessions_and_settings() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().team = true;
    tour.rest(2.);
    tour.press("Ask Geni");
    tour.see("Temporary chat");
    tour.press("Geni sessions");
    tour.rest(1.5);
    tour.picture("geni-sessions");
    tour.press("Inbox");
    tour.see("Ask about Inbox");
    tour.picture("geni-sessions-inbox");
    tour.press("Back to Ask Geni");
    tour.see("How can I help?");
    tour.press("Decisions");
    tour.rest(0.5);
    tour.picture("geni-decisions");
    tour.press("Close dialog");
    tour.press("Close Ask Geni");
    tour.see("Calendar");
    // A row of an answer leads out too.
    tour.press("Ask Geni");
    tour.see("How can I help?");
    tour.ask("Get updates from Codex on VEGA");
    tour.see("1 matching session");
    tour.press("Release checks");
    tour.rest(1.5);
    assert!(!tour.shows("Close Ask Geni"));
    tour.picture("geni-update-session");
}
