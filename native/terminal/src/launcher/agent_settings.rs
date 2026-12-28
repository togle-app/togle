//! Settings → Agent profiles: the accounts that new work can start with, and
//! the agents of a computer with the commands that start them.
use super::{Launcher, Page as Tab, SettingsSection, asked::Origin, install_lines, settings::show};
use eframe::egui::Context;
use elsewhere::Elsewhere;
use std::time::{Duration, Instant};
use togle_native_terminal::{
    agent_setup::megabytes,
    pages::settings::{
        Block, Button, End, Field, Line, Mark, Page, Part, Pick, Row, Section, Seg, Word,
    },
    ui::{AgentMark, Symbol, agent_caption},
    view::Look,
};
use togle_session::{
    Action, AgentDirectory, AgentProfile, DeviceAgentRequest, DeviceAgentSetup, InstallProgress,
    ListedAgent, LocalSetup, ManagedAgentVersion, Provider, TASK_WORDS, TaskAccount, TerminalAgent,
    launch::{Defaults, ProfileChoice},
};

mod elsewhere;
#[cfg(test)]
mod tests;

/// The longest name of a profile that someone can type here.
const NAME: usize = 45;
/// The longest name of an agent with a command of its own.
const PROGRAM_NAME: usize = 40;
const COMMAND: usize = 500;

#[derive(Default)]
pub(super) struct AgentSettings {
    /// The paired computer whose agents show. None is this one.
    elsewhere: Option<Elsewhere>,
    form: Option<Form>,
    removing: Option<(ListedAgent, String)>,
    deleting: Option<AgentProfile>,
    error: Option<String>,
    /// What this computer does for the last press.
    waits: Option<&'static str>,
    /// The agent whose install line is in the clipboard, and since when.
    copied: Option<(Provider, Instant)>,
}

struct Form {
    /// This computer makes the change that it asks for.
    sent: bool,
    about: About,
    /// The account of a new profile. Its name carries it from then on.
    account: TaskAccount,
    name: String,
    command: String,
}

/// What a form is about.
#[derive(Clone, Debug, PartialEq)]
enum About {
    New(Kind),
    Profile(Provider, String, String),
    Program(TerminalAgent),
}

/// What someone can add.
#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Profile(Provider),
    /// An agent that Togle found, by its id.
    Found(String),
    /// An agent that someone took off the lists.
    Removed(Provider),
    /// An agent by the command that starts it.
    Command,
}

#[derive(Clone, Debug, PartialEq)]
enum Press {
    /// Shows the agents of another computer.
    Computer(Option<String>),
    First(Provider, String),
    Hide(Provider, String),
    Offer(Provider, String),
    Delete(AgentProfile),
    ConfirmDelete(AgentProfile),
    Add,
    Kind(Kind),
    Account(TaskAccount),
    Rename(Provider, String, String),
    Command(TerminalAgent),
    Save,
    Cancel,
    SignIn(Provider, String, bool),
    CancelSignIn(String),
    Install(Provider),
    Copy(Provider),
    CopyCode(String),
    Visit(&'static str),
    Remove(ListedAgent, String),
    Keep,
    Removal,
    Restore(ListedAgent),
    /// Goes to the connected tools.
    Tools,
}

/// What the host of the computer has to do.
#[derive(Clone, Debug, PartialEq)]
enum Change {
    Save(Provider, Option<String>, String),
    Choose(Provider, String, ProfileChoice),
    Delete(AgentProfile),
    Install(Provider),
    SignIn(Provider, String, bool),
    CancelSignIn(String),
    Command(Option<String>, String, String),
    List(ListedAgent, bool),
}

/// What a press asks for outside of this page.
#[derive(Clone, Debug, PartialEq)]
enum Wish {
    Change(Change),
    Clipboard(String),
    Visit(&'static str),
    Tools,
}

impl Change {
    /// The same for this computer.
    fn here(self) -> Action {
        match self {
            Self::Save(provider, id, name) => Action::SaveProfile { provider, id, name },
            Self::Delete(profile) => Action::DeleteProfile { profile },
            Self::Choose(provider, id, choice) => Action::ChooseProfile {
                provider,
                id,
                choice,
            },
            Self::Install(provider) => Action::InstallAgent { provider },
            Self::SignIn(Provider::Codex, id, device_code) => {
                Action::SignInCodex { id, device_code }
            }
            Self::SignIn(provider, id, _) => Action::SignInProfile { provider, id },
            Self::Command(id, name, command) => Action::SaveAgentProgram { id, name, command },
            Self::List(agent, listed) => Action::ListAgent { agent, listed },
            Self::CancelSignIn(_) => unreachable!("sign-in here runs in a terminal"),
        }
    }

