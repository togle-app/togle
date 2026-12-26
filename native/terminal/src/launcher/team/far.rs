//! Requests about Geni sessions, here and on paired computers. The host and
//! those computers answer on their own time, so a request is sent once and
//! asked about until its answer is there. A form of this computer with
//! children elsewhere waits the same way.
use super::heard;
use crate::launcher::refresh::{self, Errand};
use std::{
    io,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_session::{Action, AgentProfile, Reply, team as wire};

/// How soon another computer is asked again about work that still runs there.
const AGAIN: Duration = Duration::from_millis(500);
const UNCONFIRMED: &str = "Togle did not confirm this. Check it before you try again.";

pub(super) type Said = Result<wire::Response, String>;

/// Where a paired computer can start a session.
pub(super) struct Places {
    pub computer: String,
    /// The name of its shared folder.
    pub shared: String,
    pub folders: Vec<String>,
    pub profiles: Vec<AgentProfile>,
}

/// A request without its answer.
pub(super) struct Call {
    device: Option<String>,
    request: wire::Request,
    step: Step,
    asked: Instant,
}

enum Step {
    /// The local host has the request.
    Runs(Errand),
    /// The window asks the local host for this, with the ticket that it wants
    /// to finish there.
    Asks(u64, Option<String>),
    /// The local host waits for the other computer.
    Here(String),
    /// The other computer still works on a form.
    There(String),
}

pub(super) enum Sent {
    Now(Said),
    Later(Call),
}

/// Asks the local host beside the drawing thread.
fn beside(client: &mut Client, action: Action, finishes: Option<String>) -> Result<Step, String> {
    match refresh::ask(client, action) {
        Ok(Reply::DeviceReadTicket(ticket)) => Ok(Step::Asks(ticket, finishes)),
        Ok(_) => Err("Togle gave an unknown answer. Update it and try again.".into()),
        Err(error) => Err(error.to_string()),
    }
}

/// Sends a request to a paired computer through the local host.
fn send_on(client: &mut Client, device: &str, request: wire::Request) -> Result<Step, String> {
    let device = device.to_owned();
    let action = Action::StartDeviceGeniSessions { device, request };
    beside(client, action, None)
}

/// Pages ask for these again and again, and nothing changes.
fn looks(request: &wire::Request) -> bool {
    matches!(
        request,
        wire::Request::List
            | wire::Request::Open { .. }
            | wire::Request::Earlier { .. }
            | wire::Request::Choices { .. }
            | wire::Request::Places
    )
}

/// Asks this computer, or the paired one that keeps the session. `first` gives
/// a quick host the time to answer in this frame.
pub(super) fn send(
    client: &mut Client,
    device: Option<&str>,
    request: wire::Request,
    first: bool,
) -> Sent {
    let asked = request.clone();
    let step = match device {
        Some(device) if looks(&request) => send_on(client, device, request),
        Some(device) => {
            let device = device.to_owned();
            let action = Action::StartDeviceGeniSessions { device, request };
            Ok(Step::Runs(Errand::start(client, action)))
        }
        None => {
            let start = match looks(&request) {
                true => Errand::look,
                false => Errand::start,
            };
            Ok(Step::Runs(start(client, Action::GeniSessions { request })))
        }
    };
    let mut call = match step {
        Ok(step) => Call {
            device: device.map(str::to_owned),
            request: asked,
            step,
            asked: Instant::now(),
        },
        Err(error) => return Sent::Now(Err(error)),
    };
    let runs = matches!(call.step, Step::Runs(_));
    match (first && runs).then(|| call.follow(client, true)).flatten() {
        Some(said) => Sent::Now(said),
        None => Sent::Later(call),
    }
}

impl Call {
    pub fn is(&self, device: Option<&str>, request: &wire::Request) -> bool {
        self.device.as_deref() == device && self.request == *request
    }

    /// A change without an answer can count all the same.
    fn heard(&self, reply: io::Result<Reply>) -> Said {
        match reply {
            Err(_) if self.request.writes() => Err(UNCONFIRMED.into()),
            reply => heard(reply),
        }
    }

    /// The answer, once it is there.
    pub fn poll(&mut self, client: &mut Client) -> Option<Said> {
        self.follow(client, false)
    }

    fn follow(&mut self, client: &mut Client, first: bool) -> Option<Said> {
        let next = match &self.step {
            Step::Runs(errand) => {
                let reply = match first {
                    true => errand.take(client),
                    false => errand.ready(client),
                };
                match self.heard(reply?) {
                    Ok(wire::Response::Waits { ticket }) => Ok(Step::Here(ticket)),
                    said => return Some(said),
                }
            }
            Step::Asks(ticket, finishes) => {
                let read = Action::DeviceRead { ticket: *ticket };
                let reply = refresh::call(client, read);
                if matches!(reply, Ok(Reply::DeviceReadPending)) {
                    return None;
                }
                match (self.heard(reply), finishes) {
                    (Ok(wire::Response::Waits { ticket }), Some(ours)) if ticket != *ours => {
                        self.asked = Instant::now();
                        Ok(Step::There(ticket))
                    }
                    (Ok(wire::Response::Waits { ticket }), _) => Ok(Step::Here(ticket)),
                    (said, _) => return Some(said),
                }
            }
            Step::Here(ticket) => {
                let request = wire::Request::Finish {
                    ticket: ticket.clone(),
                };
                let action = Action::GeniSessions { request };
                beside(client, action, Some(ticket.clone()))
            }
            Step::There(_) if self.asked.elapsed() < AGAIN => return None,
            Step::There(ticket) => match &self.device {
                Some(device) => {
                    let ticket = ticket.clone();
                    send_on(client, device, wire::Request::Finish { ticket })
                }
                None => Err("Open the form again.".into()),
            },
        };
        match next {
            Ok(step) => {
                self.step = step;
                None
            }
            Err(error) => Some(Err(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up_host::Held;
    use wire::{Request, Response};

    fn pause(paused: bool) -> Request {
        Request::Pause {
            lead: 7,
            revision: 1,
            paused,
        }
    }

    /// The frame goes on, and the request that is out can be told from others.
    #[test]
    fn a_slow_host_answers_beside_the_frame_and_silence_says_so() {
        let host = Held::start(|action| {
            let Action::GeniSessions { request } = action else {
                panic!("nobody asked for this")
            };
            Some(Reply::GeniSessions(match request {
                Request::Pause { paused: true, .. } => Response::Done,
                Request::Pause { .. } => Response::Refused {
                    text: "Its computer is off.".into(),
                },
                Request::Save { .. } => Response::Waits { ticket: "a".into() },
                Request::Finish { ticket } if ticket == "a" => Response::Saved { lead: 9 },
                _ => return None,
            }))
        });
        let (mut client, _window) = host.client();
        let Sent::Later(mut call) = send(&mut client, None, pause(true), true) else {
            panic!("the host still works")
        };
        assert!(call.is(None, &pause(true)) && !call.is(None, &pause(false)));
        assert!(!call.is(Some("studio"), &pause(true)));
        assert_eq!(call.poll(&mut client), None);
        host.hold(false);
        let said = Held::until(|| call.poll(&mut client));
        assert_eq!(said, Ok(Response::Done));

        let mut answer = |request| match send(&mut client, None, request, true) {
            Sent::Now(said) => said,
            Sent::Later(mut call) => Held::until(|| call.poll(&mut client)),
        };
        assert_eq!(answer(pause(false)), Err("Its computer is off.".into()));
        let settings = wire::Settings {
            name: "Checkout".into(),
            purpose: String::new(),
            links: Vec::new(),
        };
        let save = Request::Save {
            lead: 9,
            revision: 1,
            settings,
            children: Vec::new(),
        };
        assert_eq!(answer(save), Ok(Response::Saved { lead: 9 }));
        let (lead, revision) = (7, 1);
        let last = answer(Request::Return { lead, revision });
        assert_eq!(last, Err(UNCONFIRMED.into()));
        assert_eq!(host.asked().len(), 5, "each went out once");
    }
}
