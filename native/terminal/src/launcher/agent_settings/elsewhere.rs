//! The agents and profiles of a paired computer. That computer decides what
//! this one may change there.
use super::Press;
use crate::launcher::refresh;
use eframe::egui::Context;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::settings::{Button, Line},
    ui::agent_caption,
    view::Look,
};
use togle_session::{
    Action, AgentProfile, CODEX_DEVICE_PAGE, DeviceAgentRequest, DeviceAgentResult,
    DeviceAgentSetup, DeviceSignIn, DeviceSignInState, Provider, Reply, TaskAccount,
    launch::ProfileChoice,
};

const UNCLEAR: &str =
    "The computer did not confirm the change. Check its profiles before retrying.";

/// A request that is under way.
struct Ask {
    ticket: u64,
    /// Someone changes something there.
    changes: bool,
    /// That is the name of a profile.
    saves: bool,
}

pub(super) struct Elsewhere {
    pub device: String,
    /// What it reported last, with what someone chose since then.
    pub setup: Option<DeviceAgentSetup>,
    pub problem: Option<String>,
    /// The problem is about something that someone did. It stays until the
    /// next press.
    refused: bool,
    sign_in: Option<DeviceSignIn>,
    asks: Vec<Ask>,
    /// The ticket of the last request that tells about the profiles.
    latest: u64,
    asked: Option<Instant>,
    saved: bool,
}

impl Elsewhere {
    pub fn new(device: String) -> Self {
        Self {
            device,
            setup: None,
            problem: None,
            refused: false,
            sign_in: None,
            asks: Vec::new(),
            latest: 0,
            asked: None,
            saved: false,
        }
    }

    /// A name is on its way to the computer.
    pub fn saving(&self) -> bool {
        self.asks.iter().any(|ask| ask.saves)
    }

    /// Whether the computer took the last name. It says so once.
    pub fn saved(&mut self) -> bool {
        std::mem::take(&mut self.saved)
    }

