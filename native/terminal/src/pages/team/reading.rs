//! What a host says about a Geni session, as these pages draw it. The window
//! and the phone read it the same way.
use crate::pages::team as shown;
use crate::{
    ui::AgentMark,
    view::{self, State},
};
use togle_session::{AgentStatus, team as wire};

pub const NOBODY: &str =
    "This device can’t see the linked children. Check project access or add an accessible child.";
pub const PAUSED: &str = "Coordination paused. The agents keep working in their own sessions.";
const STOPPED: &str = "The agent of this session stopped. Open its terminal to start it again.";
const WORKING: &str = "Work is in progress. Here’s the latest from each session.";
const LATEST: &str = "Here’s the latest from your linked sessions.";
pub const EVERYONE: &str = "All linked agents";
pub const CHOOSE_AGAIN: &str = "Choose sessions";

/// How an agent stands, as lists and pages draw it.
pub fn state_of(status: AgentStatus) -> State {
    match status {
        AgentStatus::Waiting | AgentStatus::Failed => State::Waiting,
        AgentStatus::Working => State::Working,
        AgentStatus::Watching => State::Watching,
        AgentStatus::Ready => State::Ready,
        AgentStatus::Offline => State::Offline,
        AgentStatus::Idle | AgentStatus::Stopped => State::Idle,
    }
}

/// A linked agent as the pages name it in their actions.
pub fn key_text(key: &wire::Key) -> String {
    match &key.host {
        Some(host) => format!("{}@{host}", key.session),
        None => key.session.to_string(),
    }
}

pub fn key_of(text: &str) -> Option<wire::Key> {
    let (session, host) = match text.split_once('@') {
        Some((session, host)) => (session, Some(host.to_owned())),
        None => (text, None),
    };
    Some(wire::Key {
        host,
        session: session.parse().ok()?,
    })
}

/// Why nobody can message this member now.
pub fn closed(view: &wire::View, member: &wire::Member) -> Option<&'static str> {
    match member.agent.closed {
        Some(wire::Closed::Offline) => return Some("Offline"),
        _ if view.lead.paused => return Some("Paused"),
        _ if stopped(view) => return Some("Unavailable"),
        Some(wire::Closed::Stopped) => return Some("CLI unavailable"),
        Some(wire::Closed::Terminal) => return Some("Check its terminal"),
        _ => {}
    }
    let read_only = member.read_only || view.read_only || !view.writes;
    (read_only || member.agent.closed == Some(wire::Closed::ReadOnly)).then_some("Read only")
}

/// The agent that leads the others does not run.
fn stopped(view: &wire::View) -> bool {
    view.lead.missing
        || matches!(
            view.lead.status,
            AgentStatus::Stopped | AgentStatus::Offline
        )
}

/// Geni reads and asks the linked agents.
pub fn allowed(view: &wire::View) -> bool {
    !view.lead.paused && !stopped(view)
}

/// What an agent said last, or how it stands.
fn said(agent: &wire::Agent) -> String {
    if let Some(report) = &agent.report {
        return report.clone();
    }
    match agent.status {
        AgentStatus::Waiting => "Needs your attention.",
        AgentStatus::Failed => "It failed. Check its terminal.",
        AgentStatus::Working => "Working.",
        AgentStatus::Watching => "Waiting for a command to finish.",
        AgentStatus::Ready => "Ready for review.",
        AgentStatus::Idle => "No activity yet.",
        AgentStatus::Stopped => "The agent stopped.",
        AgentStatus::Offline => "Offline.",
    }
    .to_owned()
}

/// What Geni says about these agents. Each is its title, computer and state.
fn summary<'a>(agents: impl IntoIterator<Item = (&'a str, &'a str, AgentStatus)>) -> String {
    let agents: Vec<_> = agents.into_iter().collect();
    if agents.is_empty() {
        return NOBODY.into();
    }
    let offline = agents.iter().find(|one| one.2 == AgentStatus::Offline);
    if let Some((_, computer, _)) = offline {
        return format!("{computer} is offline. Its last update is shown below.");
    }
    let waiting = |one: &&(&str, &str, AgentStatus)| {
        matches!(one.2, AgentStatus::Waiting | AgentStatus::Failed)
    };
    if let Some((title, ..)) = agents.iter().find(waiting) {
        return format!("{title} needs attention before work can continue.");
    }
    let working = |one: &(&str, &str, AgentStatus)| {
        matches!(one.2, AgentStatus::Working | AgentStatus::Watching)
    };
    if agents.iter().any(working) {
        WORKING.into()
    } else {
        LATEST.into()
    }
}