    /// The same for a paired computer, as far as it takes requests.
    fn there(self) -> Option<DeviceAgentRequest> {
        Some(match self {
            Self::Save(provider, None, name) => DeviceAgentRequest::AddProfile { provider, name },
            Self::Save(provider, Some(id), name) => {
                DeviceAgentRequest::RenameProfile { provider, id, name }
            }
            Self::Choose(provider, id, choice) => DeviceAgentRequest::ChooseProfile {
                provider,
                id,
                choice,
            },
            Self::Install(provider) => DeviceAgentRequest::Install { provider },
            Self::SignIn(Provider::Codex, profile, _) => DeviceAgentRequest::SignIn { profile },
            Self::CancelSignIn(profile) => DeviceAgentRequest::CancelSignIn { profile },
            Self::Delete(..) | Self::SignIn(..) | Self::Command(..) | Self::List(..) => {
                return None;
            }
        })
    }
}

/// An agent as its computer reports it.
struct Program<'a> {
    provider: Provider,
    installed: bool,
    managed: Option<&'a ManagedAgentVersion>,
    can_install: bool,
    installing: bool,
    progress: Option<InstallProgress>,
    error: Option<&'a str>,
}

/// The agents of one computer and the profiles that work for them.
struct Roster<'a> {
    programs: Vec<Program<'a>>,
    profiles: &'a [AgentProfile],
    hidden: &'a [AgentProfile],
    /// The chosen profiles of the accounts. None on a computer that keeps
    /// only one for each agent.
    defaults: Option<&'a [String]>,
    /// The other agents. An older host and a paired computer don't tell them.
    directory: Option<&'a AgentDirectory>,
    renames: bool,
    /// It keeps a default profile and hides others.
    choices: bool,
    deletes: bool,
    /// A command can change while its terminals run.
    safe_edits: bool,
    /// New profiles can be added now.
    adds: bool,
    /// "this computer" or its name.
    place: &'a str,
    here: bool,
}

impl<'a> Roster<'a> {
    fn can_delete(&self, profile: &AgentProfile) -> bool {
        self.here && self.deletes && self.choices && self.hidden.contains(profile)
    }

    fn here(setup: &'a LocalSetup, directory: Option<&'a AgentDirectory>) -> Self {
        let programs = setup.agents.iter().map(|agent| Program {
            provider: agent.provider,
            installed: agent.executable.is_some(),
            managed: agent.managed.as_ref(),
            can_install: agent.can_install,
            installing: agent.installing,
            progress: agent.install_progress,
            error: agent.install_error.as_deref(),
        });
        Self {
            programs: programs.collect(),
            profiles: &setup.profiles,
            hidden: &setup.hidden,
            defaults: setup.defaults.as_deref(),
            directory,
            renames: true,
            choices: false,
            deletes: setup.can_delete_profiles,
            safe_edits: false,
            adds: true,
            place: "this computer",
            here: true,
        }
    }

    fn there(setup: &'a DeviceAgentSetup, place: &'a str) -> Self {
        let programs = setup.agents.iter().map(|agent| Program {
            provider: agent.provider,
            installed: agent.installed,
            managed: None,
            can_install: agent.can_install,
            installing: agent.installing,
            progress: agent.install_progress,
            error: agent.install_error.as_deref(),
        });
        Self {
            programs: programs.collect(),
            profiles: &setup.profiles,
            hidden: &setup.hidden,
            defaults: setup.defaults.as_deref(),
            directory: None,
            renames: setup.profile_choices,
            choices: setup.profile_choices,
            deletes: false,
            safe_edits: false,
            adds: true,
            place,
            here: false,
        }
    }

    /// The profiles of an agent by their names, each with whether the
    /// launchers offer it.
    fn profiles(&self, provider: Provider) -> Vec<(&'a AgentProfile, bool)> {
        let offered = self.profiles.iter().map(|profile| (profile, true));
        let hidden = self.hidden.iter().map(|profile| (profile, false));
        let mut own: Vec<_> = offered
            .chain(hidden)
            .filter(|(profile, _)| profile.provider == provider)
            .collect();
        own.sort_by_cached_key(|(profile, _)| (profile.name.to_lowercase(), profile.id.clone()));
        own
    }

    /// The one that new work of an agent starts with.
    fn first(&self, provider: Provider) -> Option<&'a AgentProfile> {
        let mut profiles = self.profiles.iter();
        profiles.find(|profile| profile.provider == provider)
    }

    fn installed(&self, provider: Provider) -> bool {
        let mut programs = self.programs.iter();
        programs.any(|one| one.provider == provider && one.installed)
    }

    /// The account that the page lists a profile under. An older computer
    /// keeps no default for an account, so its profiles stay together.
    fn account(&self, profile: &AgentProfile) -> Option<TaskAccount> {
        self.defaults?;
        TaskAccount::of(&profile.name)
    }

    /// The profiles of an account, or the ones without one. Those of an
    /// agent stay together.
    fn own(&self, account: Option<TaskAccount>) -> Vec<(&'a AgentProfile, bool)> {
        let programs = self.programs.iter();
        programs
            .flat_map(|program| self.profiles(program.provider))
            .filter(|(profile, _)| self.account(profile) == account)
            .collect()
    }

    /// The one that new work of the account starts with.
    fn usual(&self, account: TaskAccount) -> Option<&'a AgentProfile> {
        let offered = self.profiles.iter();
        let defaults = Defaults {
            offered: offered
                .filter(|profile| self.installed(profile.provider))
                .collect(),
            chosen: self.defaults?,
        };
        defaults.of(account)
    }

    /// What someone can add here, with the words for it.
    fn kinds(&self) -> Vec<(String, Kind)> {
        let installed = self
            .programs
            .iter()
            .filter(|program| program.installed && program.provider.home_variable().is_some());
        let mut kinds: Vec<_> = installed
            .map(|program| {
                let provider = program.provider;
                (provider.label().to_owned(), Kind::Profile(provider))
            })
            .collect();
        if let Some(directory) = self.directory {
            let found = directory.others.iter();
            kinds.extend(found.map(|agent| (agent.name.clone(), Kind::Found(agent.id.clone()))));
            let removed = directory.removed.iter();
            kinds.extend(removed.map(|own| (own.label().to_owned(), Kind::Removed(*own))));
            kinds.push(("Custom CLI".into(), Kind::Command));
        }
        kinds
    }
}

