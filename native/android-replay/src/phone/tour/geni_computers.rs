//! Two computers that share their history with this phone: each keeps its own
//! conversation, and a question goes to the one that someone chose.
use super::{
    Tour,
    geni::ready,
    sample::{HERE, SERVER},
};
use crate::phone::{Operation, Update};
use anyhow::Result;
use std::collections::BTreeMap;
use togle_session::{DeviceGeniRequest, DeviceGeniResult, geni_history};

/// What two computers keep that share their history with this phone.
#[derive(Default)]
pub struct State {
    /// The computers that don't let this phone use Geni.
    denied: Vec<&'static str>,
    /// The conversation of each computer.
    turns: BTreeMap<String, Vec<geni_history::Entry>>,
    /// The question that a computer answers now.
    asked: BTreeMap<String, String>,
}

impl State {
    /// Someone asked this computer, there or from here.
    fn add(&mut self, host: &str, question: &str) -> geni_history::Receipt {
        let turns = self.turns.entry(host.to_owned()).or_default();
        let at = 1_800_000_000_000 + turns.len() as u64;
        let id = format!("{host}-{}", turns.len() + 1);
        turns.push(geni_history::Entry {
            id: id.clone(),
            at,
            question: question.to_owned(),
            answer: format!("This is what {host} knows."),
            model: None,
        });
        let revision = Some(self.revision(host));
        geni_history::Receipt { id, at, revision }
    }

    fn revision(&self, host: &str) -> String {
        format!("{host}/{}", self.turns.get(host).map_or(0, Vec::len))
    }

    fn reply(&mut self, host: &str, request: &DeviceGeniRequest) -> Option<DeviceGeniResult> {
        use DeviceGeniRequest as Asked;
        if self.denied.contains(&host) {
            return Some(DeviceGeniResult::Denied);
        }
        Some(match request {
            Asked::Status => {
                let mut ready = ready(false);
                if let DeviceGeniResult::Ready { scope, history, .. } = &mut ready {
                    scope.grant = host.to_owned();
                    *history = true;
                }
                ready
            }
            Asked::History {
                command: geni_history::Command::Open { known },
                ..
            } => {
                let at = self.revision(host);
                let new = known.as_ref() != Some(&at);
                let turns = self.turns.get(host).cloned();
                let turns = new.then(|| turns.unwrap_or_default());
                let data = geni_history::View {
                    at,
                    turns,
                    earlier: false,
                };
                DeviceGeniResult::History { data }
            }
            Asked::Workspace { prompt, .. } => {
                self.asked.insert(host.to_owned(), prompt.text.clone());
                DeviceGeniResult::Started {
                    ticket: "7".repeat(32),
                }
            }
            Asked::Answer { .. } => {
                let question = self.asked.remove(host)?;
                let receipt = Some(self.add(host, &question));
                DeviceGeniResult::Answer {
                    text: format!("This is what {host} knows."),
                    receipt,
                    work: None,
                }
            }
            _ => return None,
        })
    }
}

impl State {
    /// What they answer. It hands back what they don't.
    pub fn answer(&mut self, operation: Operation) -> Result<Result<Update>, Box<Operation>> {
        match operation {
            Operation::GeniDiscover(host) => {
                let reply = self.reply(&host, &DeviceGeniRequest::Status);
                let reply = reply.unwrap_or(DeviceGeniResult::Unavailable);
                Ok(Ok(Update::GeniDiscovery(host, reply)))
            }
            Operation::Geni(host, request) => match self.reply(&host, &request) {
                Some(reply) => Ok(Ok(Update::Geni(host, request, reply))),
                None => Err(Box::new(Operation::Geni(host, request))),
            },
            operation => Err(Box::new(operation)),
        }
    }
}

/// The computers that this phone asked something.
fn told(tour: &Tour) -> Vec<String> {
    let asked = tour.asked("geni ");
    let asked = asked.iter().filter(|line| line.contains("\"workspace\""));
    let host = asked.filter_map(|line| line.split_whitespace().nth(1));
    host.map(str::to_owned).collect()
}

/// CHT-03. The phone shows the conversation of the computer that it chose, and
/// each question goes to that one.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_geni_on_two_computers() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let mut state = State::default();
    state.add(HERE, "What needs attention first?");
    tour.work.lock().unwrap().computers = Some(state);
    tour.rest(2.);
    tour.press("Ask Geni");
    // Both computers let the phone in, so it asks for one.
    tour.see("Choose where Geni runs");
    tour.press("Studio PC");
    tour.see("Saved history shared with Studio PC.");
    tour.see("What needs attention first?");
    tour.picture("geni-shared");
    tour.press("Geni computer");
    tour.press("VEGA");
    tour.see("Saved history shared with VEGA.");
    let words = tour.texts();
    let other = |text: &String| text.contains("What needs attention first?");
    assert!(!words.iter().any(other), "{words:#?}");
    tour.tell("Are the release checks done?");
    tour.see("This is what vega knows.");
    tour.picture("geni-server");
    tour.press("Geni computer");
    tour.press("Studio PC");
    tour.see("What needs attention first?");
    let words = tour.texts();
    let other = |text: &String| text.contains("Are the release checks done?");
    assert!(!words.iter().any(other), "{words:#?}");
    tour.tell("What changed since then?");
    tour.see("What changed since then?");
    tour.rest(1.5);
    assert_eq!(told(&tour), [SERVER, HERE]);
}

/// CHT-06. A computer that doesn't let this phone use Geni gets no question,
/// and answers again once it does.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_a_computer_without_geni_for_the_phone() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let mut state = State::default();
    state.add(HERE, "What needs attention first?");
    state.denied = vec![HERE, SERVER];
    tour.work.lock().unwrap().computers = Some(state);
    tour.rest(2.);
    tour.press("Ask Geni");
    tour.rest(1.5);
    tour.picture("geni-denied");
    let words = tour.texts();
    let kept = |text: &String| text.contains("What needs attention first?");
    assert!(!words.iter().any(kept), "{words:#?}");
    assert!(told(&tour).is_empty());
    if let Some(state) = &mut tour.work.lock().unwrap().computers {
        state.denied.clear();
    }
    tour.press("Check again");
    tour.rest(1.);
    if tour
        .texts()
        .iter()
        .any(|text| text.starts_with("Choose where"))
    {
        tour.press("Studio PC");
    }
    tour.see("What needs attention first?");
    tour.picture("geni-allowed");
}
