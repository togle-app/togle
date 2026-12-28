//! A group is a display choice. Resolve the new CLI's folder separately,
//! then apply any placement to the one master the host just returned.
use super::{Call, Choice, LocalSetup, PathBuf, QuickTask, Session, egui};
use togle_native_terminal::ui::{
    MenuItem,
    task_box::{Pick, PickMark, Reach},
};
use togle_session::{Action, AgentGroups, GroupChange, Reply};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GroupTarget {
    pub key: String,
    pub name: String,
    pub folder: Option<PathBuf>,
}

#[derive(Clone, Debug)]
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

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        enabled: bool,
        reach: &mut Reach,
        project: &mut Option<PathBuf>,
    ) {
        let automatic = "Automatic group";
        let pick = Pick {
            name: "Group",
            text: self.current().map_or(automatic, |target| &target.name),
            hint: "",
            mark: PickMark::None,
            arrow: true,
            paths: true,
        };
        let selected = pick.show(ui, enabled, reach, |ui| {
            let mut selected = None;
            let item = MenuItem::new(automatic).checked(self.selected.is_none());
            if item.show(ui, true) {
                selected = Some(None);
            }
            for (index, target) in self.options.iter().enumerate() {
                let folder = target.folder.as_deref().unwrap_or("".as_ref());
                let folder = folder.to_string_lossy();
                let item = MenuItem::new(&target.name).detail(&folder);
                if item.checked(self.selected == Some(index)).show(ui, true) {
                    selected = Some(Some(index));
                }
            }
            selected
        });
        if let Some(selected) = selected.flatten()
            && selected != self.selected
        {
            self.selected = selected;
            if let Some(folder) = self.current().and_then(|target| target.folder.clone()) {
                *project = Some(folder);
            }
        }
    }

    /// The group as it is now. It comes back with the reason when it is gone.
    pub(super) fn confirmed(mut self, call: &mut Call<'_>) -> Result<Self, (Self, String)> {
        match self.confirm(call) {
            Ok(()) => Ok(self),
            Err(problem) => Err((self, problem)),
        }
    }

    // Confirm that the item the user saw hasn't been renamed or removed
    // in a second window. Never start a CLI if the choice went stale.
    fn confirm(&mut self, call: &mut Call<'_>) -> Result<(), String> {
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

    pub(super) fn place(self, session: &Session, call: &mut Call<'_>) -> Result<(), String> {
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
            Err("The session started, but its group is unconfirmed. Check Sessions. Your message is still here.".into())
        }
    }
}

impl QuickTask {
    pub(crate) fn open_paired_group(&mut self, target: crate::agent_group::paired::Target) {
        if self.begin() {
            self.remote = Some(super::Remote::for_group(target));
        }
        self.from_page = true;
    }

    pub(crate) fn open_group(&mut self, picker: GroupPicker, setup: &LocalSetup) {
        let previous = self.choice.clone().filter(|_| self.remote.is_none());
        self.from_page = true;
        if !self.begin() {
            return;
        }
        self.project = picker.current().and_then(|target| target.folder.clone());
        self.choice = setup
            .interactive_profiles()
            .into_iter()
            .map(Choice::profile)
            .find(|choice| Some(choice) == previous.as_ref());
        self.group = Some(picker);
    }
}