/// An instruction and not a question, so it goes through a review.
pub fn asks_for_work(text: &str) -> bool {
    const VERBS: [&str; 15] = [
        "ask",
        "assign",
        "coordinate",
        "delegate",
        "direct",
        "fix",
        "have",
        "implement",
        "message",
        "prepare",
        "request",
        "run",
        "send",
        "tell",
        "update",
    ];
    let text = text.trim().to_lowercase();
    if text.ends_with('?') {
        return false;
    }
    let text = match text.strip_prefix("please") {
        Some(rest) if rest.starts_with(char::is_whitespace) => rest.trim_start(),
        _ => &text,
    };
    let first = text.split(|letter: char| !letter.is_alphanumeric() && letter != '_');
    let first = first.into_iter().next().unwrap_or_default();
    VERBS.contains(&first) || first == "write"
}

/// The members that the next question is for.
pub fn selected<'a>(view: &'a wire::View, scope: &Option<wire::Key>) -> Vec<&'a wire::Member> {
    let members = view.members.iter();
    members
        .filter(|one| scope.as_ref().is_none_or(|key| one.agent.key == *key))
        .collect()
}

fn receipt(receipt: &wire::Receipt) -> Option<shown::Receipt> {
    match receipt {
        wire::Receipt::Sending => Some(shown::Receipt::Sending),
        wire::Receipt::Queued => Some(shown::Receipt::Queued),
        wire::Receipt::Received => Some(shown::Receipt::Received),
        wire::Receipt::Unconfirmed { dismissed: false } => Some(shown::Receipt::Unconfirmed),
        wire::Receipt::Unconfirmed { dismissed: true } | wire::Receipt::Refused { .. } => None,
    }
}

pub fn turn(turn: &wire::Turn) -> shown::Turn {
    let items = turn.items.iter().map(|item| {
        let said = match &item.said {
            wire::Said::Report { text, .. } => shown::Said::Report(text.clone()),
            wire::Said::Sent {
                text,
                receipt: wire::Receipt::Refused { text: why },
            } => shown::Said::Refused(text.clone(), why.clone()),
            wire::Said::Sent { text, receipt: how } => {
                shown::Said::Sent(text.clone(), receipt(how))
            }
        };
        shown::Item {
            key: key_text(&item.key),
            mark: AgentMark::from(item.provider),
            title: item.title.clone(),
            computer: item.computer.clone(),
            said,
        }
    });
    let asked = match (&turn.from, turn.asked.is_empty()) {
        (_, false) => turn.asked.clone(),
        (Some(from), true) => format!("Handed off {from} result"),
        (None, true) if turn.items.len() == 1 => "Sent to 1 agent".to_owned(),
        (None, true) => format!("Sent to {} agents", turn.items.len()),
    };
    let reports: Vec<_> = turn
        .items
        .iter()
        .filter_map(|item| match &item.said {
            wire::Said::Report { status, .. } => {
                Some((item.title.as_str(), item.computer.as_str(), *status))
            }
            wire::Said::Sent { .. } => None,
        })
        .collect();
    let summary = match &turn.answer {
        Some(wire::Answer::Said { text } | wire::Answer::Failed { text }) => Some(text.clone()),
        Some(wire::Answer::Waits) => Some("Geni is writing an answer.".to_owned()),
        None => (!reports.is_empty()).then(|| summary(reports)),
    };
    shown::Turn {
        key: turn.id.clone(),
        asked,
        summary,
        items: items.collect(),
    }
}

