//! Settings → Agents: every agent of this computer, what a person takes off
//! Togle's lists or puts back, and the command that starts an added one.
use super::{Launcher, Reply};
use eframe::egui::{self, Id, ScrollArea, Ui};
use std::time::{Duration, Instant};
use togle_native_terminal::ui::{
    AgentChoice, AgentLine, AgentMark, Answer, Answers, Density, Dialog, LineAction,
    page::{ButtonStyle, Field, SmallStyle, Words, small_button},
};
use togle_session::{
    Action, AgentDirectory, InstalledAgent, ListedAgent, TASK_WORDS, TerminalAgent,
};

const DESK: Density = Density::Desktop;

#[derive(Default)]
pub(super) struct AgentSettings {
    form: Option<Form>,
    removing: Option<(ListedAgent, String)>,
    error: Option<String>,
    install_checked: Option<Instant>,
}

enum Form {
    /// Another agent from a list.
    Pick { query: String, focus: bool },
    /// An agent by the command that starts it.
    Command { name: String, command: String },
    Edit {
        agent: TerminalAgent,
        command: String,
    },
}

/// What a press asks for.
enum Wish {
    Call(Action),
    Form(Form),
    Close,
}

/// Every word of a search is in the name of an agent or in the line about it.
fn matches(agent: &TerminalAgent, query: &str) -> bool {
    let text = format!("{} {}", agent.name, agent.description).to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| text.contains(word))
}

impl AgentSettings {
    pub fn has_unfinished_input(&self) -> bool {
        match &self.form {
            Some(Form::Command { name, command }) => !name.is_empty() || !command.is_empty(),
            Some(Form::Edit { agent, command }) => *command != agent.command,
            _ => false,
        }
    }

    fn rows(
        &mut self,
        ui: &mut Ui,
        directory: &AgentDirectory,
        providers: &[InstalledAgent],
        safe_edits: bool,
    ) -> Option<Wish> {
        let mut wish = None;
        for agent in providers {
            let provider = agent.provider;
            let name = provider.label();
            let installed = agent.executable.is_some();
            let managed = agent.managed.as_ref().filter(|_| installed);
            let upgrade = managed
                .and_then(|version| version.available.as_deref())
                .filter(|_| agent.can_install);
            let mut actions = Vec::new();
            let label;
            if let Some(next) = upgrade {
                label = format!("Update to {next}");
                actions.push((label.as_str(), format!("Update {name} to {next}")));
            } else if !installed && agent.can_install {
                actions.push(("Install", format!("Install {name}")));
            }
            actions.push(("Remove", format!("Remove {name}")));
            let state = if let Some(version) = managed {
                version.installed.as_str()
            } else if installed {
                "System"
            } else {
                "Not found"
            };
            let line = AgentLine {
                mark: provider.into(),
                name,
                rename: None,
                state,
                actions: &actions,
                enabled: !agent.installing,
            };
            if let Some(LineAction::Press(index)) = line.show(ui) {
                self.error = None;
                if actions[index].0 == "Remove" {
                    self.removing = Some((ListedAgent::Provider(provider), name.into()));
                } else {
                    wish = Some(Wish::Call(Action::InstallAgent { provider }));
                }
            }
            if agent.installing {
                togle_native_terminal::agent_setup::install_status(
                    ui,
                    provider,
                    agent.install_progress,
                );
            } else if let Some(error) = &agent.install_error {
                Words::Problem.show(ui, DESK, error);
            }
            if upgrade.is_some() {
                Words::Note.show(
                    ui,
                    DESK,
                    "New sessions use the update. Running terminals keep their version.",
                );
            }
        }
        for provider in &directory.removed {
            let name = provider.label();
            let line = AgentLine {
                mark: (*provider).into(),
                name,
                rename: None,
                state: "Removed",
                actions: &[("Add back", format!("Add back {name}"))],
                enabled: true,
            };
            if line.show(ui).is_some() {
                wish = Some(Wish::Call(Action::ListAgent {
                    agent: ListedAgent::Provider(*provider),
                    listed: true,
                }));
            }
        }
        for agent in &directory.programs {
            let mut actions = Vec::new();
            if agent.added {
                actions.push(("Edit", format!("Edit {}", agent.name)));
            }
            actions.push(("Remove", format!("Remove {}", agent.name)));
            let line = AgentLine {
                mark: AgentMark::of(&agent.id, &agent.name),
                name: &agent.name,
                rename: None,
                state: match (agent.installed, agent.added) {
                    (false, _) => "Not found",
                    (true, false) => "Found",
                    (true, true) => "",
                },
                actions: &actions,
                enabled: true,
            };
            let Some(LineAction::Press(place)) = line.show(ui) else {
                continue;
            };
            let listed = ListedAgent::Program(agent.id.clone());
            self.error = None;
            match (actions[place].0, agent.added) {
                ("Edit", _) if !safe_edits => {
                    self.error = Some("Let the Togle update finish before editing this command. Your terminals are still running.".into());
                }
                ("Edit", _) => {
                    wish = Some(Wish::Form(Form::Edit {
                        agent: agent.clone(),
                        command: agent.command.clone(),
                    }));
                }
                _ => self.removing = Some((listed, agent.name.clone())),
            }
        }
        wish
    }

