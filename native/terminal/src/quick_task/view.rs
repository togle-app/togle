//! What the box shows. A press that needs the host or a dialog goes back to
//! the caller as an `Ask`.
use super::{Choice, QuickTask, eligible, naming::Naming, remote::FolderAsk, same_choice};
use eframe::egui::{Key, Modifiers, Ui, vec2};
use std::path::{Path, PathBuf};
use togle_native_terminal::{
    agent_setup::install_status,
    ui::{
        BannerButton, FileAction, FileTag, MenuItem, SessionNames, SessionStatus, agent_caption,
        file_tags, menu_divider, offers,
        page::SmallStyle,
        provider_for,
        task_box::{Pick, PickMark, Reach, TaskField, context, switch, tag, trouble},
        title_without_provider,
    },
};
use togle_session::{LocalSetup, Provider, Session, SharedSession};

/// Folders in the list, newest first.
const RECENT: usize = 6;

/// What the box knows about this computer.
pub(super) struct Around<'a> {
    pub sessions: &'a [Session],
    pub names: &'a SessionNames,
    pub setup: &'a LocalSetup,
    /// Where work starts when nobody chose a folder.
    pub folder: &'a str,
}

#[derive(Debug, PartialEq)]
pub(super) enum Ask {
    Send,
    ChooseFiles,
    ChooseFolder,
    Screenshot,
    Install(Provider),
    SaveAccount(Provider, String),
    /// About a folder on the other device.
    Folder(FolderAsk),
    /// Forget the words that were not sent.
    Clear,
}

/// An agent that is open and takes messages.
pub(super) struct Recipient {
    pub choice: Choice,
    pub provider: Option<Provider>,
    pub title: String,
    pub note: String,
    updated: u64,
}

pub(super) fn local_recipients(sessions: &[Session], names: &SessionNames) -> Vec<Recipient> {
    let mut rows: Vec<_> = sessions
        .iter()
        .filter(|row| eligible(row))
        .map(|row| {
            let provider = row.cli.as_ref().map(|profile| profile.provider);
            let agent = row
                .cli
                .as_ref()
                .map(|p| agent_caption(p.provider, Some(&p.name)));
            let folder = row.folder.file_name().unwrap_or_default().to_string_lossy();
            let state = SessionStatus::from_local(row).heading();
            let title = title_without_provider(names.session(row), provider);
            Recipient {
                choice: Choice::Local(row.id, row.pid),
                provider,
                title: title.to_owned(),
                note: joined([agent.as_deref().unwrap_or("Agent"), &folder, state]),
                updated: row.updated_at,
            }
        })
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.updated));
    rows
}

pub(super) fn shared_recipients<'a>(
    rows: impl Iterator<Item = &'a SharedSession>,
    names: &SessionNames,
) -> Vec<Recipient> {
    let mut rows: Vec<_> = rows
        .map(|row| {
            let provider = provider_for(&row.agent);
            let agent = provider.map_or(row.agent.clone(), |provider| {
                agent_caption(provider, row.profile_label.as_deref())
            });
            let state = SessionStatus::from_report(&row.state, row.waiting).heading();
            let title = title_without_provider(names.display(&row.key, &row.title), provider);
            Recipient {
                choice: Choice::Remote(row.key.clone()),
                provider,
                title: title.to_owned(),
                note: joined([&agent, &row.folder, state]),
                updated: row.updated_at,
            }
        })
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.updated));
    rows
}

fn joined(parts: [&str; 3]) -> String {
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join(" · ")
}

/// The folder in use and those that agents worked in last, without repeats.
pub(super) fn recent_folders(sessions: &[Session], chosen: &Path) -> Vec<PathBuf> {
    let mut rows: Vec<_> = sessions
        .iter()
        .filter(|row| row.agent_item() && row.folder.is_absolute())
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.updated_at));
    let mut folders = vec![chosen.to_owned()];
    for row in rows {
        if folders.len() == RECENT {
            break;
        }
        if !folders.contains(&row.folder) {
            folders.push(row.folder.clone());
        }
    }
    folders
}

/// The name of a folder, with where it is if another one has the same name.
pub(super) fn folder_name(folder: &Path, others: &[PathBuf]) -> String {
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or(path.as_os_str());
        name.to_string_lossy().into_owned()
    };
    let own = name(folder);
    let same = others.iter().filter(|path| name(path) == own).count();
    match folder.parent() {
        Some(parent) if same > 1 => format!("{own} (in {})", name(parent)),
        _ => own,
    }
}