impl Form {
    fn new(kind: Kind) -> Self {
        Self {
            sent: false,
            about: About::New(kind),
            account: TaskAccount::default(),
            name: String::new(),
            command: String::new(),
        }
    }

    fn named(&self) -> bool {
        matches!(
            self.about,
            About::New(Kind::Profile(_) | Kind::Command) | About::Profile(..)
        )
    }

    fn commands(&self) -> bool {
        matches!(self.about, About::New(Kind::Command) | About::Program(_))
    }

    /// The name to save. A new profile carries the account that someone chose
    /// for it.
    fn full_name(&self) -> String {
        let name = self.name.trim();
        match &self.about {
            About::New(Kind::Profile(_)) if !name.is_empty() && TaskAccount::of(name).is_none() => {
                format!("{} · {name}", self.account.label())
            }
            _ => name.to_owned(),
        }
    }

    /// The account that the typed name carries, when it is not the chosen
    /// one.
    fn other_account(&self) -> Option<TaskAccount> {
        let new = matches!(self.about, About::New(Kind::Profile(_)));
        let own = TaskAccount::of(&self.name).filter(|_| new);
        own.filter(|own| *own != self.account)
    }

    /// Something else has this name.
    fn taken(&self, roster: &Roster<'_>) -> bool {
        let name = self.full_name().to_lowercase();
        let same = |other: &str| other.to_lowercase() == name;
        let profile = |provider, id: Option<&str>| {
            let mut rows = roster.profiles(provider).into_iter();
            rows.any(|(row, _)| Some(row.id.as_str()) != id && same(&row.name))
        };
        match &self.about {
            _ if name.is_empty() => false,
            About::New(Kind::Profile(provider)) => profile(*provider, None),
            About::Profile(provider, id, _) => profile(*provider, Some(id)),
            About::New(Kind::Command) => {
                let programs = roster.directory.map(|directory| &directory.programs);
                let mut programs = programs.into_iter().flatten();
                programs.any(|agent| same(&agent.name))
                    || Provider::ALL.iter().any(|own| same(own.label()))
            }
            _ => false,
        }
    }

    /// Whether something would be lost without it.
    fn changed(&self) -> bool {
        match &self.about {
            About::New(_) => !self.name.is_empty() || !self.command.is_empty(),
            About::Profile(_, _, before) => self.name != *before,
            About::Program(agent) => self.command != agent.command,
        }
    }

    /// What the host has to do, once everything is filled in.
    fn change(&self, roster: &Roster<'_>) -> Option<Change> {
        let (name, command) = (self.full_name(), self.command.trim());
        if self.named() && (name.is_empty() || self.taken(roster) || self.other_account().is_some())
            || self.commands() && command.is_empty()
        {
            return None;
        }
        Some(match &self.about {
            About::New(Kind::Profile(provider)) => Change::Save(*provider, None, name),
            About::New(Kind::Found(id)) => Change::List(ListedAgent::Program(id.clone()), true),
            About::New(Kind::Removed(own)) => Change::List(ListedAgent::Provider(*own), true),
            About::New(Kind::Command) => Change::Command(None, name, command.into()),
            About::Profile(_, _, before) if name == *before => return None,
            About::Profile(provider, id, _) => Change::Save(*provider, Some(id.clone()), name),
            About::Program(agent) if command == agent.command => return None,
            About::Program(agent) => {
                Change::Command(Some(agent.id.clone()), agent.name.clone(), command.into())
            }
        })
    }

