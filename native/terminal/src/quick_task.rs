use eframe::egui;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::ui::SessionNames;
use togle_session::{Action, AgentProfile, LocalSetup, PairedHost, Provider, Reply, Session};

fn launch_terminal(provider: Provider, id: &str, folder: impl Into<PathBuf>) -> Action {
    Action::LaunchProfile {
        provider,
        id: id.to_owned(),
        folder: folder.into(),
    }
}

fn valid_assignment_prompt(prompt: &str) -> bool {
    !prompt.trim().is_empty()
        && togle_session::quote::fits_reply(prompt)
        && prompt
            .chars()
            .all(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
}

mod assignment;
mod group;
mod remote;
pub(crate) use assignment::TaskAssignment;
pub(crate) use group::{GroupPicker, GroupTarget};
use remote::Remote;

pub(crate) fn project_picker(ui: &mut egui::Ui, project: &mut Option<PathBuf>, fallback: &str) {
    let path = project.as_deref().unwrap_or_else(|| Path::new(fallback));
    let picked = ui
        .horizontal_wrapped(|ui| {
            ui.weak(path.to_string_lossy());
            if ui.small_button("Choose folder…").clicked() {
                let picker = rfd::FileDialog::new();
                return if path.is_dir() {
                    picker.set_directory(path)
                } else {
                    picker
                }
                .pick_folder();
            }
            None
        })
        .inner;
    if let Some(picked) = picked {
        *project = Some(picked);
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Destination {
    Local {
        id: u64,
        pid: u32,
        launched: bool,
    },
    Created {
        id: u64,
        pid: u32,
        task: Option<u64>,
    },
    Paired {
        device: String,
        task: String,
        receipt: PairedReceipt,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PairedReceipt {
    Message,
    Missing,
    Linked { id: u64, scope: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Choice {
    Local(u64, u32),
    Remote(String),
    Profile(Provider, String),
}

impl Choice {
    fn profile(profile: &AgentProfile) -> (Self, String) {
        (
            Self::Profile(profile.provider, profile.id.clone()),
            format!("New session · {}", profile.label()),
        )
    }
}

fn eligible(row: &Session) -> bool {
    row.agent_item() && !row.ended
}

fn local_choices(
    sessions: &[Session],
    names: &SessionNames,
    setup: &LocalSetup,
) -> Vec<(Choice, String)> {
    sessions
        .iter()
        .filter(|row| eligible(row))
        .map(|row| {
            let name = names.session(row);
            let folder = row.folder.file_name().unwrap_or_default().to_string_lossy();
            (Choice::Local(row.id, row.pid), format!("{name} · {folder}"))
        })
        .chain(setup.background_profiles().into_iter().map(Choice::profile))
        .collect()
}

#[derive(Default)]
struct Draft {
    text: String,
    image: Option<tempfile::TempPath>,
    screenshot: crate::screenshot::Screenshot,
}

impl Draft {
    fn image_path(&self) -> Option<PathBuf> {
        self.image.as_deref().map(Path::to_path_buf)
    }

    fn valid(&self) -> bool {
        !self.screenshot.has_unfinished_input()
            && (valid_assignment_prompt(&self.text)
                || (self.text.is_empty() && self.image.is_some()))
    }

    fn local_message(&self, session: u64) -> Action {
        if let Some(source) = self.image_path() {
            Action::SendChatImage {
                session,
                text: self.text.clone(),
                source,
            }
        } else {
            Action::CodexSend {
                session,
                text: self.text.clone(),
                quote: None,
                draft_version: None,
            }
        }
    }

    fn attach(&mut self, path: &Path) -> anyhow::Result<()> {
        use anyhow::ensure;
        use std::io::Read;
        let file = std::fs::File::open(path)?;
        const LIMIT: u64 = 8 * 1024 * 1024;
        ensure!(
            file.metadata()?.is_file() && file.metadata()?.len() <= LIMIT,
            "Choose a PNG or JPEG up to 8 MB."
        );
        let mut temp = tempfile::NamedTempFile::new()?;
        let count = std::io::copy(&mut file.take(LIMIT + 1), &mut temp)?;
        ensure!(
            (1..=LIMIT).contains(&count),
            "Choose a PNG or JPEG up to 8 MB."
        );
        let format = image::ImageReader::open(temp.path())?
            .with_guessed_format()?
            .format();
        ensure!(
            matches!(
                format,
                Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
            ),
            "Choose a PNG or JPEG image."
        );
        self.image = Some(temp.into_temp_path());
        Ok(())
    }
}

#[derive(Default)]
pub struct QuickTask {
    pub open: bool,
    draft: Draft,
    choice: Option<Choice>,
    group: Option<GroupPicker>,
    focus_editor: bool,
    project: Option<PathBuf>,
    hosts: Vec<PairedHost>,
    checked: Option<Instant>,
    remote: Option<Remote>,
    starting: Option<(u64, Instant)>,
    new_task: Option<(u64, u32)>,
    can_link: bool,
    last_check: Option<Instant>,
    error: Option<String>,
}

impl QuickTask {
    fn busy(&self) -> bool {
        self.starting.is_some() || self.remote.as_ref().is_some_and(Remote::sending)
    }

    pub fn has_unfinished_input(&self) -> bool {
        !self.draft.text.is_empty()
            || self.draft.image.is_some()
            || self.draft.screenshot.has_unfinished_input()
            || self.busy()
    }

    pub(crate) fn open_from_tasks(&mut self, prompt: String, setup: &LocalSetup) {
        self.open = true;
        if self.has_unfinished_input() {
            self.error = Some(
                "Finish the open New task first. Your original task is still in Tasks.".into(),
            );
            return;
        }
        self.group = None;
        self.remote = None;
        self.project = None;
        self.new_task = None;
        self.choice = setup
            .background_profiles()
            .first()
            .map(|profile| Choice::profile(profile).0);
        self.draft.text = prompt;
        self.error = None;
        self.focus_editor = true;
    }

    fn refresh_hosts(&mut self, client: &mut Client) {
        if self
            .checked
            .is_some_and(|last| last.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        self.checked = Some(Instant::now());
        self.hosts = match client.call(Action::DeviceSetup) {
            Ok(Reply::DeviceSetup(status)) if status.available => status.hosts,
            _ => Vec::new(),
        };
        if let Some(remote) = &self.remote
            && !remote.sending()
            && remote.group_name().is_none()
            && !self.hosts.iter().any(|host| host.device == remote.device)
        {
            self.remote = None;
            self.choice = None;
            self.error = Some("This computer is no longer available. Choose a destination.".into());
        }
    }

    fn device_picker(&mut self, ui: &mut egui::Ui) {
        if self.hosts.is_empty() && self.remote.is_none() {
            return;
        }
        let previous = self.remote.as_ref().map(|remote| remote.device.clone());
        let mut target = previous.clone();
        egui::ComboBox::from_id_salt("quick-task-device")
            .selected_text(
                self.remote
                    .as_ref()
                    .map_or("This computer", |remote| remote.name.as_str()),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut target, None, "This computer");
                for host in &self.hosts {
                    ui.selectable_value(&mut target, Some(host.device.clone()), &host.name);
                }
            });
        if previous != target {
            self.new_task = None;
            self.group = None;
            self.choice = None;
            self.error = None;
            self.remote = self
                .hosts
                .iter()
                .find(|host| Some(&host.device) == target.as_ref())
                .map(|host| Remote::new(host.device.clone(), host.name.clone()));
            ui.ctx().request_repaint();
        }
    }

    fn recipients(
        &mut self,
        ui: &mut egui::Ui,
        sessions: &[Session],
        names: &SessionNames,
        setup: &LocalSetup,
        folder: &str,
    ) -> bool {
        self.device_picker(ui);
        let choices = self
            .remote
            .as_ref()
            .map_or_else(|| local_choices(sessions, names, setup), Remote::choices);
        let name = choices
            .iter()
            .find(|(id, _)| Some(id) == self.choice.as_ref());
        egui::ComboBox::from_id_salt("quick-task-destination")
            .selected_text(name.map_or("Choose a session or profile", |(_, name)| name.as_str()))
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for (choice, name) in &choices {
                    if ui
                        .selectable_value(&mut self.choice, Some(choice.clone()), name)
                        .clicked()
                    {
                        self.error = None;
                        if self
                            .new_task
                            .is_some_and(|(id, pid)| choice != &Choice::Local(id, pid))
                        {
                            self.new_task = None;
                        }
                        if matches!(choice, Choice::Local(..)) {
                            self.group = None;
                        }
                        if let Some(remote) = &mut self.remote {
                            remote.error = None;
                        }
                        ui.close();
                    }
                }
            });
        if let Some(remote) = &self.remote {
            if remote.loading() {
                ui.spinner();
            }
            if let Some(error) = &remote.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if (remote.group_name().is_some() || matches!(self.choice, Some(Choice::Profile(..))))
                && let Some(project) = remote.folder()
            {
                ui.weak(project);
            }
            if !remote.loading() && choices.is_empty() && remote.error.is_none() {
                ui.weak("No conversations or chat profiles are available. Check sharing on this computer.");
            }
        } else if matches!(self.choice, Some(Choice::Profile(..))) {
            if let Some(group) = self.group.as_mut() {
                group.show(ui, &mut self.project);
            }
            project_picker(ui, &mut self.project, folder);
        } else if choices.is_empty() {
            ui.weak("Set up a CLI profile in Agents to start a task.");
        }
        choices
            .iter()
            .any(|(id, _)| Some(id) == self.choice.as_ref())
            && !self.remote.as_ref().is_some_and(Remote::loading)
    }

    fn editor(&mut self, ui: &mut egui::Ui, ready: bool) -> bool {
        let editor = ui.add(
            egui::TextEdit::multiline(&mut self.draft.text)
                .hint_text("What should the agent do?")
                .desired_width(f32::INFINITY)
                .desired_rows(4)
                .char_limit(4000),
        );
        if std::mem::take(&mut self.focus_editor) {
            editor.request_focus();
        }
        if let Some(image) = &self.draft.image {
            let size = image.metadata().map_or(0, |file| file.len().div_ceil(1024));
            ui.horizontal(|ui| {
                ui.label(format!("Attached image · {size} KB"));
                if ui.small_button("Remove image").clicked() {
                    self.draft.image = None;
                }
            });
        }
        if !self.draft.text.is_empty() && !valid_assignment_prompt(&self.draft.text) {
            ui.weak("Enter a task message up to 4 KB.");
        }
        let shortcut = editor.has_focus()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        ui.horizontal_wrapped(|ui| {
            if ui.button("Attach image").clicked()
                && let Some(file) = rfd::FileDialog::new()
                    .add_filter("Image", &["png", "jpg", "jpeg"])
                    .pick_file()
            {
                self.error = self
                    .draft
                    .attach(&file)
                    .err()
                    .map(|error| error.to_string());
            }
            if ui.button("Screenshot · F8").clicked()
                || ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::F8))
            {
                self.error = self
                    .draft
                    .screenshot
                    .start()
                    .err()
                    .map(|error| error.to_string());
            }
            if ui.button("Clear").clicked() {
                self.draft = Draft::default();
                self.error = None;
            }
            let enabled = ready && self.draft.valid();
            ui.add_enabled(enabled, egui::Button::new("Send")).clicked() || (enabled && shortcut)
        })
        .inner
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        sessions: &[Session],
        names: &SessionNames,
        setup: &LocalSetup,
        folder: &str,
    ) -> Option<Destination> {
        self.can_link = client.supports_linked_agent_tasks();
        if !self.open && !self.busy() {
            self.checked = None;
            return None;
        }
        self.refresh_hosts(client);
        if let Some(remote) = &mut self.remote {
            ctx.request_repaint_after(Duration::from_millis(200));
            if let Some((task, receipt)) = remote.poll(
                &mut |action| client.call(action),
                &self.draft,
                &mut self.choice,
            ) {
                let device = remote.device.clone();
                self.sent();
                return Some(Destination::Paired {
                    device,
                    task,
                    receipt,
                });
            }
        }
        if let Some((id, since)) = self.starting {
            ctx.request_repaint_after(Duration::from_millis(200));
            if since.elapsed() > Duration::from_secs(25) {
                self.starting = None;
                self.error = Some(
                    "The session is still starting. Your draft is here when it is ready.".into(),
                );
            } else if self
                .last_check
                .is_none_or(|last| last.elapsed() >= Duration::from_millis(200))
            {
                self.last_check = Some(Instant::now());
                if matches!(client.call(Action::CodexChat {session:id}), Ok(Reply::Chat(chat)) if chat.ready && !chat.disconnected)
                {
                    return self.send_local(&mut |action| client.call(action), id);
                }
            }
        }
        if !self.open {
            return None;
        }
        match self.draft.screenshot.preview(ctx) {
            Ok(Some(file)) => self.draft.image = Some(file),
            Err(error) => self.error = Some(error.to_string()),
            _ => {}
        }
        let mut open = true;
        let mut send = false;
        egui::Window::new("New task")
            .open(&mut open)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width(440.0)
            .show(ctx, |ui| {
                if self.busy() {
                    ui.spinner();
                    ui.label("Waiting for the selected agent…");
                    return;
                }
                let ready = self.recipients(ui, sessions, names, setup, folder);
                if self.can_link
                    && self.remote.is_none()
                    && (matches!(self.choice, Some(Choice::Profile(..))) || self.new_task.is_some())
                {
                    ui.weak("The first line names the session and its new task in Tasks.");
                } else if matches!(self.choice, Some(Choice::Profile(..)))
                    && let Some(remote) = &self.remote
                {
                    if remote.can_create_tasks() {
                        ui.weak(format!(
                            "The first line names a new shared task on {}.",
                            remote.name
                        ));
                    } else {
                        ui.weak(
                            "This computer can start a session. Its checklist stays unchanged.",
                        );
                    }
                }
                send = self.editor(ui, ready);
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            });
        self.open = open;
        if !send {
            return None;
        }
        self.submit(&mut |action| client.call(action), folder)
    }

    fn submit(
        &mut self,
        call: &mut impl FnMut(Action) -> std::io::Result<Reply>,
        folder: &str,
    ) -> Option<Destination> {
        if self.busy() || !self.draft.valid() {
            return None;
        }
        let choice = self.choice.clone()?;
        self.error = None;
        if let Some(remote) = &mut self.remote {
            self.error = remote.submit(call, &choice).err();
            if self.error.is_some() && matches!(choice, Choice::Profile(..)) {
                self.choice = None;
            }
            return None;
        }
        match choice {
            Choice::Local(id, _) => return self.send_local(call, id),
            Choice::Profile(provider, id) => {
                if let Some(group) = &mut self.group
                    && let Err(error) = group.confirm(call)
                {
                    self.error = Some(error);
                    return None;
                }
                let folder = self.project.as_deref().unwrap_or_else(|| Path::new(folder));
                match call(launch_terminal(provider, &id, folder)) {
                    Ok(Reply::Started(session)) => {
                        self.choice = Some(Choice::Local(session.id, session.pid));
                        self.new_task = self.can_link.then_some((session.id, session.pid));
                        if let Some(group) = self.group.take()
                            && let Err(error) = group.place(&session, call)
                        {
                            self.error = Some(error);
                            return None;
                        }
                        self.starting = Some((session.id, Instant::now()));
                        self.last_check = None;
                    }
                    Ok(Reply::Error(error)) => self.error = Some(error),
                    _ => {
                        self.choice = None;
                        self.error = Some(
                            "The start is unconfirmed. Check Agents before trying again.".into(),
                        );
                    }
                }
            }
            Choice::Remote(_) => self.error = Some("Select a paired computer.".into()),
        }
        None
    }

    fn send_local(
        &mut self,
        call: &mut impl FnMut(Action) -> std::io::Result<Reply>,
        id: u64,
    ) -> Option<Destination> {
        // The launcher may have reconnected between opening the picker and
        // pressing Send. Resolve both the ID and process against a fresh list.
        let launched = self
            .starting
            .take()
            .is_some_and(|(started, _)| started == id);
        let Some(Choice::Local(selected, pid)) = self.choice else {
            return None;
        };
        let confirmed = matches!(call(Action::List), Ok(Reply::Sessions(sessions)) if sessions.iter().any(|row| {
            selected==id && row.id==id && row.pid==pid && eligible(row)
        }));
        if !confirmed {
            self.choice = None;
            self.error =
                Some("The session changed. Choose its current destination before sending.".into());
            return None;
        }
        let link = self.new_task == Some((id, pid));
        if link && !self.can_link {
            self.error = Some("This host changed. Review the session before sending.".into());
            return None;
        }
        let action = if link {
            Action::QueueAgentTask {
                session: id,
                pid,
                text: self.draft.text.clone(),
                image: self.draft.image_path(),
            }
        } else {
            self.draft.local_message(id)
        };
        match call(action) {
            Ok(Reply::Task(task)) if link && task.sessions == [id] => {
                self.sent();
                Some(Destination::Created {
                    id,
                    pid,
                    task: Some(task.id),
                })
            }
            Ok(Reply::Queued) if link => {
                self.sent();
                Some(Destination::Created {
                    id,
                    pid,
                    task: None,
                })
            }
            Ok(Reply::Queued) => {
                self.sent();
                Some(Destination::Local { id, pid, launched })
            }
            Ok(Reply::Error(error)) => {
                self.error = Some(error);
                None
            }
            _ => {
                self.choice = None;
                self.error =
                    Some("Delivery is unconfirmed. Check the session before sending again.".into());
                None
            }
        }
    }

    fn sent(&mut self) {
        self.open = false;
        self.new_task = None;
        self.group = None;
        self.error = None;
        self.draft = Draft::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::InstalledAgent;

    fn setup() -> LocalSetup {
        LocalSetup {
            agents: Provider::ALL
                .into_iter()
                .map(|provider| InstalledAgent {
                    provider,
                    executable: Some(PathBuf::from(provider.key())),
                    can_install: false,
                    installing: false,
                    install_progress: None,
                    install_error: None,
                })
                .collect(),
            profiles: Provider::ALL
                .into_iter()
                .map(|provider| AgentProfile {
                    provider,
                    id: "personal".into(),
                    name: "Personal".into(),
                })
                .collect(),
        }
    }

    #[test]
    fn tasks_options_preserve_a_quick_task_draft_and_never_send_it() {
        let mut task = QuickTask::default();
        task.open_from_tasks("Prepare a report".into(), &setup());
        assert_eq!(task.draft.text, "Prepare a report");
        assert!(task.open && task.focus_editor && !task.busy());
        assert!(matches!(task.choice, Some(Choice::Profile(..))));
        task.open_from_tasks("Another prompt".into(), &setup());
        assert_eq!(task.draft.text, "Prepare a report");
        assert!(task.error.is_some() && !task.busy());
    }

    #[test]
    fn quick_task_uses_the_same_display_names_without_changing_either_target() {
        let sessions: Vec<Session> = [1125899906842625_u64, 1125899906842626].into_iter().map(|id| {
            serde_json::from_value(serde_json::json!({
                "id":id, "pid":32, "folder":"Project", "cli":{"provider":"claude","id":"project","name":"Original"}
            })).unwrap()
        }).collect();
        let mut groups = togle_session::AgentGroups::default();
        for row in &sessions {
            groups.titles.insert(row.id, "Build".into());
        }
        let names = SessionNames::local(&sessions, &groups);
        let rows = local_choices(&sessions, &names, &setup());
        assert_ne!(rows[0].1, rows[1].1);
        for (row, (target, label)) in sessions.iter().zip(rows) {
            assert_eq!(target, Choice::Local(row.id, row.pid));
            assert!(label.starts_with(names.session(row)));
            assert!(label.contains("Build") && !label.contains(&row.id.to_string()));
        }
    }

    #[test]
    fn local_picker_keeps_provider_identity_and_excludes_background_work() {
        let mut session: Session = serde_json::from_value(serde_json::json!({
            "id":5,"pid":32,"folder":"Project","cli":{"provider":"claude","id":"project","name":"Project"}
        }))
        .unwrap();
        let mut setup = setup();
        let rows = local_choices(&[session.clone()], &SessionNames::default(), &setup);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].0, Choice::Local(5, 32));
        assert_ne!(rows[2].0, rows[3].0);
        session.background_job = Some(5);
        setup.agents[2].executable = None;
        assert_eq!(
            local_choices(&[session], &SessionNames::default(), &setup).len(),
            2
        );
    }

    #[test]
    fn starting_hermes_preserves_the_selected_folder_and_an_unconfirmed_draft() {
        let mut quick = QuickTask {
            choice: Some(Choice::Profile(Provider::Hermes, "project".into())),
            project: Some(PathBuf::from("chosen")),
            open: true,
            ..Default::default()
        };
        quick.draft.text = "Draft".into();
        quick.submit(
            &mut |action| {
                let Action::LaunchProfile {
                    provider,
                    id,
                    folder,
                } = action
                else {
                    panic!()
                };
                assert_eq!(
                    (provider, id, folder),
                    (Provider::Hermes, "project".into(), PathBuf::from("chosen"))
                );
                Ok(Reply::Ok)
            },
            "default",
        );
        assert!(quick.choice.is_none() && quick.has_unfinished_input());
        assert_eq!(quick.draft.text, "Draft");
    }

    fn group_picker() -> GroupPicker {
        GroupPicker::new(
            vec![
                GroupTarget {
                    key: "made:2".into(),
                    name: "Release".into(),
                    folder: None,
                },
                GroupTarget {
                    key: "project:example".into(),
                    name: "Example".into(),
                    folder: Some("example".into()),
                },
            ],
            "made:2",
            2,
        )
    }

    #[test]
    fn group_start_prefers_a_new_cli_without_redirecting_an_existing_message() {
        let mut quick = QuickTask {
            choice: Some(Choice::Local(41, 32)),
            project: Some("existing".into()),
            ..Default::default()
        };
        quick.draft.text = "Already in progress".into();
        quick.open_group(group_picker(), &setup());
        assert!(quick.open && quick.group.is_none());
        assert_eq!(quick.choice, Some(Choice::Local(41, 32)));
        assert_eq!(quick.project.unwrap(), PathBuf::from("existing"));
        assert_eq!(quick.draft.text, "Already in progress");
        let mut quick = QuickTask {
            choice: Some(Choice::Profile(Provider::Hermes, "personal".into())),
            ..Default::default()
        };
        quick.open_group(
            GroupPicker::new(
                vec![GroupTarget {
                    key: "project:example".into(),
                    name: "Example".into(),
                    folder: Some("example".into()),
                }],
                "project:example",
                2,
            ),
            &setup(),
        );
        assert!(quick.open && quick.focus_editor && quick.group.is_some());
        assert_eq!(quick.project.unwrap(), PathBuf::from("example"));
        assert_eq!(
            quick.choice,
            Some(Choice::Profile(Provider::Hermes, "personal".into()))
        );
    }

    #[test]
    fn grouped_launch_checks_the_group_then_places_only_the_returned_master() {
        for confirmed in [false, true] {
            let mut quick = QuickTask {
                choice: Some(Choice::Local(11, 1)),
                ..Default::default()
            };
            quick.open_group(group_picker(), &setup());
            quick.draft.text = "Do this once".into();
            let mut step = 0;
            quick.submit(
                &mut |action| {
                    step += 1;
                    match (step, action) {
                        (1, Action::AgentGroups { known: Some(2) }) => Ok(Reply::Ok),
                        (2, Action::LaunchProfile { folder, .. }) => {
                            assert_eq!(folder, PathBuf::from("Project"));
                            let Reply::Sessions(mut rows) = session_list(32) else {
                                unreachable!()
                            };
                            Ok(Reply::Started(rows.pop().unwrap()))
                        }
                        (
                            3,
                            Action::ChangeAgentGroups {
                                version: 2,
                                change:
                                    togle_session::GroupChange::Place {
                                        session: 41,
                                        group: Some(key),
                                    },
                            },
                        ) => {
                            assert_eq!(key, "made:2");
                            if !confirmed {
                                return Ok(Reply::Error("Group removed".into()));
                            }
                            let mut groups = togle_session::AgentGroups::default();
                            groups.placed.insert(41, key);
                            Ok(Reply::AgentGroups(groups))
                        }
                        _ => panic!("Unexpected action at step {step}"),
                    }
                },
                "Project",
            );
            assert_eq!(step, 3);
            assert_eq!(quick.draft.text, "Do this once");
            assert_eq!(quick.choice, Some(Choice::Local(41, 32)));
            assert_eq!(quick.starting.is_some(), confirmed);
            assert_eq!(quick.error.is_some(), !confirmed);
            assert!(quick.group.is_none());
        }
    }

    #[test]
    fn stale_group_is_detected_before_starting_or_sending() {
        let mut quick = QuickTask::default();
        quick.open_group(group_picker(), &setup());
        quick.draft.text = "Do this once".into();
        quick.submit(
            &mut |action| {
                assert!(matches!(action, Action::AgentGroups { known: Some(2) }));
                Ok(Reply::AgentGroups(togle_session::AgentGroups {
                    version: 3,
                    ..Default::default()
                }))
            },
            "Project",
        );
        assert!(quick.error.is_some() && quick.starting.is_none());
        assert_eq!(quick.draft.text, "Do this once");
    }

    fn session_list(pid: u32) -> Reply {
        Reply::Sessions(vec![
            serde_json::from_value(serde_json::json!({
                "id":41,"pid":pid,"folder":"Project","cli":{"provider":"claude","id":"project","name":"Project"}
            }))
            .unwrap(),
        ])
    }

    #[test]
    fn tasks_are_linked_only_when_the_new_master_accepted_the_message() {
        for stored in [false, true] {
            let mut quick = QuickTask {
                choice: Some(Choice::Local(41, 52)),
                starting: Some((41, Instant::now())),
                can_link: true,
                new_task: Some((41, 52)),
                ..Default::default()
            };
            quick.draft.text = "Review settings".into();
            let mut attempts = 0;
            let mut dispatch = |action| {
                Ok(match action {
                    Action::List => session_list(52),
                    Action::QueueAgentTask {
                        session: 41,
                        pid: 52,
                        text,
                        image: None,
                    } => {
                        assert_eq!(text, "Review settings");
                        attempts += 1;
                        if attempts == 1 {
                            Reply::Error("Still starting".into())
                        } else if stored {
                            Reply::Task(togle_session::Task {
                                id: 99,
                                version: 1,
                                title: text,
                                notes: String::new(),
                                done: false,
                                updated_at: None,
                                sessions: vec![41],
                                links_version: Some(1),
                            })
                        } else {
                            Reply::Queued
                        }
                    }
                    _ => panic!("A denied request must never launch a second terminal"),
                })
            };
            assert_eq!(quick.send_local(&mut dispatch, 41), None);
            assert!(quick.has_unfinished_input() && quick.new_task == Some((41, 52)));
            assert_eq!(
                quick.send_local(&mut dispatch, 41),
                Some(Destination::Created {
                    id: 41,
                    pid: 52,
                    task: stored.then_some(99)
                })
            );
            assert!(!quick.has_unfinished_input() && quick.new_task.is_none());
            assert_eq!(attempts, 2);
        }
    }

    #[test]
    fn keyboard_handoff_is_only_for_the_confirmed_process_just_launched() {
        let mut quick = QuickTask {
            choice: Some(Choice::Local(41, 52)),
            starting: Some((41, Instant::now())),
            ..Default::default()
        };
        quick.draft.text = "Check".into();
        let mut call = |action| match action {
            Action::List => Ok(session_list(52)),
            Action::CodexSend { session: 41, .. } => Ok(Reply::Queued),
            _ => panic!(),
        };
        for launched in [true, false] {
            assert_eq!(
                quick.send_local(&mut call, 41),
                Some(Destination::Local {
                    id: 41,
                    pid: 52,
                    launched
                })
            );
            assert!(!quick.busy());
            quick.draft.text = "Check again".into();
        }
    }

    #[test]
    fn never_delivers_to_a_reused_session_number_after_reconnecting() {
        let mut quick = QuickTask {
            choice: Some(Choice::Local(41, 52)),
            ..Default::default()
        };
        quick.draft.text = "Still editing".into();
        quick.submit(
            &mut |action| {
                assert!(matches!(action, Action::List));
                Ok(session_list(53))
            },
            "project",
        );
        assert!(quick.choice.is_none());
        assert_eq!(quick.draft.text, "Still editing");
    }

    #[test]
    fn an_image_send_keeps_the_reviewed_file_until_the_host_confirms() {
        let mut quick = QuickTask {
            choice: Some(Choice::Local(41, 52)),
            open: true,
            ..Default::default()
        };
        let path = tempfile::NamedTempFile::new().unwrap().into_temp_path();
        let source = path.to_path_buf();
        quick.draft.image = Some(path);
        quick.submit(
            &mut |action| {
                Ok(if matches!(action, Action::List) {
                    session_list(52)
                } else {
                    Reply::Error("Unsupported image".into())
                })
            },
            "project",
        );
        assert!(source.exists() && quick.has_unfinished_input());
        assert_eq!(
            quick.submit(
                &mut |action| {
                    if matches!(action, Action::List) {
                        return Ok(session_list(52));
                    }
                    let Action::SendChatImage {
                        session,
                        source: path,
                        text,
                    } = action
                    else {
                        panic!()
                    };
                    assert_eq!(path, source);
                    assert_eq!(session, 41);
                    assert!(text.is_empty());
                    Ok(Reply::Queued)
                },
                "project"
            ),
            Some(Destination::Local {
                id: 41,
                pid: 52,
                launched: false
            })
        );
        assert!(!source.exists() && !quick.has_unfinished_input());
    }
}