/// Where someone left the chat of a Geni session.
#[derive(Default)]
pub struct Left<'a> {
    /// The linked sessions show.
    pub list: bool,
    /// The linked session that shows more about itself.
    pub inspect: Option<&'a str>,
    pub origin: bool,
}

/// The chat of one Geni session. `tasked` says whether an agent has a task.
pub fn chat(view: &wire::View, left: &Left, tasked: &dyn Fn(&wire::Key) -> bool) -> shown::Chat {
    let lead = &view.lead;
    let allowed = allowed(view);
    let standing = match () {
        () if lead.paused => shown::Standing::Paused,
        () if stopped(view) => shown::Standing::Unavailable,
        () if view.members.is_empty() => shown::Standing::Ready,
        () => shown::Standing::Coordinating,
    };
    let mut computers: Vec<_> = view.members.iter().map(|one| &one.agent.computer).collect();
    computers.sort();
    computers.dedup();
    let words = match () {
        () if lead.missing => wire::MISSING.to_owned(),
        () if stopped(view) => STOPPED.to_owned(),
        () if lead.paused => PAUSED.to_owned(),
        () => summary(view.members.iter().map(|one| {
            let agent = &one.agent;
            let status = match agent.closed {
                Some(wire::Closed::Offline) => AgentStatus::Offline,
                _ => agent.status,
            };
            (agent.title.as_str(), agent.computer.as_str(), status)
        })),
    };
    let running = |one: &wire::Member| {
        let closed = one.agent.closed;
        !matches!(closed, Some(wire::Closed::Offline | wire::Closed::Stopped))
    };
    let reports = allowed.then(|| {
        let members = view.members.iter();
        members
            .map(|one| shown::Report {
                key: key_text(&one.agent.key),
                mark: AgentMark::from(one.agent.provider),
                title: one.agent.title.clone(),
                computer: one.agent.computer.clone(),
                text: said(&one.agent),
                passes: running(one)
                    && view.members.iter().any(|other| {
                        other.agent.key != one.agent.key && closed(view, other).is_none()
                    }),
            })
            .collect()
    });
    let members = view.members.iter().map(|one| {
        let agent = &one.agent;
        let key = key_text(&agent.key);
        let offline = agent.closed == Some(wire::Closed::Offline);
        shown::Member {
            mark: AgentMark::from(agent.provider),
            title: agent.title.clone(),
            detail: format!("{} · {}", agent.provider.label(), agent.computer),
            state: if offline {
                State::Offline
            } else {
                state_of(agent.status)
            },
            phase: view::phase(&key),
            project: agent.project.clone(),
            open: left.inspect == Some(key.as_str()),
            summary: said(agent),
            task: tasked(&agent.key),
            reads: allowed,
            closed: closed(view, one).map(str::to_owned),
            key,
        }
    });
    let origin = view.origin.as_ref().map(|origin| shown::Origin {
        title: origin.title.clone(),
        lines: [&origin.asked, &origin.report]
            .into_iter()
            .flatten()
            .cloned()
            .collect(),
        open: left.origin,
    });
    shown::Chat {
        key: lead.session.to_string(),
        agent: format!("{} · {}", lead.provider.label(), view.computer),
        standing,
        computers: computers.len(),
        pauses: view.writes && !(lead.paused && stopped(view)),
        purpose: match lead.purpose.trim() {
            "" => format!("Coordinate {}", lead.name),
            purpose => purpose.to_owned(),
        },
        origin,
        summary: words,
        reports,
        manages: view.writes,
        plan: None,
        turns: view.turns.iter().map(turn).collect(),
        earlier: false,
        members: members.collect(),
        list: left.list,
        read_button: true,
    }
}

/// The turns before the ones that a host sends with the session.
#[derive(Default)]
pub struct Before {
    turns: Vec<wire::Turn>,
    /// Whether the host has more. None as long as nobody asked.
    more: Option<bool>,
}

impl Before {
    /// Puts a part before the others.
    pub fn receive(&mut self, mut turns: Vec<wire::Turn>, more: bool) {
        turns.retain(|turn| self.turns.iter().all(|known| known.id != turn.id));
        turns.append(&mut self.turns);
        self.turns = turns;
        self.more = Some(more);
    }