    /// Reads answers and keeps the list current while it shows.
    pub fn refresh(&mut self, ctx: &Context, client: &mut Client) {
        self.receive(client);
        if !self.asks.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        let pending = self.sign_in.as_ref().filter(|own| own.state.is_pending());
        let installs = |setup: &DeviceAgentSetup| setup.agents.iter().any(|own| own.installing);
        let every = if pending.is_some() || self.setup.as_ref().is_some_and(installs) {
            Duration::from_secs(2)
        } else {
            Duration::from_secs(12)
        };
        let left = self
            .asked
            .map_or(Duration::ZERO, |at| every.saturating_sub(at.elapsed()));
        if !left.is_zero() {
            ctx.request_repaint_after(left);
            return;
        }
        let request = match pending {
            Some(own) => DeviceAgentRequest::SignInStatus {
                profile: own.profile.clone(),
            },
            None => DeviceAgentRequest::Inventory,
        };
        self.start(client, request);
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    /// Asks for a change and shows it at once.
    pub fn ask(&mut self, client: &mut Client, request: DeviceAgentRequest) {
        (self.problem, self.refused) = (None, false);
        if let (
            DeviceAgentRequest::ChooseProfile {
                provider,
                id,
                choice,
            },
            Some(setup),
        ) = (&request, &mut self.setup)
        {
            choose(setup, *provider, id, *choice);
        }
        self.start(client, request);
    }

    fn start(&mut self, client: &mut Client, request: DeviceAgentRequest) {
        let saves = matches!(
            request,
            DeviceAgentRequest::AddProfile { .. } | DeviceAgentRequest::RenameProfile { .. }
        );
        let changes = request.mutates();
        let signs = matches!(
            request,
            DeviceAgentRequest::SignIn { .. }
                | DeviceAgentRequest::SignInStatus { .. }
                | DeviceAgentRequest::CancelSignIn { .. }
        );
        self.asked = Some(Instant::now());
        // What it reads now can be from before this. A change still counts.
        self.asks.retain(|ask| ask.changes);
        let device = self.device.clone();
        let action = Action::StartDeviceAgentRequest { device, request };
        let problem = match refresh::call(client, action) {
            Ok(Reply::DeviceReadTicket(ticket)) => {
                if !signs {
                    self.latest = ticket;
                }
                self.asks.push(Ask {
                    ticket,
                    changes,
                    saves,
                });
                return;
            }
            Ok(Reply::Error(error)) => error,
            Ok(_) => UNCLEAR.into(),
            Err(error) => error.to_string(),
        };
        self.fail(problem, changes);
    }

    fn fail(&mut self, problem: String, changes: bool) {
        self.problem = Some(problem);
        self.refused |= changes;
        if changes {
            // What it did not take still shows. Ask what is there now.
            self.asked = None;
        }
    }

    fn receive(&mut self, client: &mut Client) {
        for ask in std::mem::take(&mut self.asks) {
            let ticket = ask.ticket;
            let reply = refresh::call(client, Action::DeviceRead { ticket });
            if matches!(reply, Ok(Reply::DeviceReadPending)) {
                self.asks.push(ask);
                continue;
            }
            let result = match reply {
                Ok(Reply::DeviceAgentResult(result)) => result,
                Ok(Reply::Error(error)) => DeviceAgentResult::Error(error),
                _ => DeviceAgentResult::Error(UNCLEAR.into()),
            };
            self.answer(&ask, result);
        }
    }

    fn answer(&mut self, ask: &Ask, result: DeviceAgentResult) {
        match result {
            DeviceAgentResult::Setup(setup) => {
                // An older answer lacks what someone chose since then.
                if ask.ticket == self.latest {
                    self.setup = Some(setup);
                }
                if !self.refused {
                    self.problem = None;
                }
                self.saved |= ask.saves;
            }
            DeviceAgentResult::SignIn(sign_in) => self.sign_in = Some(sign_in),
            DeviceAgentResult::Unavailable => {
                let words = "This computer can’t manage its agents from here.";
                self.fail(words.into(), ask.changes);
            }
            DeviceAgentResult::Error(error) => {
                self.fail(error, ask.changes);
                self.asked = None;
            }
            DeviceAgentResult::Arranged
            | DeviceAgentResult::Started(_)
            | DeviceAgentResult::Folders(_)
            | DeviceAgentResult::FolderCreated(_) => self.fail(UNCLEAR.into(), ask.changes),
        }
    }

    /// The sign-in that someone started here, with the code for ChatGPT.
    pub fn sign_in_lines(&self) -> Option<Vec<Line<'static, Press>>> {
        let sign_in = self.sign_in.as_ref()?;
        let mut lines = Vec::new();
        let profiles = self.setup.iter().flat_map(|setup| &setup.profiles);
        let mut own =
            profiles.filter(|row| row.provider == Provider::Codex && row.id == sign_in.profile);
        if let Some(profile) = own.next() {
            lines.push(Line::Strong(agent_caption(
                Provider::Codex,
                Some(&profile.name),
            )));
        }
        lines.push(Line::Text(
            match sign_in.state {
                DeviceSignInState::Starting => "Requesting a sign-in code…",
                DeviceSignInState::Waiting => "Enter this code in ChatGPT and approve the sign-in.",
                DeviceSignInState::Canceling => "Canceling sign-in…",
                DeviceSignInState::Canceled => "Sign-in canceled.",
                DeviceSignInState::Connected => "Signed in. New sessions can use this profile.",
                DeviceSignInState::Failed => {
                    "Codex could not verify the sign-in. Check the account on that computer, then try again."
                }
                DeviceSignInState::Expired => "The sign-in code expired. Request a new code.",
            }
            .into(),
        ));
        let mut buttons = Vec::new();
        if let Some(code) = &sign_in.code {
            lines.push(Line::Strong(code.0.clone()));
            let copy = Press::CopyCode(code.0.clone());
            buttons.push(Button::new(Look::Soft, "Copy code", copy));
            let page = Press::Visit(CODEX_DEVICE_PAGE);
            buttons.push(Button::new(Look::Text, "Continue in ChatGPT", page));
        }
        if sign_in.state.is_pending() && sign_in.state != DeviceSignInState::Canceling {
            let cancel = Press::CancelSignIn(sign_in.profile.clone());
            buttons.push(Button::new(Look::Plain, "Cancel sign-in", cancel));
        }
        if !buttons.is_empty() {
            lines.push(Line::Buttons(buttons));
        }
        Some(lines)
    }
}

