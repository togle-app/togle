//! What the agents on Today ask, and how their last replies start. A list of
//! sessions carries most questions already. The rest is in the conversation
//! of the open request, which this phone reads meanwhile.
use super::super::{DeviceChat, DeviceTask, agents::Agents, chat::Outbox};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_reach::{DeviceAction, DevicePrompt, DeviceRequest};
use togle_native_terminal::pages::{
    computers::Place,
    today::{
        attention::Ears,
        heard::{Ask, Heard, Said, Wants, Wish},
    },
};
use togle_session::whole::{Asked, Refusal};

/// An agent that works writes all the time, and its first words are enough.
const SOON: Duration = Duration::from_secs(4);
/// The conversation did not come.
const LATER: Duration = Duration::from_secs(20);
const ELSEWHERE: &str =
    "It asks for something that this page can’t show. Open the agent to read it.";

/// How the session stood when this phone read its conversation.
type Mark = (u64, String);

struct Reply {
    of: Mark,
    at: Instant,
    failed: bool,
    heard: Heard,
    /// What the answer goes to.
    request: Option<DeviceRequest>,
    refusal: Option<Refusal>,
}

/// What an answer can go to.
enum Open<'a> {
    Request(&'a DeviceRequest),
    /// A command that only its session shows. It takes a no from here.
    Refusal(&'a Refusal),
}

impl<'a> Open<'a> {
    fn of(request: Option<&'a DeviceRequest>, refusal: Option<&'a Refusal>) -> Option<Self> {
        let refusal = || refusal.map(Self::Refusal);
        request.map(Self::Request).or_else(refusal)
    }

    fn listed(row: &'a DeviceTask) -> Option<Self> {
        Self::of(row.pending.first(), row.refusal.as_ref())
    }

    fn heard(&self) -> Heard {
        match self {
            Self::Request(request) => asked(request),
            Self::Refusal(refusal) => Heard::part(
                refusal.request.clone(),
                "It waits for an approval.",
                refusal.why,
                true,
            ),
        }
    }
}

#[derive(Default)]
pub(in crate::phone) struct Listener {
    replies: BTreeMap<Place, Reply>,
    reading: Option<(Place, Mark)>,
}

fn mark(row: &DeviceTask) -> Mark {
    (row.updated_at, row.state.clone())
}

fn row<'a>(agents: &'a Agents, place: &Place) -> Option<&'a DeviceTask> {
    let Place::Paired { device, key } = place else {
        return None;
    };
    agents.session(device, key)
}

/// What an agent waits for, in the words of the page.
fn asked(request: &DeviceRequest) -> Heard {
    let name = request.id.clone();
    let wish = |asks| Wish {
        asks,
        deny: true,
        ..Wish::default()
    };
    match (&request.prompt, request.review()) {
        (
            DevicePrompt::Question {
                question,
                choices,
                app,
                ..
            },
            _,
        ) => {
            // Someone signs in to an app on its own page.
            let choices = app.is_none().then(|| choices.clone());
            Heard::question(name, question, choices)
        }
        (DevicePrompt::Command(_), Some(review)) => Heard::wish(
            name,
            &wish(Asked {
                command: &review.action,
                folder: review.folder,
                files: &[],
                connector: request.connector(),
                danger: review.danger,
                note: review.note,
            }),
        ),
        (DevicePrompt::Edit(_), Some(review)) => Heard::wish(
            name,
            &wish(Asked {
                folder: review.folder,
                files: request.files(),
                danger: review.danger,
                ..Asked::default()
            }),
        ),
        (DevicePrompt::Command(_) | DevicePrompt::Edit(_) | DevicePrompt::Other, _) => Heard {
            text: ELSEWHERE.into(),
            danger: None,
            ask: Some(Ask {
                request: name,
                wants: Wants::Window,
            }),
        },
    }
}

fn said(chat: &DeviceChat) -> Heard {
    let lines = chat.activity.iter();
    let lines = lines.map(|line| (line.kind != "agent", line.text.as_str()));
    Heard::reply(lines, false)
}

impl Listener {
    /// Forgets agents that no request is about anymore.
    pub fn keep(&mut self, places: &[&Place]) {
        self.replies.retain(|place, _| places.contains(&place));
    }

