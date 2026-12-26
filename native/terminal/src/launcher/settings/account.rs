//! Who is signed in, the AI of live meetings, and every AI account that Geni
//! can use on this computer.
use super::{Launcher, show};
use crate::{
    devices::DevicePress,
    launcher::{asked::Origin, refresh::Errand},
    plans::Feature,
};
use anyhow::{Result, bail};
use eframe::egui::Context;
use togle_native_terminal::{
    pages::{
        plans::{self, PlanPress},
        settings::{
            Block, Button, Line, Mark, Page, Part, Row, Section,
            accounts::{Connections, KeyUse, Step, Wish},
        },
    },
    ui::Symbol,
    view::Look,
};
use togle_session::{
    Action, Provider, Reply,
    account_plan::{Answer, PlanState},
};

#[derive(Clone, Debug, PartialEq)]
enum Press {
    Person(DevicePress),
    Plan(PlanPress),
    Voice,
    Ai(Step),
    /// Reads the AI connection again.
    Again,
    Geni,
}

/// The AI that writes live captions and answers in private during a meeting.
fn live<'a>(accounts: &Connections) -> Block<'a, Press> {
    let mic = || Mark::Symbol(Symbol::Mic);
    let row = match accounts.live() {
        // The list below says that Togle reads them.
        None if accounts.view().is_none() => None,
        Some(key) => Some(Row::new(format!("OpenAI · {}", key.name))
            .note("Writes live captions and transcripts of recordings.")
            .button(Button::new(
                Look::Text,
                "Disconnect",
                Press::Ai(Step::Disconnect(key.source.clone())),
            ))),
        None => Some(Row::new("No AI account connected")
            .note("Live captions need an OpenAI key. This computer can write the transcripts of recordings without one.")
            .button(Button::new(
                Look::Soft,
                "Connect OpenAI",
                Press::Ai(Step::AddKey(KeyUse::Live)),
            ))),
    };
    let geni = Row::new("Everyday Geni")
        .note("Chat, coordination, replies and meeting prep use the account below.")
        .button(Button::new(Look::Text, "Geni settings", Press::Geni));
    Block::new("Live meeting AI")
        .lines(row.map(|row| row.mark(mic()).into()))
        .lines(accounts.disconnecting(Press::Ai))
        .line(geni)
}

/// The microphone of Togle Studio, which is an app of its own.
fn studio<'a>(plan: &PlanState) -> Block<'a, Press> {
    let row = Row::new("Togle Microphone");
    let row = if plan.has(Feature::Studio) == Answer::Yes {
        row.note("Still in testing. If you have the Togle Studio app, choose this input in your call app.")
            .button(Button::new(Look::Text, "Voice & meetings", Press::Voice))
    } else {
        let explore = Press::Plan(PlanPress::Offer(Some(Feature::Studio)));
        row.note("Microphone cleanup for Togle and call apps. Still in testing.")
            .button(Button::new(Look::Text, "Explore Studio", explore))
    };
    Block::new("Togle Studio").line(row)
}

/// `plan` is nothing on a host that can't tell it. `accounts` says why the AI
/// accounts can't show.
fn page<'a>(
    person: Block<'a, Press>,
    plan: Option<&PlanState>,
    accounts: Result<&'a mut Connections, String>,
    storage: Option<String>,
) -> Page<'a, Press> {
    let mut page: Page<'a, Press> = vec![person.into()];
    page.extend(plan.map(|plan| plans::account(plan, Some(&Press::Plan)).into()));
    match accounts {
        Ok(accounts) => {
            page.push(live(accounts).into());
            page.extend(storage.map(|words| Block::default().line(Line::Warning(words)).into()));
            page.extend(accounts.parts(Press::Ai));
        }
        Err(words) => {
            let again = Button::new(Look::Soft, "Try again", Press::Again);
            let row = Row::new("Togle can’t read them now")
                .note(words)
                .button(again);
            page.push(Block::new("AI accounts").line(row).into());
        }
    }
    page.extend(plan.map(|plan| studio(plan).into()));
    page
}

impl Launcher {
    pub(super) fn show_account(&mut self, ctx: &Context) -> bool {
        self.devices.refresh(ctx, &mut self.client);
        let leaves = self.client.supports_sign_out();
        let plan = self.plans.shown().cloned();
        let pro = self.plan().pro();
        let person = self.devices.person(leaves, pro, Press::Person);
        let storage = self.geni.storage_problem();
        let mut accounts = self.geni.accounts(&mut self.client);
        if let Ok(accounts) = &mut accounts {
            accounts.settle(ctx);
        }
        let mut page = page(person, plan.as_ref(), accounts, storage);
        let says = self.asked.says(Origin::Geni);
        page.extend(says.map(|says| Part::About(says.into())));
        let (pressed, close) = show(ctx, &mut self.settings.place, page);
        for press in pressed {
            match press {
                Press::Person(press) => {
                    self.devices.take(press, ctx, &mut self.client);
                    self.plans.account_changed();
                }
                Press::Plan(PlanPress::Offer(feature)) => self.offer(feature),
                Press::Plan(PlanPress::Again) => self.plans.again(),
                Press::Voice => self.settings.place.open(Section::Voice),
                Press::Geni => self.settings.place.open(Section::Geni),
                Press::Again => self.geni.connect_again(),
                Press::Ai(step) => {
                    if let Some(wish) = self.geni.change_accounts(step, &mut self.client) {
                        let done = self.sign_in_for_geni(ctx, wish);
                        if let Err(error) = done {
                            self.geni.account_failed(error.to_string());
                        }
                    }
                    ctx.request_repaint();
                }
            }
        }
        close
    }