impl QuickTask {
    pub(super) fn parts(
        &mut self,
        ui: &mut Ui,
        reach: &mut Reach,
        around: &Around<'_>,
    ) -> Option<Ask> {
        let busy = self.busy();
        let mut ask = None;
        ui.horizontal_top(|ui| {
            let choices = [(true, "Existing task"), (false, "New task")];
            if let Some(existing) = switch(ui, choices, self.existing, !busy) {
                self.turn_to(existing);
            }
            self.device_pick(ui, reach);
        });
        if self.existing {
            self.recipient_pick(ui, reach, around);
        } else {
            ui.horizontal_top(|ui| {
                let mut wide = ui.available_width();
                if self.remote.as_ref().is_none_or(super::Remote::has_folder) {
                    wide = ((wide - ui.spacing().item_spacing.x) / 2.).floor();
                }
                let agent = |ui: &mut Ui| self.agent_pick(ui, reach, around);
                ask = ui.allocate_ui(vec2(wide, 0.), agent).inner;
                ask = ask.take().or(self.folder_pick(ui, reach, around));
            });
            self.group_row(ui, reach);
            ask = ask.take().or(self.account_form(ui));
            let remote = self.remote.as_mut();
            let form = remote.and_then(|remote| remote.folder_form(ui));
            ask = ask.take().or(form.map(Ask::Folder));
            for agent in around.setup.agents.iter().filter(|a| a.installing) {
                install_status(ui, agent.provider, agent.install_progress);
            }
        }
        if let Some(title) = &self.title
            && tag(ui, title, "Use an automatic title")
        {
            self.title = None;
        }
        if self.asks {
            context(ui, "Ask before commands and edits where supported.");
        }
        if let Some((title, _)) = &self.call {
            if tag(ui, &format!("Call: {title}"), "Leave the call out") {
                self.call = None;
            } else if self.remote.is_some() {
                context(ui, "Choose This computer to share the saved call file.");
            }
        }
        if let Some((_, task)) = &self.task
            && tag(ui, &format!("Task · {task}"), "Unlink task")
        {
            self.task = None;
        }
        self.file_row(ui);
        ask = ask.take().or(self.field(ui, around));
        ask.or(self.notes(ui))
    }