    /// A turn that left the latest ones stays with the earlier ones.
    pub fn follow(&mut self, last: &wire::View, view: &wire::View) {
        if self.more.is_none() {
            return;
        }
        let known = |turn: &wire::Turn| view.turns.iter().any(|row| row.id == turn.id);
        let first = view.turns.first().map_or(0, |turn| turn.at);
        let left = last
            .turns
            .iter()
            .filter(|turn| turn.at < first && !known(turn));
        self.turns.extend(left.cloned());
        // An agent that left takes its turns along, as on the host.
        let linked = |item: &wire::Item| {
            let mut members = view.members.iter();
            members.any(|member| member.agent.key == item.key)
        };
        self.turns
            .retain(|turn| !known(turn) && turn.items.iter().all(linked));
    }

    /// Adds them to the page.
    pub fn show(&self, view: &wire::View, chat: &mut shown::Chat) {
        chat.earlier = self.more.unwrap_or(view.earlier);
        chat.turns.splice(..0, self.turns.iter().map(turn));
    }

    /// The turn before which the next part ends.
    pub fn next(&self, view: &wire::View) -> String {
        let first = self.turns.first().or(view.turns.first());
        first.map(|turn| turn.id.clone()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linked_agent_keeps_its_name_through_the_page() {
        let here = wire::Key::here(7);
        let there = wire::Key {
            host: Some("studio-pc".into()),
            session: 12,
        };
        for key in [here, there] {
            assert_eq!(key_of(&key_text(&key)), Some(key));
        }
        assert_eq!(key_of("x"), None);
    }

    #[test]
    fn nobody_asks_a_session_whose_own_agent_stopped() {
        let view = |status| wire::View {
            lead: wire::Lead {
                session: 1,
                name: "Friday release".into(),
                purpose: String::new(),
                revision: 1,
                paused: false,
                missing: false,
                provider: togle_session::Provider::Codex,
                account: None,
                status,
                members: Vec::new(),
            },
            computer: "Studio PC".into(),
            project: "storefront".into(),
            origin: None,
            members: Vec::new(),
            turns: Vec::new(),
            earlier: false,
            writes: true,
            read_only: false,
            hidden: false,
        };
        let left = Left {
            list: false,
            inspect: None,
            origin: false,
        };
        let runs = view(AgentStatus::Idle);
        assert!(allowed(&runs));
        let stopped = view(AgentStatus::Stopped);
        assert!(!allowed(&stopped));
        let page = chat(&stopped, &left, &|_| false);
        assert_eq!(page.standing, shown::Standing::Unavailable);
        assert_eq!(page.summary, STOPPED);
    }

    #[test]
    fn an_instruction_goes_through_a_review_and_a_question_does_not() {
        for work in [
            "Fix the export dates",
            "please run the checks",
            "Update: staging",
            "write the release note",
        ] {
            assert!(asks_for_work(work), "{work}");
        }
        for question in [
            "What is the latest?",
            "Fix the export dates?",
            "Fixtures are missing",
            "pleaserun it",
            "Is staging ready",
        ] {
            assert!(!asks_for_work(question), "{question}");
        }
    }

    #[test]
    fn geni_says_what_the_linked_agents_need() {
        let working = ("Release checks", "VEGA", AgentStatus::Working);
        let waiting = ("Welcome screen", "My computer", AgentStatus::Waiting);
        let offline = ("Release checks", "VEGA", AgentStatus::Offline);
        let ready = ("Storefront", "My computer", AgentStatus::Ready);
        assert_eq!(summary([]), NOBODY);
        assert_eq!(summary([ready]), LATEST);
        assert_eq!(summary([ready, working]), WORKING);
        let left = ("Nightly build", "VEGA", AgentStatus::Watching);
        assert_eq!(summary([ready, left]), WORKING);
        assert_eq!(
            summary([working, waiting]),
            "Welcome screen needs attention before work can continue."
        );
        assert_eq!(
            summary([waiting, offline]),
            "VEGA is offline. Its last update is shown below."
        );
    }
}