    /// `saving` waits for the answer of another computer.
    fn block<'a>(
        &'a mut self,
        roster: &Roster<'_>,
        error: Option<&str>,
        saving: bool,
    ) -> Block<'a, Press> {
        let ready = !saving && self.change(roster).is_some();
        let taken = self.taken(roster);
        let other = self.other_account();
        let account = self.account;
        let (named, commands) = (self.named(), self.commands());
        let title = match &self.about {
            About::New(_) => "Add agent profile".to_owned(),
            About::Profile(..) => "Edit profile".to_owned(),
            About::Program(agent) => format!("Edit {}", agent.name),
        };
        let mut block = Block::form().line(Line::Title(title));
        let mut words = None;
        let mut save = "Save profile";
        let mut sign_in = None;
        let limit = match &self.about {
            About::New(kind) => {
                save = "Add profile";
                let kinds = roster.kinds();
                let chosen = kinds.iter().position(|(_, one)| one == kind);
                let options = kinds.into_iter();
                let options = options.map(|(words, kind)| (words, Press::Kind(kind)));
                block = block.line(Row::new("Agent").pick(chosen, options.collect()));
                let found = |id: &String| {
                    let mut others = roster.directory.into_iter().flat_map(|all| &all.others);
                    others.find(|agent| agent.id == *id)
                };
                match kind {
                    Kind::Profile(_) => {
                        let chosen = TaskAccount::ALL.iter().position(|one| *one == account);
                        let options = TaskAccount::ALL.map(|one| {
                            let press = Press::Account(one);
                            (one.label().to_owned(), press)
                        });
                        block = block.line(Row::new("Account").pick(chosen, options.into()));
                        words = Some("Sign in after you add it. No agent starts now.".to_owned());
                    }
                    Kind::Found(id) => {
                        save = "Add agent";
                        words = found(id).map(|agent| {
                            let start = format!("Starts with: {}", agent.command);
                            match agent.description.trim_end_matches('.') {
                                "" => start,
                                about => format!("{about}. {start}"),
                            }
                        });
                    }
                    Kind::Removed(own) => {
                        save = "Add agent";
                        let own = own.label();
                        words = Some(format!("Togle shows {own}’s tasks and profiles again."));
                    }
                    Kind::Command => {
                        words = Some(format!(
                            "Togle runs it in a terminal of its own, where you see it and answer it. {TASK_WORDS} stands for the task’s words."
                        ));
                    }
                }
                if *kind == Kind::Command {
                    PROGRAM_NAME
                } else {
                    NAME
                }
            }
            About::Profile(provider, id, before) => {
                sign_in = sign_in_row(*provider, id, roster);
                NAME.max(before.chars().count())
            }
            About::Program(_) => {
                save = "Save command";
                words = Some(
                    "New sessions will use this command. Running tasks keep their current command."
                        .to_owned(),
                );
                PROGRAM_NAME
            }
        };
        let enter = ready.then_some(Press::Save);
        if named {
            let field = Field::new("Profile name", &mut self.name);
            let field = field.hint("e.g. Work 2").limit(limit).start();
            block = block.line(field.enter(enter.clone()));
        }
        if commands {
            let field = Field::new("Launch command", &mut self.command);
            block = block.line(field.hint("my-agent").limit(COMMAND).enter(enter));
        }
        let words = match error {
            Some(error) => Some(Line::Problem(error.to_owned())),
            None if taken => Some(Line::Warning("That name is already in use.".into())),
            None if other.is_some() => other.map(|own| {
                let own = own.label();
                Line::Warning(format!(
                    "This name says {own}. Choose {own} as the account, or another name."
                ))
            }),
            None => words.map(Line::Small),
        };
        block.lines(sign_in).lines(words).line(Line::Buttons(vec![
            Button::new(Look::Plain, "Cancel", Press::Cancel),
            Button::new(Look::Primary, save, Press::Save).when(ready),
        ]))
    }
}

/// How someone signs in to a profile, on the computer that has it.
fn sign_in_row(provider: Provider, id: &str, roster: &Roster<'_>) -> Option<Line<'static, Press>> {
    let button = |words: &str, code| {
        let press = Press::SignIn(provider, id.to_owned(), code);
        End::Button(Button::new(Look::Soft, words, press))
    };
    let row = Row::new("Sign-in");
    Some(match (provider, roster.here) {
        (Provider::Codex, true) => row
            .note("Codex signs in with ChatGPT in a terminal of its own.")
            .end(button("Sign in", false))
            .end(button("Use a code", true))
            .into(),
        (Provider::Codex, false) => row
            .note("Codex gives you a code for ChatGPT.")
            .end(button("Sign in", true))
            .into(),
        (_, false) => return None,
        (Provider::Claude, true) => row
            .note("Claude signs in through a terminal of its own.")
            .end(button("Sign in", false))
            .into(),
        (Provider::Grok | Provider::Antigravity, true) => row
            .note(format!(
                "{} opens its own sign-in terminal.",
                provider.label()
            ))
            .end(button("Sign in", false))
            .into(),
        (Provider::Hermes, true) => row
            .note("Hermes asks for its model and account in a terminal of its own.")
            .end(button("Set up", false))
            .into(),
    })
}

fn program_lines(
    program: &Program<'_>,
    roster: &Roster<'_>,
    copied: bool,
) -> Vec<Line<'static, Press>> {
    let provider = program.provider;
    let name = provider.label();
    if program.installing {
        let row = Row::new(format!("Installing {name}…")).note(megabytes(program.progress));
        return vec![row.into()];
    }
    let install = |words: String, label: String| {
        End::Button(Button::new(Look::Soft, words, Press::Install(provider)).label(label))
    };
    let version = program.managed.filter(|_| program.installed);
    let next = version.and_then(|version| version.available.as_deref());
    let mut row = match (version, program.installed) {
        (Some(version), _) => Row::new(format!("Version {}", version.installed)),
        (None, true) => Row::new(format!("Installed on {}", roster.place)),
        (None, false) => Row::new(format!("Not found on {}", roster.place)),
    };
    if let Some(next) = next.filter(|_| program.can_install) {
        row = row
            .note("New sessions use the update. Running terminals keep their version.")
            .end(install(
                format!("Update to {next}"),
                format!("Update {name} to {next}"),
            ));
    } else if !program.installed && program.can_install {
        row = row.end(install("Install".into(), format!("Install {name}")));
    }
    if roster.directory.is_some() {
        let press = Press::Remove(ListedAgent::Provider(provider), name.to_owned());
        let remove = Button::new(Look::Text, "Remove from Togle", press);
        row = row.button(remove.label(format!("Remove {name} from Togle")));
    }
    let mut lines = vec![row.into()];
    lines.extend(program.error.map(|error| Line::Problem(error.to_owned())));
    let own = install_lines::line(provider).filter(|_| roster.here && !program.installed);
    if let Some((line, page)) = own {
        let copy = |words: &str| Button::new(Look::Text, words, Press::Copy(provider));
        let copy = if copied {
            copy("Copied")
        } else {
            copy("Copy").label(format!("Copy the line that installs {name}"))
        };
        let visit = Button::new(Look::Text, "Its page", Press::Visit(page));
        let row = Row::new("Install it yourself")
            .note(line)
            .button(copy)
            .button(visit.label(format!("Open the page about installing {name}")));
        lines.push(row.into());
    }
    lines
}