    fn question(&mut self, ctx: &egui::Context) -> Option<Wish> {
        let (agent, name) = self.removing.as_ref()?;
        let answer = Dialog::new(Id::new("remove-agent"), DESK)
            .show(ctx, |ui| {
                Words::Title.show(ui, DESK, format!("Remove {name} from Togle?"));
                let detail = match agent {
                    ListedAgent::Program(_) => format!("This closes all {name} terminals in Togle. Running commands stop and unsaved input can be lost."),
                    ListedAgent::Provider(_) => format!("Togle stops showing {name}’s tasks. They keep running in {name}, which stays installed, and you can add it back here."),
                };
                Words::Note.show(ui, DESK, detail);
                Answers::new("Remove", ButtonStyle::Danger)
                    .cancel("Keep")
                    .show(ui, DESK)
            });
        let action = Action::ListAgent {
            agent: agent.clone(),
            listed: false,
        };
        let close = answer.should_close();
        match answer.inner {
            Some(Answer::Confirm) => {
                self.removing = None;
                Some(Wish::Call(action))
            }
            None if !close => None,
            _ => {
                self.removing = None;
                None
            }
        }
    }

    fn forms(&mut self, ctx: &egui::Context, directory: &AgentDirectory) -> Option<Wish> {
        let form = self.form.as_mut()?;
        let error = self.error.as_deref();
        let response = Dialog::new(Id::new("agent-form"), DESK)
            .form()
            .show(ctx, |ui| {
                let wish = match form {
                    Form::Pick { query, focus } => pick(ui, directory, query, focus),
                    Form::Command { name, command } => by_command(ui, name, command),
                    Form::Edit { agent, command } => edit(ui, agent, command),
                };
                if let Some(error) = error {
                    Words::Problem.show(ui, DESK, error);
                }
                wish
            });
        let close = response.should_close().then_some(Wish::Close);
        response.inner.or(close)
    }
}

fn pick(
    ui: &mut Ui,
    directory: &AgentDirectory,
    query: &mut String,
    focus: &mut bool,
) -> Option<Wish> {
    let mut wish = None;
    Words::Title.show(ui, DESK, "Add another agent");
    let search = Field::line("Search", "Name or what it does", 80).show(ui, DESK, query);
    if std::mem::take(focus) {
        search.request_focus();
    }
    let found: Vec<_> = directory
        .others
        .iter()
        .filter(|agent| matches(agent, query))
        .collect();
    let searching = !query.trim().is_empty();
    let add = |agent: &TerminalAgent| {
        Wish::Call(Action::ListAgent {
            agent: ListedAgent::Program(agent.id.clone()),
            listed: true,
        })
    };
    if !searching || !found.is_empty() {
        togle_native_terminal::ui::page::section(ui, DESK, "Found on this computer", None);
    }
    if !found.is_empty() {
        let most = (ui.ctx().content_rect().height() * 0.34).min(272.);
        ScrollArea::vertical()
            .id_salt("agent-choices")
            .max_height(most)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.;
                for agent in &found {
                    let choice = AgentChoice {
                        mark: AgentMark::of(&agent.id, &agent.name),
                        name: &agent.name,
                        description: &agent.description,
                        action: "Add",
                        hint: &format!("Starts with: {}", agent.command),
                        enabled: true,
                    };
                    if choice.show(ui) {
                        wish = Some(add(agent));
                    }
                }
            });
    } else if searching {
        Words::Note.show(
            ui,
            DESK,
            format!(
                "No agent matches “{}”. Check the spelling, or add it by its command.",
                query.trim()
            ),
        );
    } else {
        Words::Note.show(
            ui,
            DESK,
            "No other agent that Togle knows how to start was found here.",
        );
    }
    // Enter adds the one agent that the search left.
    if let [only] = found.as_slice()
        && searching
        && search.lost_focus()
        && ui.input(|input| input.key_pressed(egui::Key::Enter))
    {
        wish = Some(add(only));
    }
    if wish.is_some() {
        query.clear();
        *focus = true;
    }
    ui.horizontal(|ui| {
        Words::Note.show(ui, DESK, "Something else?");
        if small_button(ui, DESK, "Add by command…", SmallStyle::Quiet, true).clicked() {
            wish = Some(Wish::Form(Form::Command {
                name: String::new(),
                command: String::new(),
            }));
        }
    });
    if small_button(ui, DESK, "Close", SmallStyle::Plain, true).clicked() {
        wish = Some(Wish::Close);
    }
    wish
}

