//! What a computer and a phone say about themselves on the Devices page.
use super::{Machine, PAUSED, Row};
use crate::{
    pages::computers::Computer,
    theme::Palette,
    ui::Symbol,
    view::{account_color, phase},
};
use togle_session::Service;

impl Machine {
    pub fn of(p: &'static Palette, computer: &Computer) -> Self {
        let accounts = computer.accounts.iter();
        let agents = computer.agents.iter();
        Self {
            key: computer.key(),
            symbol: computer.symbol(),
            name: computer.name.clone(),
            system: computer.system.clone(),
            online: (!computer.connects).then_some(computer.online),
            absent: None,
            impact: Some(impact(computer)),
            accounts: accounts
                .map(|(service, words)| (symbol(*service), words.clone()))
                .collect(),
            routines: computer.routines.clone(),
            sessions: agents
                .map(|agent| Row {
                    key: agent.place.name(),
                    mark: agent.mark,
                    title: agent.title.clone(),
                    account: agent
                        .account
                        .as_ref()
                        .map(|name| (account_color(p, name), name.clone())),
                    state: agent.state,
                    phase: phase(&agent.place),
                })
                .collect(),
            access: Vec::new(),
        }
    }

    /// `access` says for each computer what the phone may do there.
    pub fn phone(key: String, name: String, online: Option<bool>, access: Vec<String>) -> Self {
        Self {
            key,
            symbol: Symbol::Phone,
            name,
            system: "Phone".into(),
            online,
            absent: None,
            impact: None,
            accounts: Vec::new(),
            routines: Vec::new(),
            sessions: Vec::new(),
            access,
        }
    }

    /// The same device while nothing reaches it through Togle. What runs there
    /// goes on.
    pub fn paused(self) -> Self {
        Self {
            online: None,
            absent: Some(PAUSED),
            impact: None,
            accounts: Vec::new(),
            routines: Vec::new(),
            sessions: Vec::new(),
            access: Vec::new(),
            ..self
        }
    }

    /// A phone that has no part in the work, and why.
    pub fn absent_phone(key: String, name: String, why: &'static str) -> Self {
        Self {
            absent: Some(why),
            impact: Some("No work is shared with this phone.".into()),
            ..Self::phone(key, name, None, Vec::new())
        }
    }
}

/// What a phone may do on a computer.
pub fn access(computer: &str, terminal: bool, reads: bool) -> String {
    let words = match (terminal, reads) {
        (true, _) => "Tasks and terminal input",
        (false, true) => "Tasks and viewing",
        (false, false) => "Access off",
    };
    format!("{computer} · {words}")
}

fn symbol(service: Service) -> Symbol {
    match service {
        Service::Email => Symbol::Mail,
        Service::Slack => Symbol::Slack,
        Service::Jira => Symbol::Jira,
        Service::Github => Symbol::Branch,
        Service::Calendar => Symbol::Calendar2,
    }
}

/// What stops while this computer is off.
fn impact(computer: &Computer) -> String {
    let some = |count: usize, one: &str| match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        many => Some(format!("{many} {one}s")),
    };
    let accounts = computer.accounts.iter();
    let parts: Vec<_> = some(computer.active(), "active session")
        .into_iter()
        .chain(accounts.map(|(_, words)| words.clone()))
        .chain(some(computer.routines.len(), "scheduled task"))
        .collect();
    let what = match listed(&parts) {
        words if words.is_empty() => "remote input".into(),
        words => words,
    };
    if computer.connects {
        format!("Connecting to {}…", computer.name)
    } else if computer.online {
        format!("Going offline interrupts access to {what}.")
    } else {
        format!("Currently unavailable on {} · {what}.", computer.name)
    }
}

/// "one, two, and three"
fn listed(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [only] => only.clone(),
        [first, second] => format!("{first} and {second}"),
        [first @ .., last] => format!("{}, and {last}", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        pages::computers::{Agent, Place},
        view::State,
    };

    fn computer(online: bool, states: &[State]) -> Computer {
        let agents = states.iter().enumerate().map(|(index, state)| Agent {
            place: Place::Local(index as u64),
            title: "Fixture".into(),
            mark: None,
            maker: "Codex".into(),
            account: None,
            state: *state,
            archived: false,
            reads: true,
        });
        Computer {
            device: Some("vps".into()),
            name: "VEGA".into(),
            system: "Server".into(),
            server: true,
            online,
            connects: false,
            accounts: Vec::new(),
            routines: Vec::new(),
            agents: agents.collect(),
        }
    }

    #[test]
    fn a_computer_says_what_stops_without_it() {
        let mut one = computer(true, &[State::Waiting, State::Working, State::Idle]);
        one.accounts = vec![
            (Service::Email, "Work Email".into()),
            (Service::Calendar, "Work Calendar".into()),
        ];
        one.routines = vec!["Weekdays · 8:30 AM".into()];
        assert_eq!(
            impact(&one),
            "Going offline interrupts access to 2 active sessions, Work Email, Work Calendar, and 1 scheduled task."
        );
        assert_eq!(
            impact(&computer(true, &[State::Working, State::Idle])),
            "Going offline interrupts access to 1 active session."
        );
        assert_eq!(
            impact(&computer(true, &[])),
            "Going offline interrupts access to remote input."
        );
        assert_eq!(
            impact(&computer(false, &[])),
            "Currently unavailable on VEGA · remote input."
        );
        let connects = Computer {
            connects: true,
            ..computer(false, &[])
        };
        assert_eq!(impact(&connects), "Connecting to VEGA…");
    }

    #[test]
    fn a_paused_device_shows_no_work_that_nobody_can_reach() {
        let p = crate::theme::palette(&egui::Visuals::light());
        let one = Machine::of(p, &computer(false, &[State::Working])).paused();
        assert_eq!((one.absent, one.online), (Some("Access paused"), None));
        assert!(one.impact.is_none() && one.sessions.is_empty());
        assert_eq!(one.name, "VEGA");
    }

    #[test]
    fn a_list_reads_like_a_sentence() {
        let words = |count| {
            let parts = ["one", "two", "three"].map(str::to_owned);
            listed(&parts[..count])
        };
        assert_eq!(words(0), "");
        assert_eq!(words(1), "one");
        assert_eq!(words(2), "one and two");
        assert_eq!(words(3), "one, two, and three");
    }

    #[test]
    fn a_phone_shows_what_it_may_do() {
        let words = |terminal, reads| access("Studio PC", terminal, reads);
        assert_eq!(words(true, true), "Studio PC · Tasks and terminal input");
        assert_eq!(words(false, true), "Studio PC · Tasks and viewing");
        assert_eq!(words(false, false), "Studio PC · Access off");
    }
}