fn question(agent: &ListedAgent, name: &str) -> Line<'static, Press> {
    let detail = match agent {
        ListedAgent::Program(_) => format!(
            "This closes all {name} terminals in Togle. Running commands stop and unsaved input can be lost."
        ),
        ListedAgent::Provider(_) => format!(
            "Togle stops showing {name}’s tasks. They keep running in {name}, which stays installed, and you can add it back here."
        ),
    };
    Line::Review(vec![
        Line::Strong(format!("Remove {name} from Togle?")),
        Line::Text(detail),
        Line::Buttons(vec![
            Button::new(Look::Outline, "Keep", Press::Keep).label(format!("Keep {name}")),
            Button::new(Look::Danger, "Remove", Press::Removal).label(format!("Remove {name}")),
        ]),
    ])
}

/// A profile with what new work does with it.
fn profile_lines(
    roster: &Roster<'_>,
    (profile, offered): (&AgentProfile, bool),
    default: bool,
    deleting: Option<&AgentProfile>,
) -> Vec<Line<'static, Press>> {
    let provider = profile.provider;
    let caption = agent_caption(provider, Some(&profile.name));
    let state = match offered {
        false => " · Removed from launcher",
        true if default => " · Default",
        true => "",
    };
    let mut row = Row::new(profile.name.clone())
        .mark(Mark::Agent(provider.into()))
        .note(format!("{}{state}", provider.label()));
    if roster.renames && offered {
        let press = Press::Rename(provider, profile.id.clone(), profile.name.clone());
        row = row.button(Button::icon(
            Symbol::Pencil,
            format!("Edit {caption}"),
            press,
        ));
    }
    if roster.choices {
        let id = profile.id.clone();
        let (words, press) = if offered {
            ("Remove", Press::Hide(provider, id))
        } else {
            ("Restore", Press::Offer(provider, id))
        };
        let label = format!("{words} {caption}");
        row = row.button(Button::new(Look::Text, words, press).label(label));
    }
    if offered || !roster.can_delete(profile) {
        return vec![Line::Row(row)];
    }
    if deleting != Some(profile) {
        let delete = Button::new(
            Look::Text,
            "Delete permanently",
            Press::Delete(profile.clone()),
        )
        .label(format!("Delete permanently {caption}"));
        return vec![Line::Row(row.button(delete))];
    }
    let review = Line::Review(vec![
        Line::Strong(format!("Permanently delete {caption}?")),
        Line::Text("You can’t restore this profile in Togle on this computer. Your agent’s account, files and saved conversations stay in place.".into()),
        Line::Buttons(vec![
            Button::new(Look::Outline, "Cancel", Press::Keep).label(format!("Keep {caption}")),
            Button::new(Look::Danger, "Delete permanently", Press::ConfirmDelete(profile.clone()))
                .label(format!("Confirm deletion of {caption}")),
        ]),
    ]);
    vec![Line::Row(row), review]
}

/// Chooses which of these new work starts with.
fn default_pick<'a>(
    title: &str,
    offered: &[&'a AgentProfile],
    first: Option<&AgentProfile>,
    name: impl Fn(&'a AgentProfile) -> String,
) -> Pick<Press> {
    let chosen = offered.iter().position(|one| Some(*one) == first);
    let options = offered.iter().map(|one| {
        let press = Press::First(one.provider, one.id.clone());
        (name(one), press)
    });
    let pick = Pick::new(
        format!("Default {title} profile"),
        chosen,
        options.collect(),
    );
    // An agent can start with a profile that stands under an account.
    pick.hint(first.map_or("", |one| &one.name))
}

/// The profiles of an account.
fn account_block(
    roster: &Roster<'_>,
    account: TaskAccount,
    deleting: Option<&AgentProfile>,
) -> Block<'static, Press> {
    let name = account.label();
    let first = roster.usual(account);
    let profiles = roster.own(Some(account));
    let starts = profiles.iter().filter(|(_, offered)| *offered);
    let starts = starts.map(|(profile, _)| *profile);
    let starts: Vec<_> = starts
        .filter(|profile| roster.installed(profile.provider))
        .collect();
    let caption = |one: &AgentProfile| agent_caption(one.provider, Some(&one.name));
    let pick =
        (roster.choices && starts.len() > 1).then(|| default_pick(name, &starts, first, caption));
    let rows = profiles.into_iter().flat_map(|(profile, offered)| {
        profile_lines(roster, (profile, offered), Some(profile) == first, deleting)
    });
    Block::new(name).pick(pick).lines(rows)
}