    fn open<'a>(&'a self, agents: &'a Agents, place: &Place) -> Option<Open<'a>> {
        let listed = row(agents, place).and_then(Open::listed);
        listed.or_else(|| {
            let read = self.replies.get(place)?;
            Open::of(read.request.as_ref(), read.refusal.as_ref())
        })
    }

    /// The answer in the form that its computer takes. None when the agent
    /// does not ask this anymore.
    pub fn action(&self, agents: &Agents, place: &Place, said: Said) -> Option<DeviceAction> {
        let open = self.open(agents, place)?;
        open.heard().ask?.takes(said)?;
        let request = match open {
            Open::Request(request) => request,
            Open::Refusal(refusal) => {
                return Some(DeviceAction::Decide {
                    request: refusal.request.clone(),
                    approval: refusal.token.0.clone(),
                    allow: false,
                });
            }
        };
        let name = request.id.clone();
        Some(match said {
            Said::Choice(index) => DeviceAction::Choice {
                request: name,
                index,
            },
            Said::Approve | Said::Deny => DeviceAction::Decide {
                request: name,
                approval: request.review()?.approval.to_owned(),
                allow: said == Said::Approve,
            },
        })
    }

    /// The conversation to read now, if any.
    pub fn next(
        &mut self,
        agents: &Agents,
        open: Option<&Place>,
        now: Instant,
    ) -> Option<(String, String)> {
        let place = open?;
        let Place::Paired { device, key } = place else {
            return None;
        };
        let quiet = |row: &&DeviceTask| row.can_read && Open::listed(row).is_none();
        let row = row(agents, place).filter(quiet)?;
        if agents.is_silent(device) {
            return None;
        }
        let of = mark(row);
        let due = self.replies.get(place).is_none_or(|reply| {
            let rested = now.saturating_duration_since(reply.at);
            reply.of != of && rested >= SOON || reply.failed && rested >= LATER
        });
        if !due {
            return None;
        }
        self.reading = Some((place.clone(), of));
        Some((device.clone(), key.clone()))
    }

    /// The conversation that this page asked for, or None when it did not
    /// come. The last words stay until there are new ones.
    pub fn received(&mut self, device: &str, key: &str, chat: Option<&DeviceChat>) {
        let there = Place::Paired {
            device: device.into(),
            key: key.into(),
        };
        let Some((place, of)) = self.reading.take_if(|(place, _)| *place == there) else {
            return;
        };
        let request = chat.and_then(|chat| chat.pending.iter().flatten().next().cloned());
        let refusal = chat.and_then(|chat| chat.refusal.clone());
        let open = Open::of(request.as_ref(), refusal.as_ref());
        let heard = match (open, chat) {
            (Some(open), _) => open.heard(),
            (None, Some(chat)) => said(chat),
            (None, None) => match self.replies.remove(&place) {
                Some(before) => before.heard,
                None => Heard::default(),
            },
        };
        let reply = Reply {
            of,
            at: Instant::now(),
            failed: chat.is_none(),
            heard,
            request,
            refusal,
        };
        self.replies.insert(place, reply);
    }
}

/// A computer can share a question and keep the answer to itself.
const READ_ONLY: &str = "This request is read only on this device.";

/// Its computer takes no input for it from this phone. Tasks asks the same.
fn locked(agents: &Agents, place: &Place) -> bool {
    row(agents, place).is_some_and(|row| row.state == "waiting" && !row.mine)
}

/// What the page knows about its agents in this moment.
pub(super) struct Listening<'a> {
    listed: BTreeMap<Place, Heard>,
    agents: &'a Agents,
    listener: &'a Listener,
    outbox: &'a Outbox,
}

impl<'a> Listening<'a> {
    pub fn new(listener: &'a Listener, agents: &'a Agents, outbox: &'a Outbox) -> Self {
        let listed = agents.waiting().filter_map(|(device, row)| {
            let place = Place::Paired {
                device: device.into(),
                key: row.key.clone(),
            };
            Some((place, Open::listed(row)?.heard()))
        });
        let mut listed: BTreeMap<_, _> = listed.collect();
        // Words that this phone read offer no answer that it may not give.
        let kept = listener.replies.iter();
        let kept = kept.filter(|(place, _)| locked(agents, place));
        listed.extend(kept.map(|(place, reply)| {
            let heard = Heard {
                ask: None,
                ..reply.heard.clone()
            };
            (place.clone(), heard)
        }));
        Self {
            listed,
            agents,
            listener,
            outbox,
        }
    }