/// Moves a profile the way its computer will do it.
fn choose(setup: &mut DeviceAgentSetup, provider: Provider, id: &str, choice: ProfileChoice) {
    let own = |row: &AgentProfile| row.provider == provider && row.id == id;
    let take = |rows: &mut Vec<AgentProfile>| {
        let at = rows.iter().position(own)?;
        Some(rows.remove(at))
    };
    let found = take(&mut setup.profiles).or_else(|| take(&mut setup.hidden));
    let Some(profile) = found else {
        return;
    };
    let key = profile.schedule_key();
    let account = TaskAccount::of(&profile.name);
    let rows = &setup.profiles;
    if let Some(defaults) = &mut setup.defaults {
        let of = |key: &String| {
            let mut rows = rows.iter();
            let one = rows.find(|one| one.schedule_key() == *key);
            one.and_then(|one| TaskAccount::of(&one.name))
        };
        let first = choice == ProfileChoice::First && account.is_some();
        defaults.retain(|one| *one != key && !(first && of(one) == account));
        if first {
            defaults.push(key);
            setup.profiles.push(profile);
            return;
        }
    }
    match choice {
        ProfileChoice::First => setup.profiles.insert(0, profile),
        ProfileChoice::Hide => setup.hidden.push(profile),
        ProfileChoice::Offer => setup.profiles.push(profile),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up_host::Held;

    fn setup() -> DeviceAgentSetup {
        let profile = |id: &str| AgentProfile {
            provider: Provider::Claude,
            id: id.into(),
            name: id.into(),
        };
        DeviceAgentSetup {
            create_tasks: false,
            browse_folders: false,
            plans: false,
            folder: "Project".into(),
            agents: Vec::new(),
            profiles: vec![profile("a"), profile("b")],
            hidden: Vec::new(),
            profile_choices: true,
            defaults: None,
            terminals: None,
        }
    }

    fn ids(rows: &[AgentProfile]) -> Vec<String> {
        rows.iter().map(|row| row.id.clone()).collect()
    }

    fn shown(there: &Elsewhere) -> Vec<String> {
        ids(&there.setup.as_ref().unwrap().profiles)
    }

    fn first(id: &str) -> DeviceAgentRequest {
        DeviceAgentRequest::ChooseProfile {
            provider: Provider::Claude,
            id: id.into(),
            choice: ProfileChoice::First,
        }
    }

    /// How often the host heard of a request for the other computer.
    fn starts(host: &Held) -> usize {
        let asked = host.asked();
        let starts = asked.iter().filter(|name| *name != "DeviceRead");
        starts.count()
    }

    #[test]
    fn a_choice_that_another_computer_refuses_goes_back_with_a_note() {
        for (answer, note) in [
            (Some("The profile is gone."), "The profile is gone."),
            (None, UNCLEAR),
        ] {
            let host = Held::start(move |action| {
                Some(match action {
                    Action::StartDeviceAgentRequest { request, .. } if request.mutates() => {
                        Reply::DeviceReadTicket(1)
                    }
                    Action::StartDeviceAgentRequest { .. } => Reply::DeviceReadTicket(2),
                    Action::DeviceRead { ticket: 1 } => {
                        Reply::DeviceAgentResult(DeviceAgentResult::Error(answer?.into()))
                    }
                    _ => Reply::DeviceAgentResult(DeviceAgentResult::Setup(setup())),
                })
            });
            let (mut client, _window) = host.client();
            let ctx = Context::default();
            let mut there = Elsewhere::new("peer".into());
            there.setup = Some(setup());
            there.ask(&mut client, first("b"));
            for _ in 0..20 {
                there.refresh(&ctx, &mut client);
                assert_eq!(shown(&there), ["b", "a"]);
            }
            host.hold(false);
            Held::until(|| {
                there.refresh(&ctx, &mut client);
                (shown(&there) == ["a", "b"]).then_some(())
            });
            // The list that it reads again leaves the note.
            assert_eq!(there.problem.as_deref(), Some(note));
            // The choice went out once, and then the question what is there.
            assert_eq!(starts(&host), 2);
        }
    }

    #[test]
    fn an_older_answer_leaves_the_newer_choice() {
        let mut there = Elsewhere::new("peer".into());
        there.setup = Some(setup());
        there.latest = 2;
        let ask = |ticket| Ask {
            ticket,
            changes: true,
            saves: false,
        };
        choose(
            there.setup.as_mut().unwrap(),
            Provider::Claude,
            "b",
            ProfileChoice::First,
        );
        there.answer(&ask(1), DeviceAgentResult::Setup(setup()));
        assert_eq!(shown(&there), ["b", "a"]);
        there.answer(&ask(2), DeviceAgentResult::Setup(setup()));
        assert_eq!(shown(&there), ["a", "b"]);
    }

    #[test]
    fn a_choice_shows_at_once_the_way_the_other_computer_will_report_it() {
        let mut setup = setup();
        choose(&mut setup, Provider::Claude, "b", ProfileChoice::First);
        assert_eq!(ids(&setup.profiles), ["b", "a"]);
        choose(&mut setup, Provider::Claude, "b", ProfileChoice::Hide);
        assert_eq!(
            (ids(&setup.profiles), ids(&setup.hidden)),
            (vec!["a".into()], vec!["b".into()])
        );
        choose(&mut setup, Provider::Codex, "b", ProfileChoice::Offer);
        assert_eq!(ids(&setup.hidden), ["b"]);
        choose(&mut setup, Provider::Claude, "b", ProfileChoice::Offer);
        assert_eq!(ids(&setup.profiles), ["a", "b"]);

        // One that keeps a default for each account.
        setup.defaults = Some(Vec::new());
        for (row, name) in setup.profiles.iter_mut().zip(["Work", "Work 2"]) {
            name.clone_into(&mut row.name);
        }
        for (id, chosen) in [("b", "claude:b"), ("a", "claude:a")] {
            choose(&mut setup, Provider::Claude, id, ProfileChoice::First);
            assert_eq!(setup.defaults.as_ref().unwrap(), &[chosen]);
        }
        choose(&mut setup, Provider::Claude, "a", ProfileChoice::Hide);
        assert_eq!(setup.defaults, Some(Vec::new()));
    }
}