/// The profiles whose names carry no account. New work that names only an
/// agent starts with its default.
fn other_profiles(roster: &Roster<'_>, deleting: Option<&AgentProfile>) -> Block<'static, Press> {
    let profiles = roster.own(None);
    let mut block = Block::new(match roster.defaults {
        Some(_) => "Other profiles",
        None => "Profiles",
    });
    for program in &roster.programs {
        let provider = program.provider;
        let own = || profiles.iter().filter(|(one, _)| one.provider == provider);
        let first = roster.first(provider);
        block = block.lines(own().flat_map(|(profile, offered)| {
            profile_lines(
                roster,
                (profile, *offered),
                Some(*profile) == first,
                deleting,
            )
        }));
        let starts = own().filter(|(_, offered)| *offered);
        let starts: Vec<_> = starts.map(|(profile, _)| *profile).collect();
        if roster.choices && starts.len() > 1 {
            let name = provider.label();
            let pick = default_pick(name, &starts, first, |one| one.name.clone());
            let row = Row::new(format!("Default {name} profile"));
            block = block.line(row.end(End::Pick(pick)));
        }
    }
    if roster.defaults.is_some() && !profiles.is_empty() {
        let words = "Rename a profile to Work or Personal, or to a name such as Work 2, to add it to that account.";
        block = block.line(Line::Small(words.into()));
    }
    block
}

/// An agent as a program of the computer.
fn agent_block(
    program: &Program<'_>,
    roster: &Roster<'_>,
    copied: bool,
    removing: Option<&(ListedAgent, String)>,
) -> Block<'static, Press> {
    let provider = program.provider;
    let own = ListedAgent::Provider(provider);
    let removing = removing.filter(|(agent, _)| *agent == own);
    Block::new(provider.label())
        .lines(program_lines(program, roster, copied))
        .lines(removing.map(|(agent, name)| question(agent, name)))
}

/// The agents without profiles, and the ones that someone took off the lists.
fn others(
    directory: &AgentDirectory,
    removing: Option<&(ListedAgent, String)>,
) -> Block<'static, Press> {
    let mut block = Block::new("Other agents").pick(None);
    for agent in &directory.programs {
        let name = &agent.name;
        let row = Row::new(name.clone()).mark(Mark::Agent(AgentMark::of(&agent.id, name)));
        let mut row = match (agent.installed, agent.added) {
            (false, _) => row.trouble(format!("Not found. Starts with: {}", agent.command)),
            (true, true) => row.note(format!("Starts with: {}", agent.command)),
            (true, false) => row.note(agent.description.clone()),
        };
        if agent.added {
            let press = Press::Command(agent.clone());
            row = row.button(Button::icon(Symbol::Pencil, format!("Edit {name}"), press));
        }
        let own = ListedAgent::Program(agent.id.clone());
        let press = Press::Remove(own.clone(), name.clone());
        let remove = Button::new(Look::Text, "Remove", press);
        block = block
            .line(row.button(remove.label(format!("Remove {name} from Togle"))))
            .lines(
                removing
                    .filter(|(agent, _)| *agent == own)
                    .map(|(agent, name)| question(agent, name)),
            );
    }
    for provider in &directory.removed {
        let name = provider.label();
        let press = Press::Restore(ListedAgent::Provider(*provider));
        block = block.line(
            Row::new(name)
                .mark(Mark::Agent((*provider).into()))
                .note("Removed from Togle")
                .button(Button::new(Look::Text, "Restore", press).label(format!("Restore {name}"))),
        );
    }
    block
}

/// A computer to choose.
struct Seat {
    device: Option<String>,
    name: String,
    symbol: Symbol,
    online: bool,
}

impl AgentSettings {
    pub fn has_unfinished_input(&self) -> bool {
        self.form.as_ref().is_some_and(Form::changed)
    }

