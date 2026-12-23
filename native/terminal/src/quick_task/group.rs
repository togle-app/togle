//! A group is a display choice. Resolve the new CLI's folder separately,
//! then apply any placement to the one master the host just returned.
use super::{Choice, LocalSetup, PathBuf, QuickTask, Session, egui};
use togle_session::{Action, AgentGroups, GroupChange, Reply};

pub(crate) struct GroupTarget {
    pub key: String,
    pub name: String,
    pub folder: Option<PathBuf>,
}

pub(crate) struct GroupPicker {
    options: Vec<GroupTarget>,
    selected: Option<usize>,
    version: u64,
}

impl GroupPicker {
    pub fn new(options: Vec<GroupTarget>, key: &str, version: u64) -> Self {
        let selected = options.iter().position(|target| target.key == key);
        Self {
            options,
            selected,
            version,
        }
    }

    fn current(&self) -> Option<&GroupTarget> {
        self.selected.and_then(|i| self.options.get(i))
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, project: &mut Option<PathBuf>) {
        let previous = self.selected;
        let current = self
            .current()
            .map_or("Automatic group", |target| target.name.as_str());
        let mut selected = previous;
        egui::ComboBox::from_id_salt("quick-task-group")
            .selected_text(current)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut selected, None, "Automatic group");
                for (index, target) in self.options.iter().enumerate() {
                    let button = ui.selectable_value(&mut selected, Some(index), &target.name);
                    if let Some(folder) = &target.folder {
                        button.on_hover_text(folder.to_string_lossy());
                    }
                }
            });
        if previous != selected {
            self.selected = selected;
            if let Some(folder) = self.current().and_then(|target| target.folder.clone()) {
                *project = Some(folder);
            }
        }
    }

    // Confirm that the item the user saw hasn't been renamed or removed
    // in a second window. Never start a CLI if the choice went stale.
    pub(super) fn confirm(
        &mut self,
        call: &mut impl FnMut(Action) -> std::io::Result<Reply>,
    ) -> Result<(), String> {
        let Some(target) = self.current() else {
            return Ok(());
        };
        match call(Action::AgentGroups {
            known: Some(self.version),
        }) {
            Ok(Reply::Ok) => Ok(()),
            Ok(Reply::AgentGroups(groups)) => {
                let name = crate::agent_group::name(&groups, &target.key, target.folder.as_deref());
                if name != target.name
                    || (target.key.starts_with("made:")
                        && !groups.made.iter().any(|g| g.key == target.key))
                {
                    self.options.clear();
                    self.selected = None;
                    Err("The selected group changed. Choose Automatic group or reopen the group before starting.".into())
                } else {
                    self.version = groups.version;
                    Ok(())
                }
            }
            _ => Err("Could not check the destination group. Your draft is still here.".into()),
        }
    }

    pub(super) fn place(
        self,
        session: &Session,
        call: &mut impl FnMut(Action) -> std::io::Result<Reply>,
    ) -> Result<(), String> {
        let Some(target) = self.current() else {
            return Ok(());
        };
        if AgentGroups::home(session) == target.key {
            return Ok(());
        }
        let change = GroupChange::Place {
            session: session.id,
            group: Some(target.key.clone()),
        };
        if matches!(call(Action::ChangeAgentGroups{version:self.version,change}),Ok(Reply::AgentGroups(groups)) if groups.group(session)==target.key)
        {
            Ok(())
        } else {
            Err("The session started, but its group is unconfirmed. Check Agents. Your message is still here.".into())
        }
    }
}

impl QuickTask {
    fn begin_group_pick(&mut self) -> bool {
        self.open = true;
        if self.has_unfinished_input() {
            if !self.busy() {
                self.error=Some("You already have a draft. Its destination is unchanged. Send or clear it before starting in another group.".into());
            }
            return false;
        }
        self.checked = None;
        self.new_task = None;
        self.error = None;
        self.focus_editor = true;
        true
    }

    pub(crate) fn open_paired_group(&mut self, target: crate::agent_group::paired::Target) {
        if !self.begin_group_pick() {
            return;
        }
        self.choice = None;
        self.group = None;
        self.project = None;
        self.remote = Some(super::Remote::for_group(target));
    }

    pub(crate) fn open_group(&mut self, picker: GroupPicker, setup: &LocalSetup) {
        if !self.begin_group_pick() {
            return;
        }
        let profiles = setup.background_profiles();
        let previous = if self.remote.is_none() {
            self.choice.take()
        } else {
            None
        };
        self.remote = None;
        self.project = picker.current().and_then(|target| target.folder.clone());
        self.choice = profiles
            .iter()
            .map(|profile| Choice::profile(profile).0)
            .find(|choice| Some(choice) == previous.as_ref())
            .or_else(|| profiles.first().map(|profile| Choice::profile(profile).0));
        self.group = Some(picker);
    }
}
