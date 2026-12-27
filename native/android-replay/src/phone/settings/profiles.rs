//! The agent profiles of the computers. The phone reads them, and only a
//! computer changes them.
use super::{super::Operation, Phone, Press};
use std::{collections::BTreeMap, time::Instant};
use togle_native_terminal::{
    pages::settings::{Block, Button, Mark, Page, Part, Pick, Row, Section, Seg, Word},
    ui::Symbol,
    view::Look,
};
use togle_session::{AgentProfile, DeviceAgentResult, DeviceAgentSetup, TaskAccount};

#[derive(Default)]
pub(in crate::phone) struct Profiles {
    /// The computer whose profiles show. None is the first.
    pub computer: Option<String>,
    /// What each computer said, or why nobody knows.
    known: BTreeMap<String, Result<Box<DeviceAgentSetup>, String>>,
    /// The computer that has not answered yet.
    pub asked: Option<String>,
}

impl Profiles {
    /// Whether the next setup of this computer belongs to the settings.
    pub fn waits_for(&self, device: &str) -> bool {
        self.asked.as_deref() == Some(device)
    }

    pub fn take(&mut self, name: &str, result: DeviceAgentResult) {
        let Some(device) = self.asked.take() else {
            return;
        };
        let known = match result {
            DeviceAgentResult::Setup(setup) => Ok(Box::new(setup)),
            DeviceAgentResult::Error(problem) => Err(problem),
            _ => Err(private(name)),
        };
        self.known.insert(device, known);
    }

    /// Says whether the request that failed was one of these.
    pub fn failed(&mut self, problem: &str) -> bool {
        let Some(device) = self.asked.take() else {
            return false;
        };
        self.known.insert(device, Err(problem.to_owned()));
        true
    }

    /// The answer is lost, so the page asks again.
    pub fn interrupted(&mut self) {
        self.asked = None;
    }

    pub fn again(&mut self) {
        self.known.retain(|_, known| known.is_ok());
    }
}

fn private(name: &str) -> String {
    format!("{name} doesn’t share its profiles with this phone.")
}

/// A computer to choose.
struct Seat {
    device: String,
    name: String,
    symbol: Symbol,
    online: bool,
    /// It lets this phone start agents, so it tells their profiles.
    shares: bool,
}

/// What the page knows about the chosen computer.
enum Found<'a> {
    Away,
    Private,
    Reading,
    Failed(&'a str),
    Known(&'a DeviceAgentSetup),
}

fn row(profile: &AgentProfile, offered: bool, first: bool) -> Row<'static, Press> {
    let agent = profile.provider.label();
    let state = match offered {
        false => " · Removed from launcher",
        true if first => " · Default",
        true => "",
    };
    let words = if offered { "Remove" } else { "Restore" };
    let edit = Button::icon(Symbol::Pencil, format!("Edit {}", profile.name), None);
    let remove = Button::new(Look::Text, words, None).label(format!("{words} {}", profile.name));
    let row = Row::new(profile.name.clone())
        .mark(Mark::Agent(profile.provider.into()))
        .note(format!("{agent}{state}"));
    let row = if offered { row.button(edit) } else { row };
    row.button(remove)
}

/// The profiles of an account, or the ones without one.
fn block(setup: &DeviceAgentSetup, account: Option<TaskAccount>) -> Block<'static, Press> {
    // An older computer keeps no default for an account, so its profiles
    // stay together.
    let accounts = setup.defaults.is_some();
    let own = |profile: &&AgentProfile| {
        let of = TaskAccount::of(&profile.name).filter(|_| accounts);
        of == account
    };
    let first = account.and_then(|account| setup.defaults().of(account));
    let is_first = |profile: &AgentProfile| match account {
        Some(_) => first == Some(profile),
        None => {
            let mut same = setup.profiles.iter();
            same.find(|one| one.provider == profile.provider) == Some(profile)
        }
    };
    let offered = setup.profiles.iter().filter(own);
    let hidden = setup.hidden.iter().filter(own);
    let starts = setup.installed().into_iter().filter(own).count();
    let rows = offered
        .map(|profile| row(profile, true, is_first(profile)))
        .chain(hidden.map(|profile| row(profile, false, false)));
    let title = match account {
        Some(account) => account.label(),
        None if accounts => "Other profiles",
        None => "Profiles",
    };
    let pick = first.filter(|_| starts > 1).map(|first| {
        Pick::new(format!("Default {title} profile"), None, Vec::new())
            .hint(first.name.clone())
            .enabled(false)
    });
    Block::new(title).pick(pick).lines(rows.map(Into::into))
}