    /// `why` says what keeps the agents of a computer from showing.
    fn page<'a>(
        &'a mut self,
        seats: &[Seat],
        roster: Option<&Roster<'_>>,
        why: Option<&str>,
    ) -> Page<'a, Press> {
        let mut page: Page<'a, Press> = Vec::new();
        let device = self.elsewhere.as_ref().map(|there| there.device.as_str());
        if !seats.is_empty() {
            let chosen = seats
                .iter()
                .position(|seat| seat.device.as_deref() == device);
            let options = seats.iter().map(|seat| {
                let press = Press::Computer(seat.device.clone());
                (seat.name.clone(), Some(seat.symbol), press)
            });
            page.push(Part::Seg(Seg {
                label: "Profile computer".into(),
                chosen: chosen.unwrap_or_default(),
                options: options.collect(),
            }));
        }
        page.extend(why.map(|why| Part::About(why.to_owned())));
        let Some(roster) = roster else {
            return page;
        };
        let sign_in = self.elsewhere.as_ref().and_then(Elsewhere::sign_in_lines);
        if let Some(lines) = sign_in {
            page.push(Block::new("Sign in to Codex").lines(lines).into());
        }
        let there = self.elsewhere.as_ref();
        let error = there.and_then(|there| there.problem.as_deref());
        let error = self.error.as_deref().or(error);
        let waits = self.waits.map(|waits| Part::About(waits.to_owned()));
        let saving = waits.is_some() || there.is_some_and(Elsewhere::saving);
        if let Some(form) = &mut self.form {
            page.push(form.block(roster, error, saving).into());
            page.extend(waits);
            return page;
        }
        let removing = self.removing.as_ref();
        let deleting = self.deleting.as_ref();
        let accounts = TaskAccount::ALL.map(|account| account_block(roster, account, deleting));
        let blocks = accounts
            .into_iter()
            .chain([other_profiles(roster, deleting)]);
        page.extend(blocks.filter(|one| !one.is_empty()).map(Part::from));
        for program in &roster.programs {
            let copied = self.copied.is_some_and(|(own, _)| own == program.provider);
            page.push(agent_block(program, roster, copied, removing).into());
        }
        if let Some(directory) = roster.directory {
            let others = others(directory, removing);
            if !others.is_empty() {
                page.push(others.into());
            }
            if roster.programs.is_empty() && directory.programs.is_empty() {
                page.push(Part::About("No agent found".into()));
            }
        }
        page.extend(waits);
        page.extend(error.map(|error| Part::Problem(error.to_owned())));
        let adds = roster.adds && !roster.kinds().is_empty();
        let add = Button::new(Look::Soft, "Add agent profile", Press::Add).symbol(Symbol::Plus);
        page.push(add.when(adds).into());
        page.push(Part::Small(vec![
            Word::Plain("Changes apply to future launches. Open terminals and ".into()),
            Word::Link("connected tools".into(), Press::Tools),
            Word::Plain(" keep their profiles.".into()),
        ]));
        page
    }

    /// The host did what the last press asked for.
    pub(super) fn done(&mut self) {
        self.error = None;
        // A form that someone opened since then keeps its words.
        self.form.take_if(|form| form.sent);
    }

    /// It did not. What someone wrote stays.
    pub(super) fn refused(&mut self, problem: String) {
        self.error = Some(problem);
    }

    fn take(&mut self, press: Press, roster: Option<&Roster<'_>>) -> Option<Wish> {
        self.error = None;
        let deleting = self.deleting.take();
        let change = match press {
            Press::Computer(device) => {
                self.form = None;
                self.removing = None;
                self.elsewhere = device.map(Elsewhere::new);
                return None;
            }
            Press::First(provider, id) => Change::Choose(provider, id, ProfileChoice::First),
            Press::Hide(provider, id) => Change::Choose(provider, id, ProfileChoice::Hide),
            Press::Offer(provider, id) => Change::Choose(provider, id, ProfileChoice::Offer),
            Press::Delete(profile) => {
                if roster?.can_delete(&profile) {
                    self.removing = None;
                    self.deleting = Some(profile);
                }
                return None;
            }
            Press::ConfirmDelete(profile) => {
                if deleting.as_ref() != Some(&profile) || !roster?.can_delete(&profile) {
                    return None;
                }
                Change::Delete(profile)
            }
            Press::Add => {
                let kinds = roster.map(Roster::kinds).unwrap_or_default();
                self.form = kinds.into_iter().next().map(|(_, kind)| Form::new(kind));
                return None;
            }
            Press::Kind(kind) => {
                if let Some(form) = &mut self.form {
                    form.about = About::New(kind);
                }
                return None;
            }
            Press::Account(account) => {
                if let Some(form) = &mut self.form {
                    form.account = account;
                }
                return None;
            }
            Press::Rename(provider, id, name) => {
                self.form = Some(Form {
                    sent: false,
                    account: TaskAccount::default(),
                    name: name.clone(),
                    command: String::new(),
                    about: About::Profile(provider, id, name),
                });
                return None;
            }
            Press::Command(_) if !roster.is_some_and(|roster| roster.safe_edits) => {
                self.error = Some("Let the Togle update finish before editing this command. Your terminals are still running.".into());
                return None;
            }
            Press::Command(agent) => {
                self.form = Some(Form {
                    sent: false,
                    account: TaskAccount::default(),
                    name: String::new(),
                    command: agent.command.clone(),
                    about: About::Program(agent),
                });
                return None;
            }
            Press::Save => {
                let form = self.form.as_ref()?;
                form.change(roster?)?
            }
            // The answer still has to say whether these words are saved.
            Press::Cancel if self.waits.is_some() => return None,
            Press::Cancel => {
                self.form = None;
                return None;
            }
            Press::SignIn(provider, id, code) => Change::SignIn(provider, id, code),
            Press::CancelSignIn(profile) => Change::CancelSignIn(profile),
            Press::Install(provider) => Change::Install(provider),
            Press::Copy(provider) => {
                self.copied = Some((provider, Instant::now()));
                let (line, _) = install_lines::line(provider)?;
                return Some(Wish::Clipboard(line.to_owned()));
            }
            Press::CopyCode(code) => return Some(Wish::Clipboard(code)),
            Press::Visit(page) => return Some(Wish::Visit(page)),
            Press::Remove(agent, name) => {
                self.removing = Some((agent, name));
                return None;
            }
            Press::Keep => {
                self.removing = None;
                return None;
            }
            Press::Removal => Change::List(self.removing.take()?.0, false),
            Press::Restore(agent) => Change::List(agent, true),
            Press::Tools => return Some(Wish::Tools),
        };
        Some(Wish::Change(change))
    }
}