fn entered(ui: &Ui, fields: &[egui::Response]) -> bool {
    fields.iter().any(egui::Response::lost_focus)
        && ui.input(|input| input.key_pressed(egui::Key::Enter))
}

fn by_command(ui: &mut Ui, name: &mut String, command: &mut String) -> Option<Wish> {
    Words::Title.show(ui, DESK, "Add an agent by its command");
    let fields = [
        Field::line("Name", "", 40).show(ui, DESK, name),
        Field::line("Command", "", 500).show(ui, DESK, command),
    ];
    Words::Note.show(
        ui,
        DESK,
        format!(
            "Togle runs it in a terminal of its own, where you see it and answer it. {TASK_WORDS} stands for the task's words."
        ),
    );
    let ready = !name.trim().is_empty() && !command.trim().is_empty();
    let entered = ready && entered(ui, &fields);
    let answer = Answers::new("Add", ButtonStyle::Primary)
        .enabled(ready)
        .show(ui, DESK);
    match answer {
        Some(Answer::Confirm) => (),
        Some(_) => return Some(Wish::Close),
        None if entered => (),
        None => return None,
    }
    Some(Wish::Call(Action::SaveAgentProgram {
        id: None,
        name: name.trim().into(),
        command: command.trim().into(),
    }))
}

fn edit(ui: &mut Ui, agent: &TerminalAgent, command: &mut String) -> Option<Wish> {
    Words::Title.show(ui, DESK, format!("Edit {}", agent.name));
    let field = Field::line("Command", "", 500).show(ui, DESK, command);
    Words::Note.show(
        ui,
        DESK,
        "New sessions will use this command. Running tasks keep their current command.",
    );
    let next = command.trim();
    let ready = !next.is_empty() && next != agent.command;
    let entered = ready && entered(ui, &[field]);
    let answer = Answers::new("Save", ButtonStyle::Primary)
        .enabled(ready)
        .show(ui, DESK);
    match answer {
        Some(Answer::Confirm) => (),
        Some(_) => return Some(Wish::Close),
        None if entered => (),
        None => return None,
    }
    Some(Wish::Call(Action::SaveAgentProgram {
        id: Some(agent.id.clone()),
        name: agent.name.clone(),
        command: next.into(),
    }))
}

impl Launcher {
    /// Opens Settings with the list to pick another agent from.
    pub(super) fn add_agent(&mut self) {
        self.page = super::Page::AiConnection;
        self.settings_jump = Some(super::SettingsSection::Agents);
        self.agent_settings.form = Some(Form::Pick {
            query: String::new(),
            focus: true,
        });
        self.agent_settings.error = None;
    }