    fn device_pick(&mut self, ui: &mut Ui, reach: &mut Reach) {
        if self.hosts.is_empty() && self.remote.is_none() {
            return;
        }
        let here = "This computer";
        let current = self.remote.as_ref().map(|remote| remote.device.clone());
        let name = self.remote.as_ref().map(|remote| remote.name.clone());
        let pick = Pick {
            name: "Device",
            text: name.as_deref().unwrap_or(here),
            hint: "",
            mark: PickMark::Computer,
            arrow: true,
            paths: false,
        };
        let chosen = pick.show(ui, !self.busy(), reach, |ui| {
            let mut chosen = None;
            if MenuItem::new(here)
                .checked(current.is_none())
                .show(ui, true)
            {
                chosen = Some(None);
            }
            for host in &self.hosts {
                let on = current.as_ref() == Some(&host.device);
                if MenuItem::new(&host.name).checked(on).show(ui, true) {
                    chosen = Some(Some(host.device.clone()));
                }
            }
            chosen
        });
        if let Some(chosen) = chosen.flatten()
            && chosen != current
        {
            self.turn_to_device(chosen);
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn recipients(&self, around: &Around<'_>) -> Vec<Recipient> {
        self.remote.as_ref().map_or_else(
            || local_recipients(around.sessions, around.names),
            super::Remote::recipients,
        )
    }

    fn recipient_pick(&mut self, ui: &mut Ui, reach: &mut Reach, around: &Around<'_>) {
        let rows = self.recipients(around);
        let chosen = rows.iter().find(|row| self.is_chosen(&row.choice));
        let loading = self.remote.as_ref().is_some_and(super::Remote::loading);
        let text = match chosen {
            Some(row) => row.title.as_str(),
            None if loading && rows.is_empty() => "Looking for tasks…",
            None if rows.is_empty() => "No existing tasks yet",
            None => "Choose a task",
        };
        let mark = chosen.and_then(|row| row.provider);
        let hint = chosen.map(|row| format!("{}\n{}", row.title, row.note));
        let pick = Pick {
            name: "Task",
            text,
            hint: hint.as_deref().unwrap_or_default(),
            mark: mark.map_or(PickMark::None, PickMark::Agent),
            arrow: true,
            paths: false,
        };
        let picked = pick.show(ui, !self.busy() && !rows.is_empty(), reach, |ui| {
            let mut picked = None;
            for row in &rows {
                let item = MenuItem::new(&row.title).note(&row.note);
                if item.checked(self.is_chosen(&row.choice)).show(ui, true) {
                    picked = Some(row.choice.clone());
                }
            }
            picked
        });
        if let Some(picked) = picked.flatten() {
            self.choose(picked);
        }
    }

    fn agent_pick(&mut self, ui: &mut Ui, reach: &mut Reach, around: &Around<'_>) -> Option<Ask> {
        let profiles: Vec<_> = match &self.remote {
            Some(remote) => remote.profiles(),
            None => around.setup.interactive_profiles(),
        }
        .into_iter()
        .map(|profile| {
            let label = agent_caption(profile.provider, Some(&profile.name));
            (Choice::profile(profile), profile.provider, label)
        })
        .collect();
        let chosen = profiles.iter().find(|(choice, ..)| self.is_chosen(choice));
        let loading = self.remote.as_ref().is_some_and(super::Remote::loading);
        let text = match chosen {
            Some((_, _, label)) => label.as_str(),
            None if loading && profiles.is_empty() => "Looking for agents…",
            None if profiles.is_empty() && self.remote.is_some() => "No available agents",
            None => "Pick an agent",
        };
        let pick = Pick {
            name: "Agent",
            text,
            hint: "",
            mark: chosen.map_or(PickMark::None, |(_, agent, _)| PickMark::Agent(*agent)),
            arrow: true,
            paths: false,
        };
        let here = self.remote.is_none();
        let usable = !self.busy() && (here || !profiles.is_empty());
        let picked = pick.show(ui, usable, reach, |ui| {
            let mut picked = None;
            for (choice, _, label) in &profiles {
                let item = MenuItem::new(label).checked(self.is_chosen(choice));
                if item.show(ui, true) {
                    picked = Some(Picked::Choice(choice.clone()));
                }
            }
            if here {
                if !profiles.is_empty() {
                    menu_divider(ui);
                }
                let ready = self.setting.is_none();
                picked = picked.or(more_agents(ui, around.setup, ready));
            }
            picked
        });
        match picked.flatten()? {
            Picked::Choice(choice) => self.choose(choice),
            Picked::Account(provider) => self.account = Some((provider, String::new())),
            Picked::Install(provider) => return Some(Ask::Install(provider)),
        }
        None
    }

    fn folder_pick(&mut self, ui: &mut Ui, reach: &mut Reach, around: &Around<'_>) -> Option<Ask> {
        let busy = self.busy();
        if let Some(remote) = &mut self.remote {
            return remote.folder_pick(ui, !busy, reach).map(Ask::Folder);
        }
        let folder = self.folder(around.folder);
        let folders = recent_folders(around.sessions, &folder);
        let path = folder.to_string_lossy();
        let pick = Pick {
            name: "Folder",
            text: &folder_name(&folder, &folders),
            hint: &path,
            mark: PickMark::Folder,
            arrow: true,
            paths: true,
        };
        let picked = pick.show(ui, !self.busy(), reach, |ui| {
            let mut picked = None;
            for other in &folders {
                let name = folder_name(other, &folders);
                let path = other.to_string_lossy();
                let item = MenuItem::new(&name).detail(&path);
                if item.checked(*other == folder).show(ui, true) {
                    picked = Some(Some(other.clone()));
                }
            }
            menu_divider(ui);
            if MenuItem::new("Choose…").show(ui, true) {
                picked = Some(None);
            }
            picked
        });
        match picked.flatten()? {
            Some(folder) => {
                self.project = Some(folder);
                None
            }
            None => Some(Ask::ChooseFolder),
        }
    }

    fn group_row(&mut self, ui: &mut Ui, reach: &mut Reach) {
        let busy = self.busy();
        if let Some(group) = &mut self.group {
            group.show(ui, !busy, reach, &mut self.project);
        } else if let Some(remote) = &self.remote
            && let Some(name) = remote.group_name()
        {
            context(ui, &format!("In {name} on {}", remote.name));
        }
    }

    fn account_form(&mut self, ui: &mut Ui) -> Option<Ask> {
        let waits = self.setting.is_some();
        let (provider, name) = self.account.as_mut()?;
        let naming = Naming {
            title: &format!("{} account name", provider.label()),
            hint: "Personal or Company",
            limit: 50,
            save: "Save",
            ready: !waits,
            starts: false,
        };
        if naming.show(ui, name)? {
            return Some(Ask::SaveAccount(*provider, name.trim().to_owned()));
        }
        self.account = None;
        None
    }

    fn file_row(&mut self, ui: &mut Ui) {
        if self.draft.files.is_empty() {
            return;
        }
        let files = self.draft.files.list.iter();
        let names: Vec<_> = files.map(|file| file.name()).collect();
        let files = names.iter().map(|name| FileTag { name, copy: false });
        let pressed = file_tags(ui, true, files);
        // The host still reads the files of words that are on their way.
        if let Some((index, FileAction::Remove)) = pressed
            && !self.busy()
        {
            self.draft.files.list.remove(index);
        }
    }

    fn field(&mut self, ui: &mut Ui, around: &Around<'_>) -> Option<Ask> {
        let busy = self.busy();
        let button = match (self.existing, busy) {
            (true, false) => "Send",
            (true, true) => "Sending…",
            (false, false) => "Start",
            (false, true) => "Starting…",
        };
        let field = TaskField {
            hint: "Say what to do, or hold F9 and say it",
            attaches: true,
            button,
            ready: self.ready(around),
            busy,
            focus: std::mem::take(&mut self.focus_editor),
        };
        let written = field.show(ui, &mut self.draft.text);
        let shot = !busy && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F8));
        if written.send {
            Some(Ask::Send)
        } else if written.attach {
            Some(Ask::ChooseFiles)
        } else {
            shot.then_some(Ask::Screenshot)
        }
    }