    /// ChatGPT signs in through Codex, in a terminal on the Sessions page.
    pub(super) fn sign_in_for_geni(&mut self, ctx: &Context, wish: Wish) -> Result<()> {
        let id = match wish {
            Wish::Visit(page) => {
                ctx.open_url(eframe::egui::OpenUrl::new_tab(page));
                return Ok(());
            }
            Wish::SignIn(id) => id,
            Wish::Add { name, default } => {
                // A second press adds no second account.
                if self.settings.adds.is_none() {
                    let (provider, id) = (Provider::Codex, None);
                    let save = Action::SaveProfile { provider, id, name };
                    let save = Errand::start(&mut self.client, save);
                    self.settings.adds = Some((save, default));
                }
                return self.added_for_geni(ctx);
            }
        };
        self.sign_in_with_codex(ctx, id);
        Ok(())
    }

    /// Goes on with the sign-in once the host has the new account.
    fn added_for_geni(&mut self, ctx: &Context) -> Result<()> {
        let adds = self.settings.adds.as_ref();
        let Some(reply) = adds.and_then(|(adds, _)| adds.take(&self.client)) else {
            return Ok(());
        };
        let default = self
            .settings
            .adds
            .take()
            .is_some_and(|(_, default)| default);
        match reply? {
            Reply::Profile(profile) => {
                self.reload_setup();
                if default {
                    self.geni.use_account(profile.id.clone());
                }
                self.sign_in_with_codex(ctx, profile.id);
                Ok(())
            }
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Togle gave an unknown answer. Update it and try again"),
        }
    }

    /// The same for an account that the host needed longer for. Someone who
    /// left the settings meanwhile finds it in the list and signs in there.
    pub(super) fn settle_accounts(&mut self, ctx: &Context) {
        if let Err(error) = self.added_for_geni(ctx) {
            self.geni.account_failed(error.to_string());
        }
    }

    /// Its terminal opens in front once the sign-in runs.
    fn sign_in_with_codex(&mut self, ctx: &Context, id: String) {
        let device_code = false;
        let sign_in = Action::SignInCodex { id, device_code };
        self.request(ctx, Origin::Geni, sign_in);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::settings::Bench;
    use togle_session::geni_connections::{Command, Row as Account, Service, Source, State, View};

    fn account(id: &str, name: &str, service: Option<Service>) -> Account {
        let source = match service {
            Some(_) => Source::Connection(id.into()),
            None => Source::Profile(id.into()),
        };
        Account {
            source,
            name: name.into(),
            service,
            local: false,
            address: None,
            model: service.map(|_| "model-one".into()),
            state: State::Connected,
            default: service.is_none(),
            spaces: Vec::new(),
        }
    }

    fn known(rows: Vec<Account>) -> Connections {
        let mut accounts = Connections::default();
        assert!(matches!(accounts.take_request(), Some(Command::List)));
        accounts.receive(View {
            at: "one".into(),
            rows,
            routes: Vec::new(),
            check: None,
            models: None,
            space: None,
        });
        accounts
    }

    #[test]
    fn a_meeting_shows_its_own_key_and_asks_before_it_goes() {
        let plan = account("main", "Personal", None);
        let mut accounts = known(vec![plan, account("talks", "Talks", Some(Service::OpenAi))]);
        let mut wish = None;
        let mut frame = |ctx: &Context, place: &mut _| {
            let page = page(Block::default(), None, Ok(&mut accounts), None);
            for press in show(ctx, place, page).0 {
                if let Press::Ai(step) = press {
                    wish = accounts.act(step).or(wish.take());
                }
            }
        };
        let mut bench = Bench::new(Section::Account);
        bench.show(&mut frame);
        assert!(bench.says("OpenAI · Talks") && bench.says("ChatGPT · Signed in · Geni uses it"));
        bench.press("Disconnect", &mut frame);
        assert!(bench.says("Remove Talks from this computer?"));
        bench.press("Keep", &mut frame);
        assert!(!bench.says("Remove Talks from this computer?"));
        bench.press("Disconnect", &mut frame);
        bench.press("Remove connection", &mut frame);
        let sent = accounts.take_request();
        assert!(matches!(sent, Some(Command::List | Command::Remove { .. })));
        assert!(wish.is_none());
    }

    #[test]
    fn a_host_that_cannot_keep_accounts_says_so() {
        let mut bench = Bench::new(Section::Account);
        let words = "Update Togle on this computer to manage its AI accounts.";
        bench.show(&mut |ctx, place| {
            let page = page(Block::default(), None, Err(words.into()), None);
            show(ctx, place, page);
        });
        assert!(bench.says(words) && !bench.says("Live meeting AI"));
    }
}