    pub(super) fn agent_settings(&mut self, ui: &mut Ui) {
        ui.heading("Agents");
        if !self.client.supports_agent_directory() {
            Words::Note.show(
                ui,
                DESK,
                "Update Togle on this computer to manage its agents here.",
            );
            return;
        }
        if self.setup.agents.iter().any(|agent| agent.installing) {
            let every = Duration::from_millis(750);
            ui.ctx().request_repaint_after(every);
            if self
                .agent_settings
                .install_checked
                .is_none_or(|seen| seen.elapsed() >= every)
            {
                self.agent_settings.install_checked = Some(Instant::now());
                if let Err(error) = self.reload_setup() {
                    self.agent_settings.error = Some(error.to_string());
                }
            }
        }
        let safe_edits = self.client.supports_session_safe_updates();
        let providers = &self.setup.agents;
        let mut wish = ui
            .scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                self.agent_settings
                    .rows(ui, &self.directory, providers, safe_edits)
            })
            .inner;
        if providers.is_empty() && self.directory.programs.is_empty() {
            Words::Note.show(ui, DESK, "No agent found");
        }
        ui.add_space(6.);
        if small_button(ui, DESK, "Add another agent", SmallStyle::Plain, true)
            .on_hover_text("Pick an agent from a list, or add one by the command that starts it")
            .clicked()
        {
            wish = Some(Wish::Form(Form::Pick {
                query: String::new(),
                focus: true,
            }));
        }
        let ctx = ui.ctx().clone();
        let answered = self
            .agent_settings
            .question(&ctx)
            .or_else(|| self.agent_settings.forms(&ctx, &self.directory));
        match answered.or(wish) {
            None => (),
            Some(Wish::Close) => {
                self.agent_settings.form = None;
                self.agent_settings.error = None;
            }
            Some(Wish::Form(form)) => {
                self.agent_settings.form = Some(form);
                self.agent_settings.error = None;
            }
            Some(Wish::Call(action)) => {
                // The list to pick from stays open for the next agent.
                let keep = matches!(self.agent_settings.form, Some(Form::Pick { .. }));
                self.agent_settings.error = self.change_agents(action).err();
                if self.agent_settings.error.is_none() && !keep {
                    self.agent_settings.form = None;
                }
                ctx.request_repaint();
            }
        }
        if self.agent_settings.form.is_none()
            && let Some(error) = &self.agent_settings.error
        {
            Words::Problem.show(ui, DESK, error.as_str());
        }
    }

    fn change_agents(&mut self, action: Action) -> Result<(), String> {
        let installing = matches!(action, Action::InstallAgent { .. });
        match self.client.call(action) {
            Ok(Reply::Ok) if installing => {
                self.agent_settings.install_checked = Some(Instant::now());
                self.reload_setup().map_err(|error| error.to_string())
            }
            Ok(Reply::AgentDirectory(directory)) => {
                self.directory = directory;
                self.refreshed = None;
                self.reload_setup().map_err(|error| error.to_string())
            }
            Ok(Reply::Error(error)) => Err(error),
            Ok(_) => Err("Unexpected response from the local host".into()),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput, accesskit};
    use togle_session::Provider;

    fn agent(id: &str, name: &str, description: &str, added: bool) -> TerminalAgent {
        TerminalAgent {
            id: id.into(),
            name: name.into(),
            description: description.into(),
            command: format!("{id} run"),
            added,
            installed: true,
        }
    }

    fn directory() -> AgentDirectory {
        AgentDirectory {
            programs: vec![
                agent("term-aider", "Aider", "AI pair programming", false),
                agent("term-mine", "Mine", "", true),
            ],
            others: vec![agent("term-goose", "goose", "A local agent", false)],
            removed: vec![Provider::Hermes],
        }
    }

    /// Draws the card's parts and presses the button with a name.
    struct Desk {
        ctx: Context,
        settings: AgentSettings,
        wish: Option<Wish>,
        providers: Vec<InstalledAgent>,
        safe_edits: bool,
    }

    impl Desk {
        fn new() -> Self {
            let ctx = Context::default();
            togle_native_terminal::theme::apply_desktop(&ctx);
            ctx.enable_accesskit();
            Self {
                ctx,
                settings: AgentSettings::default(),
                wish: None,
                providers: vec![InstalledAgent {
                    provider: Provider::Claude,
                    executable: Some("claude".into()),
                    managed: None,
                    can_install: false,
                    installing: false,
                    install_progress: None,
                    install_error: None,
                }],
                safe_edits: true,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(accesskit::NodeId, String)> {
            let input = RawInput {
                events,
                ..Default::default()
            };
            let (settings, wish) = (&mut self.settings, &mut self.wish);
            let output = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let rows = settings.rows(ui, &directory(), &self.providers, self.safe_edits);
                    let next = settings
                        .question(ctx)
                        .or_else(|| settings.forms(ctx, &directory()))
                        .or(rows);
                    if next.is_some() {
                        *wish = next;
                    }
                });
            });
            let update = output.platform_output.accesskit_update.unwrap();
            update
                .nodes
                .into_iter()
                .filter(|(_, node)| node.role() != accesskit::Role::TextRun)
                .filter_map(|(id, node)| {
                    let name = node.label().or(node.value())?.to_owned();
                    Some((id, name))
                })
                .collect()
        }

        fn press(&mut self, name: &str) -> Option<Wish> {
            self.frame(Vec::new());
            let nodes = self.frame(Vec::new());
            let target = nodes
                .iter()
                .find(|(_, label)| label == name)
                .unwrap_or_else(|| panic!("{name} is not among {nodes:?}"))
                .0;
            self.wish = None;
            self.frame(vec![egui::Event::AccessKitActionRequest(
                accesskit::ActionRequest {
                    target,
                    action: accesskit::Action::Click,
                    data: None,
                },
            )]);
            self.wish.take()
        }
    }

    #[test]
    fn removing_an_agent_always_asks_before_stopping_terminals() {
        let mut desk = Desk::new();
        assert!(desk.press("Remove Mine").is_none());
        assert!(desk.press("Keep").is_none());
        assert!(desk.settings.removing.is_none());
        assert!(desk.press("Remove Mine").is_none());
        let Some(Wish::Call(Action::ListAgent { agent, listed })) = desk.press("Remove") else {
            panic!()
        };
        assert_eq!(agent, ListedAgent::Program("term-mine".into()));
        assert!(!listed);
        assert!(desk.press("Remove Aider").is_none());
        let Some(Wish::Call(Action::ListAgent { agent, listed })) = desk.press("Remove") else {
            panic!()
        };
        assert_eq!(agent, ListedAgent::Program("term-aider".into()));
        assert!(!listed && desk.settings.removing.is_none());
        assert!(desk.press("Remove Claude Code").is_none());
        assert!(desk.press("Keep").is_none());
        assert!(desk.settings.removing.is_none());
        let Some(Wish::Call(Action::ListAgent { agent, listed })) = desk.press("Add back Hermes")
        else {
            panic!()
        };
        assert!(listed && agent == ListedAgent::Provider(Provider::Hermes));
    }

    #[test]
    fn updates_apply_to_managed_programs_and_legacy_hosts_cannot_stop_a_running_command() {
        let mut desk = Desk::new();
        assert!(
            !desk
                .frame(Vec::new())
                .iter()
                .any(|(_, label)| label.starts_with("Update Claude"))
        );
        desk.providers[0].managed = Some(togle_session::ManagedAgentVersion {
            installed: "2.0.0".into(),
            available: Some("2.1.0".into()),
        });
        desk.providers[0].can_install = true;
        assert!(matches!(
            desk.press("Update Claude Code to 2.1.0"),
            Some(Wish::Call(Action::InstallAgent {
                provider: Provider::Claude
            }))
        ));
        desk.safe_edits = false;
        assert!(desk.press("Edit Mine").is_none());
        assert!(desk.settings.form.is_none() && desk.settings.error.is_some());
    }

    #[test]
    fn a_search_leaves_the_agents_with_every_word() {
        let goose = agent("term-goose", "goose", "A local, open source agent", false);
        assert!(matches(&goose, " "));
        assert!(matches(&goose, "SOURCE goose"));
        assert!(!matches(&goose, "goose google"));

        let mut desk = Desk::new();
        desk.settings.form = Some(Form::Pick {
            query: "goose".into(),
            focus: false,
        });
        let Some(Wish::Call(Action::ListAgent { agent, listed })) = desk.press("Add goose") else {
            panic!()
        };
        assert!(listed && agent == ListedAgent::Program("term-goose".into()));
        let Some(Form::Pick { query, focus }) = &desk.settings.form else {
            panic!()
        };
        // The next search starts at once.
        assert!(query.is_empty() && *focus);
    }

    #[test]
    fn a_command_is_saved_only_when_it_changed() {
        let mut desk = Desk::new();
        let mine = agent("term-mine", "Mine", "", true);
        desk.settings.form = Some(Form::Edit {
            command: mine.command.clone(),
            agent: mine,
        });
        assert!(!desk.settings.has_unfinished_input());
        assert!(desk.press("Save").is_none());
        let Some(Form::Edit { command, .. }) = &mut desk.settings.form else {
            panic!()
        };
        *command = "mine --fast {task}".into();
        assert!(desk.settings.has_unfinished_input());
        let Some(Wish::Call(Action::SaveAgentProgram { id, command, .. })) = desk.press("Save")
        else {
            panic!()
        };
        assert_eq!(id.as_deref(), Some("term-mine"));
        assert_eq!(command, "mine --fast {task}");
        assert!(matches!(desk.press("Cancel"), Some(Wish::Close)));
    }
}