/// How often the state of an installation is read again.
const INSTALLS: Duration = Duration::from_millis(750);

impl Launcher {
    /// Opens Settings with the form that adds another agent.
    pub(super) fn add_agent(&mut self) {
        self.page = Tab::AiConnection;
        self.settings_jump = Some(SettingsSection::Agents);
        self.agent_settings.elsewhere = None;
        self.agent_settings.error = None;
        let first = self.directory.others.first();
        let kind = first.map_or(Kind::Command, |agent| Kind::Found(agent.id.clone()));
        self.agent_settings.form = Some(Form::new(kind));
    }

    /// Opens Settings with the agent profiles of a computer. None is this one.
    pub(super) fn open_profiles(&mut self, ctx: &Context, device: Option<String>) {
        let page = &mut self.agent_settings;
        page.elsewhere = device.map(Elsewhere::new);
        page.error = None;
        page.form = None;
        page.removing = None;
        page.deleting = None;
        self.open_settings(ctx, SettingsSection::Agents);
    }

    pub(super) fn show_profiles(&mut self, ctx: &Context) -> bool {
        self.watch_installs(ctx);
        let seats: Vec<_> = self
            .computers()
            .into_iter()
            .map(|computer| Seat {
                symbol: computer.symbol(),
                online: computer.online,
                device: computer.device,
                name: computer.name,
            })
            .collect();
        let known = self.client.supports_agent_directory();
        let choices = self.client.supports_profile_choices();
        let page = &mut self.agent_settings;
        let here = page.elsewhere.is_none();
        page.waits = self.asked.says(Origin::Agents).filter(|_| here);
        let chosen = page.elsewhere.as_ref().map(|there| there.device.clone());
        let seat = seats.iter().find(|seat| seat.device == chosen);
        // It was unpaired while its agents showed.
        if seat.is_none() {
            page.elsewhere = None;
        }
        let place = seat.map_or("", |seat| seat.name.as_str());
        let mut why = None;
        let mut open = true;
        // The page shows this setup while a press already changes the next one.
        let setup = page.elsewhere.as_mut().map(|there| {
            let hosts = self.paired.session_hosts();
            open = hosts.iter().any(|(id, ..)| *id == there.device);
            if open {
                there.refresh(ctx, &mut self.client);
            } else if seat.is_some_and(|seat| seat.online) {
                why = Some(format!(
                    "{place} doesn’t let this computer manage its agents. Allow it there under Devices & access."
                ));
            } else {
                why = Some(format!("Reconnect {place} to edit its profiles."));
            }
            there.setup.take()
        });
        let roster = match &setup {
            Some(setup) => {
                if setup.is_none() && open {
                    why = Some(format!("Reading the profiles on {place}…"));
                }
                setup.as_ref().map(|setup| {
                    let mut there = Roster::there(setup, place);
                    there.renames &= open;
                    there.choices &= open;
                    there.adds = open;
                    there
                })
            }
            None if known => {
                let mut here = Roster::here(&self.setup, Some(&self.directory));
                here.choices = choices;
                here.safe_edits = self.client.supports_session_safe_updates();
                if !choices {
                    why = Some("Update Togle on this computer to choose default profiles.".into());
                }
                Some(here)
            }
            None => {
                why = Some("Update Togle on this computer to manage its agents here.".into());
                Some(Roster::here(&self.setup, None))
            }
        };
        let shown = page.page(&seats, roster.as_ref(), why.as_deref());
        let (pressed, close) = show(ctx, &mut self.settings.place, shown);
        let wishes: Vec<_> = pressed
            .into_iter()
            .filter_map(|press| page.take(press, roster.as_ref()))
            .collect();
        drop(roster);
        if let (Some(there), Some(setup)) = (&mut page.elsewhere, setup) {
            there.setup = setup;
            if there.saved() {
                page.form = None;
            }
        }
        for wish in wishes {
            match wish {
                Wish::Clipboard(words) => ctx.copy_text(words),
                Wish::Visit(page) => ctx.open_url(eframe::egui::OpenUrl::new_tab(page)),
                Wish::Tools => self.settings.place.open(Section::Tools),
                Wish::Change(change) => self.change_profile(ctx, change),
            }
        }
        close
    }

    fn watch_installs(&mut self, ctx: &Context) {
        let page = &mut self.agent_settings;
        if let Some((_, at)) = page.copied {
            let left = Duration::from_secs(2).saturating_sub(at.elapsed());
            if left.is_zero() {
                page.copied = None;
            } else {
                ctx.request_repaint_after(left);
            }
        }
        if self.setup.agents.iter().any(|agent| agent.installing) {
            ctx.request_repaint_after(INSTALLS);
            self.follow_install();
        }
    }

    fn change_profile(&mut self, ctx: &Context, change: Change) {
        ctx.request_repaint();
        if let Some(there) = &mut self.agent_settings.elsewhere {
            if matches!(change, Change::SignIn(..)) {
                self.agent_settings.form = None;
            }
            if let Some(request) = change.there() {
                there.ask(&mut self.client, request);
            }
            return;
        }
        if let Some(form) = &mut self.agent_settings.form {
            form.sent = true;
        }
        self.request(ctx, Origin::Agents, change.here());
    }
}