    /// What keeps the words from going out, and what went wrong.
    fn notes(&mut self, ui: &mut Ui) -> Option<Ask> {
        let mut ask = None;
        if !self.fits() {
            context(ui, "Messages can be up to 4,000 characters.");
        }
        if let Some(remote) = &self.remote {
            let files = &self.draft.files;
            if !files.is_empty() && files.one_picture().is_none() {
                let note = "Another device takes one PNG or JPEG with a message.";
                context(ui, note);
            }
            if self.existing && !remote.loading() && remote.recipients().is_empty() {
                context(ui, "No tasks on this device are accepting messages.");
            }
            if let Some(error) = &remote.error {
                trouble(ui, error);
            }
        }
        if let Some(setting) = &self.setting {
            context(ui, setting.says);
        }
        if let Some(notice) = &self.notice {
            context(ui, notice);
        }
        if let Some(error) = &self.error {
            trouble(ui, error);
            if self.clears {
                let clear = BannerButton {
                    label: "Clear",
                    style: SmallStyle::Quiet,
                    enabled: true,
                    action: Ask::Clear,
                };
                ask = offers(ui, "clear", vec![clear]);
            }
        }
        ask
    }

    fn is_chosen(&self, choice: &Choice) -> bool {
        same_choice(self.choice.as_ref(), choice)
    }
}

enum Picked {
    Choice(Choice),
    Account(Provider),
    Install(Provider),
}

/// More accounts, and agents that are not on this computer yet.
fn more_agents(ui: &mut Ui, setup: &LocalSetup, ready: bool) -> Option<Picked> {
    let mut picked = None;
    for agent in &setup.agents {
        let (provider, name) = (agent.provider, agent.provider.label());
        if agent.executable.is_some() {
            if provider != Provider::Hermes
                && MenuItem::new(&format!("+ Add {name} account")).show(ui, true)
            {
                picked = Some(Picked::Account(provider));
            }
        } else if agent.installing {
            MenuItem::new(&format!("Installing {name}…")).show(ui, false);
        } else if agent.can_install && MenuItem::new(&format!("Install {name}")).show(ui, ready) {
            picked = Some(Picked::Install(provider));
        }
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: u64, folder: &str, updated: u64) -> Session {
        serde_json::from_value(serde_json::json!({
            "id": id, "pid": 32, "folder": folder, "updated_at": updated,
            "cli": {"provider": "codex", "id": "work", "name": "Work"},
            "label": "Fix the login · Codex", "waiting": 1
        }))
        .unwrap()
    }

    #[test]
    fn the_newest_agent_is_first_with_its_account_folder_and_state() {
        let mut ended = session(3, "/work/site", 90);
        ended.ended = true;
        let rows = [
            session(1, "/work/site", 10),
            session(2, "/work/app", 20),
            ended,
        ];
        let rows = local_recipients(&rows, &SessionNames::default());
        let ids: Vec<_> = rows.iter().map(|row| row.choice.clone()).collect();
        assert_eq!(ids, [Choice::Local(2, 32), Choice::Local(1, 32)]);
        assert_eq!(rows[0].title, "Fix the login");
        assert_eq!(rows[0].note, "Codex · Work · app · Waiting for you");
    }

    #[test]
    fn folders_are_the_chosen_one_and_those_with_the_latest_work() {
        let root = if cfg!(windows) { "C:\\work" } else { "/work" };
        let path = |name: &str| Path::new(root).join(name);
        let row = |id, name: &str, at| session(id, &path(name).to_string_lossy(), at);
        let mut rows: Vec<_> = (1..=8).map(|n| row(n, &format!("p{n}"), n)).collect();
        rows.push(row(9, "p8", 50));
        rows.push(session(10, "relative", 60));
        let folders = recent_folders(&rows, &path("own"));
        assert_eq!(folders, ["own", "p8", "p7", "p6", "p5", "p4"].map(path));

        let same = [path("web").join("site"), path("app").join("site")];
        assert_eq!(folder_name(&same[0], &same), "site (in web)");
        assert_eq!(folder_name(&same[1], &same[1..]), "site");
        assert_eq!(folder_name(Path::new("/"), &[]), "/");
    }
}