fn page(seats: &[Seat], chosen: usize, found: Found<'_>) -> Page<'static, Press> {
    let Some(seat) = seats.get(chosen) else {
        return vec![Part::About(
            "No computer is sharing its profiles here.".into(),
        )];
    };
    let options = seats.iter().map(|seat| {
        let press = Press::ProfilesOf(seat.device.clone());
        (seat.name.clone(), Some(seat.symbol), press)
    });
    let mut page = vec![
        Part::Seg(Seg {
            label: "Profile computer".into(),
            chosen,
            options: options.collect(),
        }),
        Part::About("Manage profiles from the desktop.".into()),
    ];
    let name = &seat.name;
    let setup = match found {
        Found::Known(setup) => setup,
        Found::Away => {
            page.push(Part::About(format!("{name} is offline.")));
            return page;
        }
        Found::Private => {
            page.push(Part::About(private(name)));
            return page;
        }
        Found::Reading => {
            page.push(Part::About(format!("Reading the profiles on {name}…")));
            return page;
        }
        Found::Failed(problem) => {
            page.push(Part::Small(vec![
                Word::Plain(format!("{problem} ")),
                Word::Link("Try again".into(), Press::ReadProfiles),
            ]));
            return page;
        }
    };
    let accounts = TaskAccount::ALL.map(Some).into_iter().chain([None]);
    let blocks = accounts.map(|account| block(setup, account));
    page.extend(blocks.filter(|one| !one.is_empty()).map(Part::from));
    if setup.profiles.is_empty() && setup.hidden.is_empty() {
        page.push(Part::About(format!("{name} has no agent profile yet.")));
    }
    let add = Button::new(Look::Soft, "Add agent profile", None).symbol(Symbol::Plus);
    page.push(add.into());
    page.push(Part::Small(vec![
        Word::Plain("Changes apply to future launches. Open terminals and ".into()),
        Word::Link("connected tools".into(), Press::Tools),
        Word::Plain(" keep their profiles.".into()),
    ]));
    page
}

impl Phone {
    fn seats(&self) -> (Vec<Seat>, usize) {
        let now = Instant::now();
        let starting = self.agents.starting(now);
        let seats = self.computers(now).into_iter().map(|computer| {
            let device = computer.key();
            Seat {
                shares: starting.iter().any(|(id, _)| *id == device),
                symbol: computer.symbol(),
                name: computer.name,
                online: computer.online,
                device,
            }
        });
        let seats: Vec<_> = seats.collect();
        let chosen = self.prefs.profiles.computer.as_ref();
        let at = seats.iter().position(|seat| Some(&seat.device) == chosen);
        (seats, at.unwrap_or_default())
    }

    pub(super) fn profiles_page(&self) -> Page<'static, Press> {
        let (seats, chosen) = self.seats();
        let found = match seats.get(chosen) {
            None => Found::Private,
            Some(seat) => match self.prefs.profiles.known.get(&seat.device) {
                Some(Ok(setup)) => Found::Known(setup),
                _ if !seat.online => Found::Away,
                Some(Err(problem)) => Found::Failed(problem),
                None if !seat.shares => Found::Private,
                None => Found::Reading,
            },
        };
        page(&seats, chosen, found)
    }

    /// Asks the chosen computer once, as soon as the connection is free.
    pub(in crate::phone) fn follow_profiles(&mut self) {
        let shown = self.settings.section(true) == Some(Section::Profiles);
        if !self.account_open || !shown || self.prefs.profiles.asked.is_some() {
            return;
        }
        let (seats, chosen) = self.seats();
        let Some(seat) = seats.into_iter().nth(chosen) else {
            return;
        };
        let read = self.prefs.profiles.known.contains_key(&seat.device);
        if read || !seat.online || !seat.shares {
            return;
        }
        if self.pending.is_some() {
            self.needs_connection(&seat.device);
            return;
        }
        self.run_quietly(Operation::PlanSetup(seat.device.clone()));
        if self.pending.is_some() {
            self.prefs.profiles.asked = Some(seat.device);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use togle_session::Provider;

    fn profile(provider: Provider, name: &str) -> AgentProfile {
        AgentProfile {
            id: name.to_lowercase(),
            provider,
            name: name.into(),
        }
    }

    fn setup(defaults: Option<Vec<String>>) -> DeviceAgentSetup {
        serde_json::from_value(json!({
            "folder": "storefront",
            "agents": [agent(Provider::Codex), agent(Provider::Claude)],
            "profiles": [
                profile(Provider::Codex, "Work"),
                profile(Provider::Claude, "Work 2"),
                profile(Provider::Claude, "Personal"),
                profile(Provider::Codex, "Night shift"),
            ],
            "hidden": [profile(Provider::Codex, "Personal old")],
            "defaults": defaults,
        }))
        .unwrap()
    }

    fn agent(provider: Provider) -> Value {
        json!({"provider": provider, "installed": true, "can_install": false,
            "installing": false})
    }

    #[test]
    fn a_lost_answer_is_asked_for_again_and_a_refusal_says_why() {
        let mut profiles = Profiles {
            asked: Some("pc".into()),
            ..Profiles::default()
        };
        assert!(profiles.waits_for("pc") && !profiles.waits_for("vps"));
        profiles.interrupted();
        assert!(!profiles.failed("Later"), "nobody waits any more");
        assert!(profiles.known.is_empty());

        profiles.asked = Some("pc".into());
        profiles.take("Studio PC", DeviceAgentResult::Unavailable);
        let refused = profiles.known["pc"].as_ref().unwrap_err();
        assert_eq!(
            refused,
            "Studio PC doesn’t share its profiles with this phone."
        );
        profiles.again();
        assert!(profiles.known.is_empty());

        profiles.asked = Some("pc".into());
        profiles.take("Studio PC", DeviceAgentResult::Setup(setup(None)));
        profiles.again();
        assert!(profiles.known["pc"].is_ok(), "what is known stays");
    }

    #[test]
    fn an_older_computer_lists_its_profiles_together() {
        assert!(block(&setup(None), Some(TaskAccount::Work)).is_empty());
        assert!(!block(&setup(None), None).is_empty());
        let newer = setup(Some(Vec::new()));
        for account in [Some(TaskAccount::Work), Some(TaskAccount::Personal), None] {
            assert!(!block(&newer, account).is_empty());
        }
    }
}