    fn asks(&self, place: &Place) -> Option<&str> {
        let ask = self.heard(place)?.ask.as_ref()?;
        Some(&ask.request)
    }
}

impl Ears for Listening<'_> {
    fn heard(&self, place: &Place) -> Option<&Heard> {
        let read = || Some(&self.listener.replies.get(place)?.heard);
        self.listed.get(place).or_else(read)
    }

    fn trouble(&self, place: &Place) -> Option<&str> {
        let Place::Paired { device, key } = place else {
            return None;
        };
        if locked(self.agents, place) {
            return Some(READ_ONLY);
        }
        self.outbox.trouble_in(device, key, self.asks(place))
    }

    fn answered(&self, place: &Place) -> bool {
        let Place::Paired { device, key } = place else {
            return false;
        };
        let asks = self.asks(place);
        asks.is_some_and(|request| self.outbox.answers(device, key, request))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::DeviceTasks;
    use serde_json::{Value, json};
    use togle_native_terminal::pages::today::heard::Wants;
    use togle_session::whole::Unseen;

    fn agents(rows: Value) -> Agents {
        let devices = [("pc".to_owned(), "PC".to_owned())];
        let mut agents = Agents::default();
        agents.configure(&devices, &devices, true);
        let report: DeviceTasks = serde_json::from_value(json!({ "tasks": rows })).unwrap();
        agents.receive("pc", &report);
        agents
    }

    fn place(key: &str) -> Place {
        Place::Paired {
            device: "pc".into(),
            key: key.into(),
        }
    }

    fn session(key: &str, state: &str, pending: Value) -> Value {
        json!({"key": key, "agent": "claude", "title": "Export", "folder": "", "state": state,
            "canRead": true, "mine": true, "updatedAt": 5, "pending": pending})
    }

    #[test]
    fn the_list_of_a_computer_already_tells_what_an_agent_asks() {
        let approval = "a".repeat(43);
        let agents = agents(json!([
            session(
                "1",
                "waiting",
                json!([{"id": "7", "kind": "question",
                "question": "Which one?", "choices": ["New", "Current"]}])
            ),
            session(
                "2",
                "waiting",
                json!([{"id": "8", "kind": "command", "command": "ls -la",
                "folder": "D:/web", "approval": approval, "note": "Runs in the background."}])
            ),
            session(
                "3",
                "waiting",
                json!([{"id": "9", "kind": "command", "folder": "D:/web",
                "command": "Review this command on its computer", "approval": approval}])
            ),
        ]));
        let (listener, outbox) = (Listener::default(), Outbox::default());
        let ears = Listening::new(&listener, &agents, &outbox);
        let wants = |key: &str| ears.heard(&place(key)).unwrap().ask.clone().unwrap().wants;
        assert_eq!(
            wants("1"),
            Wants::Choice(vec!["New".into(), "Current".into()])
        );
        assert_eq!(wants("2"), Wants::Decision);
        let words = "Runs in the background.\nIn D:/web it wants to run\nls -la";
        assert_eq!(ears.heard(&place("2")).unwrap().text, words);
        // Nobody approves what this phone does not show.
        assert_eq!(wants("3"), Wants::Window);

        let action = |key: &str, said| listener.action(&agents, &place(key), said);
        assert!(matches!(action("1", Said::Choice(1)),
            Some(DeviceAction::Choice { request, index: 1 }) if request == "7"));
        assert!(matches!(action("2", Said::Deny),
            Some(DeviceAction::Decide { request, allow: false, .. }) if request == "8"));
        assert!(action("1", Said::Choice(2)).is_none() && action("1", Said::Approve).is_none());
        assert!(action("3", Said::Approve).is_none() && action("4", Said::Approve).is_none());
    }

    /// Its computer keeps the command and says why. The phone learns it from
    /// the list or from the conversation.
    #[test]
    fn a_command_that_stays_on_its_computer_takes_only_a_no() {
        let refusal =
            |request: &str| json!({"request": request, "why": "hidden", "token": "t".repeat(43)});
        let mut listed = session("1", "waiting", json!([]));
        listed["nativeRefusal"] = refusal("7");
        let agents = agents(json!([listed, session("2", "waiting", json!([]))]));
        let mut listener = Listener::default();
        let now = Instant::now();
        // The list says it already.
        assert!(listener.next(&agents, Some(&place("1")), now).is_none());
        assert!(listener.next(&agents, Some(&place("2")), now).is_some());
        let chat = json!({"task": "2", "state": "waiting", "activity": [], "pending": [],
            "native_refusal": refusal("8")});
        listener.received("pc", "2", Some(&serde_json::from_value(chat).unwrap()));

        let outbox = Outbox::default();
        let ears = Listening::new(&listener, &agents, &outbox);
        for (key, asked) in [("1", "7"), ("2", "8")] {
            let heard = ears.heard(&place(key)).unwrap();
            assert!(heard.text.contains(Unseen::Hidden.words()));
            assert_eq!(heard.ask.as_ref().unwrap().wants, Wants::Refusal);
            let action = |said| listener.action(&agents, &place(key), said);
            assert!(action(Said::Approve).is_none() && action(Said::Choice(0)).is_none());
            let Some(DeviceAction::Decide {
                request,
                approval,
                allow: false,
            }) = action(Said::Deny)
            else {
                panic!("the refusal does not go out");
            };
            assert_eq!((request.as_str(), approval), (asked, "t".repeat(43)));
        }
    }

    #[test]
    fn a_reply_is_read_once_until_the_session_changes() {
        let mut agents = agents(json!([session("1", "ready", json!([]))]));
        let mut listener = Listener::default();
        let (now, open) = (Instant::now(), place("1"));
        let next = |listener: &mut Listener, agents: &Agents, after: Duration| {
            listener.next(agents, Some(&open), now + after).is_some()
        };
        assert!(next(&mut listener, &agents, Duration::ZERO));
        // Another conversation that arrives meanwhile says nothing about it.
        let chat = |key: &str| {
            let chat = json!({"task": key, "state": "ready", "activity": [
                {"kind": "you", "text": "Fix it."}, {"kind": "agent", "text": "It is fixed."}]});
            serde_json::from_value::<DeviceChat>(chat).unwrap()
        };
        listener.received("pc", "2", Some(&chat("2")));
        listener.received("pc", "1", Some(&chat("1")));
        assert_eq!(listener.replies[&open].heard.text, "It is fixed.");
        assert!(!next(&mut listener, &agents, LATER * 2));
        let report = json!({"tasks": [session("1", "working", json!([]))]});
        agents.receive("pc", &serde_json::from_value(report).unwrap());
        assert!(!next(&mut listener, &agents, Duration::ZERO));
        assert!(next(&mut listener, &agents, SOON * 2));
        // The last words stay when the next ones do not come.
        listener.received("pc", "1", None);
        assert_eq!(listener.replies[&open].heard.text, "It is fixed.");
        assert!(!next(&mut listener, &agents, SOON * 2));
        assert!(next(&mut listener, &agents, LATER * 2));
        agents.unavailable("pc");
        assert!(!next(&mut listener, &agents, LATER * 3));
        listener.keep(&[]);
        assert!(listener.replies.is_empty());
    }

    #[test]
    fn a_question_that_this_phone_may_not_answer_says_so() {
        let mut shared = session("1", "waiting", json!([]));
        shared["mine"] = json!(false);
        let mut saved = session("2", "idle", json!([]));
        saved["mine"] = json!(false);
        let agents = agents(json!([shared, session("3", "waiting", json!([])), saved]));
        let (listener, outbox) = (Listener::default(), Outbox::default());
        let ears = Listening::new(&listener, &agents, &outbox);
        assert_eq!(ears.trouble(&place("1")), Some(READ_ONLY));
        assert_eq!(ears.trouble(&place("2")), None);
        assert_eq!(ears.trouble(&place("3")), None);
    }
}
