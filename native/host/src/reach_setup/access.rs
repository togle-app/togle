#[cfg(feature = "geni-api")]
mod assistant;
mod checks;
mod inherited;
mod phone;
mod sharing;
use super::{
    sharing::{self as projects, SharedFolder as Scope},
    vault::{self, Record, Vault},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
pub(super) use sharing::recipient;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use togle_native_reach::{DeviceKind, Pass, Roster};
use togle_session::WorkspaceView;

const MAX_REPLY_AGE: u64 = 24 * 60 * 60 * 1000;

#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    owner: String,
    membership: u64,
    /// What this computer shared when someone gave it. A grant from an older
    /// Togle gets the one of now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scope: Option<Scope>,
    #[serde(default)]
    terminal: bool,
    #[serde(default)]
    yolo: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chat_epoch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    control_epoch: Option<String>,
}

#[derive(Serialize)]
pub(super) struct GroupGrants {
    chat: Option<String>,
    groups: String,
    control: Option<String>,
    pub(super) terminal: bool,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
struct ProjectGrant {
    owner: String,
    membership: u64,
    folder: PathBuf,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    everything: bool,
    #[serde(default = "initial_project_views")]
    views: BTreeSet<WorkspaceView>,
    #[serde(default)]
    computer_tasks: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    task_epoch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    schedule_epoch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    schedule_creation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inbox_epoch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inbox_workers: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    github_workers: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    calendar_workers: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preparation_epoch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    calendar_epoch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group_epoch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    creation_epoch: Option<String>,
}

/// A start and its first message must use the same control and project
/// permissions. Keep this proof on the launching host only.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub(crate) struct TaskAccess {
    control: Grant,
    create: String,
    group: Option<String>,
}

impl TaskAccess {
    /// Another one whenever someone changes the right to add tasks.
    pub(crate) fn creation(&self) -> &str {
        &self.create
    }

    /// What a goal keeps of the right that started it. It stays the same until
    /// someone takes that right back. YOLO is a right of its own.
    pub(crate) fn mark(&self) -> Result<String> {
        let control = Grant {
            yolo: false,
            ..self.control.clone()
        };
        let mark = serde_json::to_vec(&(control, &self.create))?;
        Ok(format!("{:x}", Sha256::digest(mark)))
    }
}

impl ProjectGrant {
    /// A yes to one folder is not a yes to every project.
    fn covers(&self, folder: &Path, everything: bool) -> bool {
        self.folder == folder && self.everything == everything
    }

    fn can_read_tasks(&self, role: DeviceKind) -> bool {
        match role {
            DeviceKind::Phone => self.views.contains(&WorkspaceView::Tasks),
            DeviceKind::Computer => self.computer_tasks,
            _ => false,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
struct GeniGrant {
    #[serde(default)]
    server: bool,
    owner: String,
    host: String,
    host_membership: u64,
    phone_membership: u64,
    folder: PathBuf,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    everything: bool,
    epoch: String,
    #[serde(default)]
    history: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checks: Option<String>,
}

impl GeniGrant {
    fn matches(&self, roster: &Roster, host: &Pass, phone: &Pass, folder: &Path) -> bool {
        host.role.can_host()
            && self.server == (host.role == DeviceKind::Server)
            && phone.role == DeviceKind::Phone
            && self.owner == roster.owner().device
            && self.host == host.keys.device
            && self.host_membership == host.membership()
            && self.phone_membership == phone.membership()
            && self.folder == folder
            && self.everything == projects::all_for(roster, phone)
    }
}

fn initial_project_views() -> BTreeSet<WorkspaceView> {
    BTreeSet::from([WorkspaceView::Tasks])
}

#[derive(Clone, Copy)]
pub enum Permission {
    Chat,
    Terminal,
    Yolo,
}

pub struct Access {
    root: std::path::PathBuf,
    /// A yes to control the shared work ends when this changes.
    scope: Option<Scope>,
    grants: Option<BTreeMap<String, Grant>>,
    replacing: bool,
    replies: Option<BTreeMap<String, u64>>,
    project: Option<BTreeMap<String, ProjectGrant>>,
    geni: Option<BTreeMap<String, GeniGrant>>,
    server_review: Option<sharing::Pending>,
    #[cfg(feature = "geni-api")]
    assistant_review: Option<assistant::Pending>,
}

impl Access {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.into(),
            scope: Scope::now(),
            grants: None,
            replacing: false,
            replies: None,
            project: None,
            geni: None,
            server_review: None,
            #[cfg(feature = "geni-api")]
            assistant_review: None,
        }
    }

    // Grant records also carry terminal and automatic-control privileges.
    // During replacement neither the worker nor an old cache may authorize
    // a request for the new identity, even if the manager is unchanged.
    pub(super) fn replacing(&mut self, on: bool) {
        if self.replacing != on {
            self.replacing = on;
            self.grants = on.then(BTreeMap::new);
        }
    }

    pub(super) fn retire_chat(vault: &Vault) -> Result<()> {
        vault.save(Record::ChatGrants, "{}")
    }

    fn grants(&mut self) -> Result<&BTreeMap<String, Grant>> {
        if self.grants.is_none() {
            let vault = vault::open(&self.root)?;
            let mut grants: BTreeMap<String, Grant> = read(&vault, Record::ChatGrants)?;
            if self.scope.is_some() {
                let mut older = grants.values_mut().filter(|grant| grant.scope.is_none());
                let mut adopts = false;
                for grant in &mut older {
                    grant.scope.clone_from(&self.scope);
                    adopts = true;
                }
                if adopts {
                    vault.save(Record::ChatGrants, &serde_json::to_string(&grants)?)?;
                }
            }
            self.grants = Some(grants);
        }
        Ok(self.grants.as_ref().expect("grants loaded"))
    }

    pub fn allowed(&mut self, roster: &Roster, pass: &Pass) -> Result<bool> {
        Ok(self.chat(roster, pass)?.is_some())
    }

    // Previous grants did not store generations. They stay valid until
    // revoked. A re-grant always receives a fresh random generation.
    #[cfg(feature = "geni-api")]
    pub(crate) fn goal_permission(
        &mut self,
        roster: &Roster,
        pass: &Pass,
    ) -> Result<(Option<String>, Option<String>, bool)> {
        let grant = self.chat(roster, pass)?.context("Chat access is off.")?;
        Ok((
            grant.chat_epoch.clone(),
            grant.control_epoch.clone(),
            grant.terminal,
        ))
    }

    pub fn terminal(&mut self, roster: &Roster, pass: &Pass) -> Result<bool> {
        Ok(self
            .current(roster, pass)?
            .is_some_and(|grant| grant.terminal))
    }

    /// Whether this device may write to agents here now. With `joined` it has
    /// to be the one that joined then.
    pub fn writes(
        &mut self,
        roster: &Roster,
        device: &str,
        joined: Option<u64>,
        at: u64,
    ) -> Result<bool> {
        let pass = roster
            .trusted(device, at)
            .filter(|pass| joined.is_none_or(|joined| pass.membership() == joined));
        pass.map_or(Ok(false), |pass| self.terminal(roster, pass))
    }

    /// A phone needs its own yes for it. A computer has it with the terminal.
    pub fn yolo(&mut self, roster: &Roster, pass: &Pass) -> Result<bool> {
        Ok(self
            .current(roster, pass)?
            .is_some_and(|grant| grant.terminal && (grant.yolo || pass.role != DeviceKind::Phone)))
    }

    fn project_grants(&mut self) -> Result<&BTreeMap<String, ProjectGrant>> {
        if self.project.is_none() {
            self.project = Some(read(&vault::open(&self.root)?, Record::ProjectTaskGrants)?);
        }
        Ok(self.project.as_ref().expect("project grants loaded"))
    }

    pub fn project(
        &mut self,
        roster: &Roster,
        pass: &Pass,
        folder: &Path,
        view: WorkspaceView,
    ) -> Result<bool> {
        Ok(self
            .project_grants()?
            .get(&pass.keys.device)
            .is_some_and(|grant| {
                eligible_project_view(pass.role, view)
                    && grant.owner == roster.owner().device
                    && grant.membership == pass.membership()
                    && grant.covers(folder, projects::all_for(roster, pass))
                    && match view {
                        WorkspaceView::Tasks => grant.can_read_tasks(pass.role),
                        WorkspaceView::GroupChanges => {
                            grant.views.contains(&WorkspaceView::AgentSetup)
                                && grant.group_epoch.is_some()
                        }
                        WorkspaceView::TaskCreation => {
                            grant.views.contains(&WorkspaceView::AgentSetup)
                                && grant.can_read_tasks(pass.role)
                                && grant.creation_epoch.is_some()
                        }
                        WorkspaceView::ScheduleCreation => {
                            grant.can_read_tasks(pass.role)
                                && grant.schedule_epoch.is_some()
                                && grant.schedule_creation.is_some()
                        }
                        WorkspaceView::ScheduleControl => {
                            grant.can_read_tasks(pass.role) && grant.schedule_epoch.is_some()
                        }
                        WorkspaceView::TaskChanges => {
                            grant.can_read_tasks(pass.role) && grant.task_epoch.is_some()
                        }
                        WorkspaceView::InboxAgents => {
                            grant.views.contains(&WorkspaceView::Inbox)
                                && grant.inbox_workers.is_some()
                        }
                        WorkspaceView::GithubAgents => {
                            grant.views.contains(&WorkspaceView::Inbox)
                                && grant.github_workers.is_some()
                        }
                        WorkspaceView::CalendarAgents => {
                            grant.views.contains(&WorkspaceView::Calendar)
                                && grant.calendar_workers.is_some()
                        }
                        WorkspaceView::CalendarChanges => {
                            grant.views.contains(&WorkspaceView::Calendar)
                                && grant.calendar_epoch.is_some()
                        }
                        WorkspaceView::InboxChat => {
                            grant.views.contains(&WorkspaceView::Inbox)
                                && grant.inbox_epoch.is_some()
                        }
                        WorkspaceView::BriefRequests => {
                            grant.views.contains(&WorkspaceView::Calendar)
                                && grant.views.contains(&view)
                        }
                        _ => grant.views.contains(&view),
                    }
            }))
    }

    // Agent setup by itself never grants the right to reorganize a project.
    // Every re-grant invalidates actions saved from the previous report.
    pub(super) fn group_grants(
        &mut self,
        roster: &Roster,
        pass: &Pass,
        folder: &Path,
    ) -> Result<Option<GroupGrants>> {
        if pass.role != DeviceKind::Computer
            || !self.project(roster, pass, folder, WorkspaceView::GroupChanges)?
        {
            return Ok(None);
        }
        let Some((chat, control, terminal)) = self.current(roster, pass)?.map(|grant| {
            (
                grant.chat_epoch.clone(),
                grant.control_epoch.clone(),
                grant.terminal,
            )
        }) else {
            return Ok(None);
        };
        let Some(groups) = self
            .project_grants()?
            .get(&pass.keys.device)
            .and_then(|grant| grant.group_epoch.clone())
        else {
            return Ok(None);
        };
        Ok(Some(GroupGrants {
            chat,
            groups,
            control,
            terminal,
        }))
    }

    pub fn task_access(
        &mut self,
        roster: &Roster,
        pass: &Pass,
        folder: &Path,
        group: bool,
    ) -> Result<Option<TaskAccess>> {
        let view = WorkspaceView::TaskCreation;
        if !self.project(roster, pass, folder, view)? {
            return Ok(None);
        }
        let Some(control) = self
            .current(roster, pass)?
            .filter(|grant| grant.terminal)
            .cloned()
        else {
            return Ok(None);
        };
        let Some(grant) = self.project_grants()?.get(&pass.keys.device) else {
            return Ok(None);
        };
        if group && grant.group_epoch.is_none() {
            return Ok(None);
        }
        Ok(grant.creation_epoch.as_ref().map(|epoch| TaskAccess {
            control,
            create: epoch.clone(),
            group: group.then(|| grant.group_epoch.clone()).flatten(),
        }))
    }

    #[cfg(any(feature = "geni-api", test))]
    pub fn creation_grant(
        &mut self,
        roster: &Roster,
        pass: &Pass,
        folder: &Path,
    ) -> Result<Option<String>> {
        if !self.project(roster, pass, folder, WorkspaceView::ScheduleCreation)? {
            return Ok(None);
        }
        Ok(self
            .project_grants()?
            .get(&pass.keys.device)
            .and_then(|grant| grant.schedule_creation.clone()))
    }

    #[cfg(any(feature = "geni-api", test))]
    pub fn worker_epoch(
        &mut self,
        roster: &Roster,
        pass: &Pass,
        folder: &Path,
        service: togle_session::Service,
    ) -> Result<Option<String>> {
        let view = service.setup_permission();
        if !self.project(roster, pass, folder, view)? {
            return Ok(None);
        }
        Ok(self
            .project_grants()?
            .get(&pass.keys.device)
            .and_then(|g| match view {
                WorkspaceView::CalendarAgents => g.calendar_workers.clone(),
                WorkspaceView::GithubAgents => g.github_workers.clone(),
                WorkspaceView::InboxAgents => g.inbox_workers.clone(),
                _ => None,
            }))
    }
    pub fn schedule_epoch(
        &mut self,
        roster: &Roster,
        pass: &Pass,
        folder: &Path,
    ) -> Result<Option<String>> {
        if !self.project(roster, pass, folder, WorkspaceView::ScheduleControl)? {
            return Ok(None);
        }
        Ok(self
            .project_grants()?
            .get(&pass.keys.device)
            .and_then(|grant| grant.schedule_epoch.clone()))
    }

    pub fn task_epoch(
        &mut self,
        roster: &Roster,
        pass: &Pass,
        folder: &Path,
    ) -> Result<Option<String>> {
        if !self.project(roster, pass, folder, WorkspaceView::TaskChanges)? {
            return Ok(None);
        }
        Ok(self
            .project_grants()?
            .get(&pass.keys.device)
            .and_then(|grant| grant.task_epoch.clone()))
    }

    /// A meeting button is valid only while the calendar is shared and the
    /// device may ask for briefs, by itself or with the setup of agents.
    /// Allocate an opaque marker on first use, including for existing
    /// memberships. This does not enable any permission.
    pub fn preparation_epoch(
        &mut self,
        roster: &Roster,
        pass: &Pass,
        folder: &Path,
    ) -> Result<Option<String>> {
        let mut allows = |view| self.project(roster, pass, folder, view);
        if !allows(WorkspaceView::Calendar)?
            || !allows(WorkspaceView::AgentSetup)? && !allows(WorkspaceView::BriefRequests)?
        {
            return Ok(None);
        }
        let id = &pass.keys.device;
        let grants = self.project_grants()?;
        if let Some(epoch) = grants.get(id).and_then(|g| g.preparation_epoch.clone()) {
            return Ok(Some(epoch));
        }
        let mut next = grants.clone();
        let epoch = new_grant_epoch()?;
        next.get_mut(id)
            .context("Calendar access changed")?
            .preparation_epoch = Some(epoch.clone());
        vault::open(&self.root)?.save(Record::ProjectTaskGrants, &serde_json::to_string(&next)?)?;
        self.project = Some(next);
        Ok(Some(epoch))
    }

    /// Names the permission to see connected calendars and to change them
    /// after a review. A new one comes with every new permission.
    pub fn calendar_epoch(
        &mut self,
        roster: &Roster,
        pass: &Pass,
        folder: &Path,
    ) -> Result<Option<String>> {
        if !self.project(roster, pass, folder, WorkspaceView::CalendarChanges)? {
            return Ok(None);
        }
        Ok(self
            .project_grants()?
            .get(&pass.keys.device)
            .and_then(|grant| grant.calendar_epoch.clone()))
    }

    pub fn inbox_epoch(
        &mut self,
        roster: &Roster,
        pass: &Pass,
        folder: &Path,
    ) -> Result<Option<String>> {
        if !self.project(roster, pass, folder, WorkspaceView::InboxChat)? {
            return Ok(None);
        }
        Ok(self
            .project_grants()?
            .get(&pass.keys.device)
            .and_then(|grant| grant.inbox_epoch.clone()))
    }

    pub fn set_project(
        &mut self,
        roster: &Roster,
        id: &str,
        folder: PathBuf,
        view: WorkspaceView,
        enabled: bool,
        at: u64,
    ) -> Result<()> {
        self.set_projects(roster, id, folder, &[(view, enabled)], at)
    }

    // Apply all changes to one private copy. Failed validation never writes
    // a partially enabled Inbox, calendar or schedule grant.
    fn set_projects(
        &mut self,
        roster: &Roster,
        id: &str,
        folder: PathBuf,
        changes: &[(WorkspaceView, bool)],
        at: u64,
    ) -> Result<()> {
        let mut next: BTreeMap<_, _> = self
            .project_grants()?
            .iter()
            .filter(|(device, grant)| {
                roster.trusted(device, at).is_some_and(|pass| {
                    matches!(pass.role, DeviceKind::Phone | DeviceKind::Computer)
                        && pass.membership() == grant.membership
                        && grant.owner == roster.owner().device
                })
            })
            .map(|(device, grant)| (device.clone(), grant.clone()))
            .collect();
        for &(view, enabled) in changes {
            if enabled {
                let pass = roster
                    .trusted(id, at)
                    .filter(|pass| eligible_project_view(pass.role, view))
                    .context("This device cannot share that part of the project")?;
                if view == WorkspaceView::TaskCreation && pass.role == DeviceKind::Phone {
                    ensure!(
                        self.terminal(roster, pass)?,
                        "Allow Chat and Terminal for this phone first"
                    );
                }
                let everything = projects::all_for(roster, pass);
                let grant = next.entry(id.into()).or_insert_with(|| ProjectGrant {
                    owner: roster.owner().device.clone(),
                    membership: pass.membership(),
                    folder: folder.clone(),
                    everything,
                    views: BTreeSet::new(),
                    computer_tasks: false,
                    task_epoch: None,
                    schedule_epoch: None,
                    schedule_creation: None,
                    inbox_epoch: None,
                    inbox_workers: None,
                    github_workers: None,
                    calendar_workers: None,
                    preparation_epoch: None,
                    calendar_epoch: None,
                    group_epoch: None,
                    creation_epoch: None,
                });
                if !grant.covers(&folder, everything) {
                    grant.folder = folder.clone();
                    grant.everything = everything;
                    grant.views.clear();
                    grant.computer_tasks = false;
                    grant.task_epoch = None;
                    grant.schedule_epoch = None;
                    grant.schedule_creation = None;
                    grant.inbox_epoch = None;
                    grant.inbox_workers = None;
                    grant.github_workers = None;
                    grant.calendar_workers = None;
                    grant.preparation_epoch = None;
                    grant.calendar_epoch = None;
                    grant.group_epoch = None;
                    grant.creation_epoch = None;
                }
                if view == WorkspaceView::TaskCreation {
                    ensure!(
                        grant.views.contains(&WorkspaceView::AgentSetup)
                            && grant.can_read_tasks(pass.role),
                        "Allow agent setup and share project Tasks first"
                    );
                    if grant.creation_epoch.is_none() {
                        grant.creation_epoch = Some(new_grant_epoch()?)
                    }
                } else if view == WorkspaceView::GroupChanges {
                    ensure!(
                        grant.views.contains(&WorkspaceView::AgentSetup),
                        "Allow agent setup first"
                    );
                    if grant.group_epoch.is_none() {
                        grant.group_epoch = Some(new_grant_epoch()?);
                    }
                } else if view == WorkspaceView::InboxAgents {
                    ensure!(
                        grant.views.contains(&WorkspaceView::Inbox),
                        "Share the project Inbox before enabling its agents"
                    );
                    if grant.inbox_workers.is_none() {
                        grant.inbox_workers = Some(new_grant_epoch()?);
                    }
                } else if view == WorkspaceView::GithubAgents {
                    ensure!(
                        grant.views.contains(&WorkspaceView::Inbox),
                        "Share the project Inbox before enabling GitHub checks"
                    );
                    if grant.github_workers.is_none() {
                        grant.github_workers = Some(new_grant_epoch()?);
                    }
                } else if view == WorkspaceView::CalendarAgents {
                    ensure!(
                        grant.views.contains(&WorkspaceView::Calendar),
                        "Share the project calendar before enabling its agents"
                    );
                    if grant.calendar_workers.is_none() {
                        grant.calendar_workers = Some(new_grant_epoch()?);
                    }
                } else if view == WorkspaceView::BriefRequests {
                    ensure!(
                        grant.views.contains(&WorkspaceView::Calendar),
                        "Share the project calendar before enabling brief requests"
                    );
                    grant.views.insert(view);
                } else if view == WorkspaceView::CalendarChanges {
                    ensure!(
                        grant.views.contains(&WorkspaceView::Calendar),
                        "Share the project calendar first"
                    );
                    if grant.calendar_epoch.is_none() {
                        grant.calendar_epoch = Some(new_grant_epoch()?);
                    }
                } else if view == WorkspaceView::InboxChat {
                    ensure!(
                        grant.views.contains(&WorkspaceView::Inbox),
                        "Share project Inbox first"
                    );
                    if grant.inbox_epoch.is_none() {
                        grant.inbox_epoch = Some(new_grant_epoch()?);
                    }
                } else if view == WorkspaceView::ScheduleCreation {
                    ensure!(
                        grant.can_read_tasks(pass.role) && grant.schedule_epoch.is_some(),
                        "Share Tasks and schedule control first"
                    );
                    if grant.schedule_creation.is_none() {
                        grant.schedule_creation = Some(new_grant_epoch()?);
                    }
                } else if view == WorkspaceView::ScheduleControl {
                    ensure!(grant.can_read_tasks(pass.role), "Share project Tasks first");
                    if grant.schedule_epoch.is_none() {
                        grant.schedule_epoch = Some(new_grant_epoch()?);
                    }
                } else if view == WorkspaceView::TaskChanges {
                    ensure!(grant.can_read_tasks(pass.role), "Share project Tasks first");
                    if grant.task_epoch.is_none() {
                        grant.task_epoch = Some(new_grant_epoch()?);
                    }
                } else if is_computer_tasks(pass.role, view) {
                    grant.computer_tasks = true;
                } else {
                    grant.views.insert(view);
                }
            } else if let Some(grant) = next.get_mut(id) {
                grant.views.remove(&view);
                if view == WorkspaceView::Calendar {
                    grant.views.remove(&WorkspaceView::BriefRequests);
                }
                if matches!(
                    view,
                    WorkspaceView::AgentSetup
                        | WorkspaceView::Calendar
                        | WorkspaceView::BriefRequests
                ) {
                    grant.preparation_epoch = None;
                }
                if matches!(
                    view,
                    WorkspaceView::AgentSetup | WorkspaceView::Tasks | WorkspaceView::TaskCreation
                ) {
                    grant.creation_epoch = None;
                }
                if matches!(
                    view,
                    WorkspaceView::AgentSetup | WorkspaceView::GroupChanges
                ) {
                    grant.group_epoch = None;
                }
                if matches!(view, WorkspaceView::Inbox | WorkspaceView::InboxAgents) {
                    grant.inbox_workers = None;
                }
                if matches!(view, WorkspaceView::Inbox | WorkspaceView::GithubAgents) {
                    grant.github_workers = None;
                }
                if matches!(
                    view,
                    WorkspaceView::Calendar | WorkspaceView::CalendarAgents
                ) {
                    grant.calendar_workers = None;
                }
                if matches!(
                    view,
                    WorkspaceView::Calendar | WorkspaceView::CalendarChanges
                ) {
                    grant.calendar_epoch = None;
                }
                if matches!(view, WorkspaceView::Inbox | WorkspaceView::InboxChat) {
                    grant.inbox_epoch = None;
                }
                if matches!(
                    view,
                    WorkspaceView::Tasks
                        | WorkspaceView::ScheduleControl
                        | WorkspaceView::ScheduleCreation
                ) {
                    grant.schedule_creation = None;
                }
                if matches!(view, WorkspaceView::Tasks | WorkspaceView::ScheduleControl) {
                    grant.schedule_epoch = None;
                }
                if matches!(view, WorkspaceView::Tasks | WorkspaceView::TaskChanges) {
                    grant.task_epoch = None;
                }
                if view == WorkspaceView::Tasks {
                    grant.computer_tasks = false;
                }
                if grant.views.is_empty() && !grant.computer_tasks {
                    next.remove(id);
                }
            }
        }
        if changes.iter().any(|(view, enabled)| {
            !enabled && matches!(view, WorkspaceView::AgentSetup | WorkspaceView::Tasks)
        }) {
            self.revoke_checks(id)?;
        }
        self.server_review = None;
        vault::open(&self.root)?.save(Record::ProjectTaskGrants, &serde_json::to_string(&next)?)?;
        self.project = Some(next);
        Ok(())
    }

    fn save_geni(&mut self, grants: BTreeMap<String, GeniGrant>) -> Result<()> {
        vault::open(&self.root)?.save(Record::GeniGrants, &serde_json::to_string(&grants)?)?;
        self.geni = Some(grants);
        // Even a grant followed by revocation must expire an earlier
        // review of the same phone when it had no permission yet.
        #[cfg(feature = "geni-api")]
        {
            self.assistant_review = None;
        }
        Ok(())
    }

    fn geni_grants(&mut self) -> Result<&BTreeMap<String, GeniGrant>> {
        if self.geni.is_none() {
            self.geni = Some(read(&vault::open(&self.root)?, Record::GeniGrants)?);
        }
        Ok(self.geni.as_ref().expect("Geni grants loaded"))
    }

    pub fn geni_epoch(
        &mut self,
        roster: &Roster,
        host: &Pass,
        phone: &Pass,
        folder: &Path,
    ) -> Result<Option<String>> {
        Ok(self
            .geni_grants()?
            .get(&phone.keys.device)
            .filter(|grant| grant.matches(roster, host, phone, folder))
            .map(|grant| grant.epoch.clone()))
    }

    pub(super) fn history_allowed(&mut self, device: &str, epoch: &str) -> Result<bool> {
        Ok(self
            .geni_grants()?
            .get(device)
            .is_some_and(|grant| grant.epoch == epoch && grant.history))
    }

    pub(super) fn set_history(
        &mut self,
        roster: &Roster,
        host: &Pass,
        phone: &Pass,
        folder: &Path,
        enabled: bool,
    ) -> Result<()> {
        let mut grants = self.geni_grants()?.clone();
        let grant = grants
            .get_mut(&phone.keys.device)
            .filter(|grant| grant.matches(roster, host, phone, folder))
            .context("Allow Ask Geni on this phone first.")?;
        if grant.history != enabled {
            // A read, clear or delayed response from the previous permission
            // must fail even when access is later granted again.
            grant.epoch = new_grant_epoch()?;
            grant.history = enabled;
            self.save_geni(grants)?;
        }
        Ok(())
    }

    pub fn set_geni(
        &mut self,
        roster: &Roster,
        host: &Pass,
        device: &str,
        folder: &Path,
        enabled: bool,
        at: u64,
    ) -> Result<()> {
        ensure!(
            host.role.can_host(),
            "Share Ask Geni from a computer or VPS."
        );
        let mut grants = self.geni_grants()?.clone();
        if enabled {
            let phone = roster
                .trusted(device, at)
                .filter(|pass| pass.role == DeviceKind::Phone)
                .context("This phone is no longer paired")?;
            if grants
                .get(device)
                .is_some_and(|grant| grant.matches(roster, host, phone, folder))
            {
                return Ok(());
            }
            grants.retain(|device, grant| {
                roster
                    .trusted(device, at)
                    .is_some_and(|phone| grant.matches(roster, host, phone, &grant.folder))
            });
            let mut random = [0; 16];
            getrandom::fill(&mut random)
                .map_err(|_| anyhow::anyhow!("Could not save Ask Geni access"))?;
            grants.insert(
                device.into(),
                GeniGrant {
                    server: host.role == DeviceKind::Server,
                    owner: roster.owner().device.clone(),
                    host: host.keys.device.clone(),
                    host_membership: host.membership(),
                    phone_membership: phone.membership(),
                    folder: folder.to_owned(),
                    everything: projects::all_for(roster, phone),
                    epoch: format!("{:032x}", u128::from_le_bytes(random)),
                    history: false,
                    checks: None,
                },
            );
        } else if grants.remove(device).is_none() {
            return Ok(());
        }
        self.save_geni(grants)?;
        Ok(())
    }

    fn scope_for(&self, roster: &Roster, pass: &Pass) -> Option<Scope> {
        match projects::selected(roster, pass) {
            Some(choice) => Scope::from_choice(choice),
            None => self.scope.clone(),
        }
    }

    /// Clear every permission tied to a changed scope, even if the user
    /// later switches back to exactly the same path.
    pub(super) fn clear_sharing(
        &mut self,
        roster: &Roster,
        device: Option<&str>,
        at: u64,
    ) -> Result<()> {
        ensure!(!self.replacing, "Finish device replacement first.");
        let vault = vault::open(&self.root)?;
        if let Some(id) = device {
            let mut chat = self.grants()?.clone();
            chat.remove(id);
            if let Some(pass) = roster.trusted(id, at).filter(|p| p.paired_by.is_some()) {
                chat.insert(id.into(), inherited::turned_off(roster, pass, None));
            }
            let mut project = self.project_grants()?.clone();
            project.remove(id);
            let mut geni = self.geni_grants()?.clone();
            geni.remove(id);
            vault.save(Record::ChatGrants, &serde_json::to_string(&chat)?)?;
            self.grants = Some(chat);
            vault.save(Record::ProjectTaskGrants, &serde_json::to_string(&project)?)?;
            self.project = Some(project);
            self.save_geni(geni)?;
        } else {
            for record in [
                Record::ChatGrants,
                Record::ProjectTaskGrants,
                Record::GeniGrants,
            ] {
                vault.save(record, "{}")?;
            }
            *self = Access::new(&self.root);
        }
        Ok(())
    }

    fn current(&mut self, roster: &Roster, pass: &Pass) -> Result<Option<&Grant>> {
        let scope = self.scope_for(roster, pass);
        Ok(self.grants()?.get(&pass.keys.device).filter(|grant| {
            matches!(pass.role, DeviceKind::Phone | DeviceKind::Computer)
                && grant.scope == scope
                && grant.owner == roster.owner().device
                && grant.membership == pass.membership()
        }))
    }

    pub fn set(
        &mut self,
        roster: &Roster,
        peer: &str,
        enabled: bool,
        permission: Permission,
        at: u64,
    ) -> Result<()> {
        ensure!(!self.replacing, "Finish device replacement first.");
        if !enabled && matches!(permission, Permission::Chat) {
            self.revoke_checks(peer)?;
        }
        let scope = roster
            .trusted(peer, at)
            .and_then(|pass| self.scope_for(roster, pass));
        let existing = self.grants()?.clone();
        let mut next: BTreeMap<String, Grant> = existing
            .iter()
            .filter_map(|(device, old)| {
                let pass = roster.trusted(device, at)?;
                (old.owner == roster.owner().device
                    && old.membership == pass.membership()
                    && old.scope == self.scope_for(roster, pass)
                    || inherited::is_off(old, roster, pass))
                .then(|| (device.clone(), old.clone()))
            })
            .collect();
        let member = roster.trusted(peer, at);
        // Changing one right of a device gives it a grant of its own.
        if let Some(pass) = member
            && enabled
        {
            match self.chat(roster, pass)? {
                Some(shared) => {
                    next.insert(peer.to_owned(), shared);
                }
                None if matches!(permission, Permission::Chat) => {
                    next.remove(peer);
                }
                None => {}
            }
        }
        let phone = member.is_some_and(|pass| pass.role == DeviceKind::Phone);
        if phone
            && !enabled
            && matches!(permission, Permission::Chat | Permission::Terminal)
            && let Some(folder) = self
                .project_grants()?
                .get(peer)
                .filter(|grant| grant.creation_epoch.is_some())
                .map(|grant| grant.folder.clone())
        {
            self.set_project(roster, peer, folder, WorkspaceView::TaskCreation, false, at)?;
        }
        match permission {
            Permission::Terminal => {
                let grant = next
                    .get_mut(peer)
                    .filter(|_| {
                        member.is_some_and(|pass| {
                            matches!(pass.role, DeviceKind::Phone | DeviceKind::Computer)
                        })
                    })
                    .context("Allow Chat for this device first")?;
                if grant.terminal != enabled {
                    grant.control_epoch = Some(new_grant_epoch()?);
                    grant.terminal = enabled;
                }
                if !enabled {
                    grant.yolo = false;
                }
            }
            Permission::Yolo => {
                let grant = next
                    .get_mut(peer)
                    .filter(|grant| phone && grant.terminal)
                    .context("Allow Terminal for this phone first")?;
                grant.yolo = enabled;
            }
            Permission::Chat if enabled => {
                let pass = member
                    .filter(|pass| matches!(pass.role, DeviceKind::Phone | DeviceKind::Computer))
                    .context("This phone or computer is no longer paired")?;
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    next.entry(peer.to_owned())
                {
                    let mut grant = binding(roster, pass, scope);
                    grant.chat_epoch = Some(new_grant_epoch()?);
                    slot.insert(grant);
                }
            }
            Permission::Chat => {
                next.remove(peer);
                if let Some(pass) = member.filter(|pass| pass.paired_by.is_some()) {
                    next.insert(peer.to_owned(), inherited::turned_off(roster, pass, scope));
                }
            }
        }
        vault::open(&self.root)?.save(Record::ChatGrants, &serde_json::to_string(&next)?)?;
        self.grants = Some(next);
        Ok(())
    }

    pub fn reserve_reply(&mut self, pass: &Pass, id: &str, created: u64, at: u64) -> Result<bool> {
        ensure!(
            id.len() == 24
                && id
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "Invalid message ID"
        );
        ensure!(
            at.saturating_sub(created) <= MAX_REPLY_AGE && created <= at.saturating_add(10_000),
            "This message expired"
        );
        let vault = vault::open(&self.root)?;
        if self.replies.is_none() {
            self.replies = Some(read(&vault, Record::ReplyReceipts)?);
        }
        let replies = self.replies.as_mut().expect("receipts loaded");
        let key = format!("{}:{id}", pass.keys.device);
        if replies.contains_key(&key) {
            return Ok(false);
        }
        replies.retain(|_, expires| *expires >= at);
        ensure!(
            replies.len() < 2000,
            "This device has too many recent messages"
        );
        // Persist the reservation before dispatch. A lost response or restart
        // leaves an uncertain receipt and can never enqueue the text again.
        replies.insert(key.clone(), created.saturating_add(MAX_REPLY_AGE));
        let saved = save_replies(&vault, replies);
        if let Err(error) = saved {
            replies.remove(&key);
            return Err(error);
        }
        Ok(true)
    }

    /// The agent never got this message, so the same one may come again.
    pub fn release_reply(&mut self, pass: &Pass, id: &str) -> Result<()> {
        let Some(replies) = &mut self.replies else {
            return Ok(());
        };
        replies.remove(&format!("{}:{id}", pass.keys.device));
        save_replies(&vault::open(&self.root)?, replies)
    }
}

fn save_replies(vault: &Vault, replies: &impl serde::Serialize) -> Result<()> {
    vault.save(Record::ReplyReceipts, &serde_json::to_string(replies)?)
}

fn new_grant_epoch() -> Result<String> {
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|_| anyhow::anyhow!("Could not save project access"))?;
    Ok(format!("{:032x}", u128::from_le_bytes(random)))
}

fn eligible_project_view(role: DeviceKind, view: WorkspaceView) -> bool {
    (role == DeviceKind::Phone && view != WorkspaceView::GroupChanges)
        || (role == DeviceKind::Computer
            && matches!(
                view,
                WorkspaceView::AgentSetup
                    | WorkspaceView::GroupChanges
                    | WorkspaceView::TaskCreation
                    | WorkspaceView::TaskChanges
                    | WorkspaceView::AgentUsage
                    | WorkspaceView::Inbox
                    | WorkspaceView::InboxChat
                    | WorkspaceView::InboxAgents
                    | WorkspaceView::GithubAgents
                    | WorkspaceView::CalendarAgents
                    | WorkspaceView::ScheduleControl
                    | WorkspaceView::ScheduleCreation
                    | WorkspaceView::Calendar
            ))
        || is_computer_tasks(role, view)
}

fn is_computer_tasks(role: DeviceKind, view: WorkspaceView) -> bool {
    role == DeviceKind::Computer && view == WorkspaceView::Tasks
}

fn binding(roster: &Roster, pass: &Pass, scope: Option<Scope>) -> Grant {
    Grant {
        owner: roster.owner().device.clone(),
        membership: pass.membership(),
        scope,
        terminal: false,
        yolo: false,
        chat_epoch: None,
        control_epoch: None,
    }
}

fn read<T: serde::de::DeserializeOwned + Default>(vault: &Vault, record: Record) -> Result<T> {
    vault.read(record)?.map_or_else(
        || Ok(T::default()),
        |data| serde_json::from_str(&data).context("Could not verify saved device access"),
    )
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;
    use crate::reach_setup::broker::tests::sharing_everything;
    use togle_native_reach::BookData;

    #[test]
    fn replacing_this_computer_retires_chat_to_the_same_manager() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path();
        let vault = Vault::new(folder)?;
        let at = 1_797_811_200_000;
        let draft = togle_native_reach::GroupDraft::new("dev-scope", "account", "Manager")?;
        let (_, book) = draft.preview(at)?;
        let device = book.roster.owner().device.clone();
        let pass = book.roster.trusted(&device, at).context("manager")?;
        let mut access = Access::new(folder);
        for right in [Permission::Chat, Permission::Terminal] {
            access.set(&book.roster, &device, true, right, at)?;
        }
        assert!(access.allowed(&book.roster, pass)? && access.terminal(&book.roster, pass)?);
        // Aborted verification or normal reconnect keeps the original grant.
        access.replacing(true);
        assert!(!access.allowed(&book.roster, pass)?);
        assert!(
            access
                .set(&book.roster, &device, true, Permission::Chat, at)
                .is_err()
        );
        access.replacing(false);
        assert!(access.allowed(&book.roster, pass)? && access.terminal(&book.roster, pass)?);
        access.replacing(true);
        Access::retire_chat(&vault)?;
        access.replacing(false);
        for mut copy in [access, Access::new(folder)] {
            assert!(
                !copy.allowed(&book.roster, pass)?
                    && !copy.terminal(&book.roster, pass)?
                    && !copy.yolo(&book.roster, pass)?
            );
        }
        Ok(())
    }

    #[test]
    fn a_phone_that_is_paired_again_starts_without_any_access() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path();
        let vault = Vault::new(folder)?;
        let result = (|| -> Result<()> {
            let at = 1_797_811_200_000;
            let draft = togle_native_reach::GroupDraft::new("dev-scope", "account", "Desk")?;
            let (manager, mut book) = draft.preview(at)?;
            let phone = togle_native_reach::Candidate {
                keys: togle_native_reach::Identity::generate()?.public_keys(),
                kind: DeviceKind::Phone,
                name: "Phone".into(),
                presence: None,
            };
            let device = phone.keys.device.clone();
            book.roster.add_approved(&manager, phone.clone(), at)?;
            let mut access = Access::new(folder);
            access.set(&book.roster, &device, true, Permission::Chat, at)?;
            access.set(&book.roster, &device, true, Permission::Terminal, at)?;
            let pass = book.roster.trusted(&device, at).context("phone")?.clone();
            assert!(
                access
                    .current(&book.roster, &pass)?
                    .is_some_and(|own| own.terminal)
            );
            book.roster.remove(&manager, &device, at + 1)?;
            assert!(book.roster.trusted(&device, at + 2).is_none());
            assert!(!access.writes(&book.roster, &device, None, at + 2)?);
            book.roster.add_approved(&manager, phone.clone(), at + 3)?;
            let again = book
                .roster
                .trusted(&device, at + 3)
                .context("phone")?
                .clone();
            assert!(access.current(&book.roster, &again)?.is_none());
            // Its new right is no right for what it wrote before.
            for right in [Permission::Chat, Permission::Terminal] {
                access.set(&book.roster, &device, true, right, at + 3)?;
            }
            let (before, now) = (pass.membership(), again.membership());
            assert!(!access.writes(&book.roster, &device, Some(before), at + 3)?);
            assert!(access.writes(&book.roster, &device, Some(now), at + 3)?);
            access.set(&book.roster, &device, false, Permission::Terminal, at + 3)?;
            assert!(!access.writes(&book.roster, &device, Some(now), at + 3)?);
            Ok(())
        })();
        result.and(vault.remove_test_key())
    }

    /// DEV-09: control of the shared work was given for one folder. A grant
    /// from before Togle noted the folder counts for the one that is shared.
    #[test]
    fn another_shared_folder_ends_the_control_given_for_the_old_one() -> Result<()> {
        let root = tempfile::tempdir()?;
        let vault = Vault::new(root.path())?;
        let result = (|| -> Result<()> {
            let at = 1_797_811_200_000;
            let draft = togle_native_reach::GroupDraft::new("dev-scope", "account", "Desk")?;
            let (manager, mut book) = draft.preview(at)?;
            let phone = togle_native_reach::Candidate {
                keys: togle_native_reach::Identity::generate()?.public_keys(),
                kind: DeviceKind::Phone,
                name: "Phone".into(),
                presence: None,
            };
            let device = phone.keys.device.clone();
            book.roster.add_approved(&manager, phone, at)?;
            let pass = book.roster.trusted(&device, at).context("phone")?.clone();
            let book = &book.roster;
            let shares = |folder: &str, everything| {
                let mut access = Access::new(root.path());
                access.scope = Some(Scope {
                    folder: folder.into(),
                    everything,
                });
                access
            };
            let mut older = Access::new(root.path());
            older.scope = None;
            older.set(book, &device, true, Permission::Chat, at)?;
            older.set(book, &device, true, Permission::Terminal, at)?;
            assert!(shares("/one", false).terminal(book, &pass)?);
            for mut other in [shares("/two", false), shares("/one", true)] {
                assert!(!other.allowed(book, &pass)?);
                assert!(!other.terminal(book, &pass)?);
            }
            let mut two = shares("/two", false);
            // Terminal alone does not bring the old yes back.
            let alone = two.set(book, &device, true, Permission::Terminal, at);
            assert!(alone.is_err());
            two.set(book, &device, true, Permission::Chat, at)?;
            assert!(two.allowed(book, &pass)? && !two.terminal(book, &pass)?);
            assert!(!shares("/one", false).allowed(book, &pass)?);
            Ok(())
        })();
        result.and(vault.remove_test_key())
    }

    /// Usage and what is left of an allowance reach a phone only while this
    /// computer shares them. Reading sessions does not include them.
    #[test]
    fn a_phone_sees_usage_only_while_it_is_shared() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path();
        let vault = Vault::new(folder)?;
        let result = (|| -> Result<()> {
            let at = 1_797_811_200_000;
            let draft = togle_native_reach::GroupDraft::new("dev-scope", "account", "Desk")?;
            let (manager, mut book) = draft.preview(at)?;
            let phone = togle_native_reach::Candidate {
                keys: togle_native_reach::Identity::generate()?.public_keys(),
                kind: DeviceKind::Phone,
                name: "Phone".into(),
                presence: None,
            };
            let device = phone.keys.device.clone();
            book.roster.add_approved(&manager, phone, at)?;
            let pass = book.roster.trusted(&device, at).context("phone")?.clone();
            let mut access = Access::new(folder);
            let usage = WorkspaceView::AgentUsage;
            let shared = folder.to_path_buf();
            access.set(&book.roster, &device, true, Permission::Chat, at)?;
            assert!(!access.project(&book.roster, &pass, folder, usage)?);
            access.set_project(&book.roster, &device, shared.clone(), usage, true, at)?;
            assert!(access.project(&book.roster, &pass, folder, usage)?);
            access.set_project(&book.roster, &device, shared, usage, false, at)?;
            assert!(!access.project(&book.roster, &pass, folder, usage)?);
            Ok(())
        })();
        result.and(vault.remove_test_key())
    }

    #[test]
    fn computer_tasks_require_an_explicit_current_project_grant() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path();
        let vault = Vault::new(folder)?;
        let result = (|| -> Result<()> {
            let fixture: serde_json::Value = serde_json::from_str(include_str!(
                "../../../reach/tests/legacy-phone-fixture.json"
            ))?;
            let at = fixture["now"].as_u64().context("Missing fixture time")?;
            let book: BookData = serde_json::from_value(fixture["membership"]["book"].clone())?;
            let keys = book
                .members
                .iter()
                .find(|pass| Some(&pass.keys.device) == book.owner.as_ref())
                .context("Missing fixture owner")?
                .keys
                .clone();
            let roster = Roster::open(keys, book, at)?;
            let computer = roster
                .devices(at)
                .find(|pass| pass.role == DeviceKind::Computer)
                .context("Missing fixture computer")?;
            let id = computer.keys.device.as_str();
            let legacy = serde_json::json!({(id): {
                "owner": roster.owner().device, "membership": computer.membership(), "folder": folder,
            }});
            vault.save(Record::ProjectTaskGrants, &legacy.to_string())?;
            let mut access = Access::new(folder);
            assert!(!access.project(&roster, computer, folder, WorkspaceView::Tasks)?);
            assert!(eligible_project_view(
                DeviceKind::Computer,
                WorkspaceView::ScheduleControl
            ));
            for mode in [
                WorkspaceView::ScheduleCreation,
                WorkspaceView::ScheduleControl,
            ] {
                assert!(!eligible_project_view(DeviceKind::Server, mode));
                assert!(!access.project(&roster, computer, folder, mode)?);
            }
            assert!(
                access
                    .set_project(
                        &roster,
                        id,
                        folder.into(),
                        WorkspaceView::ScheduleControl,
                        true,
                        at
                    )
                    .is_err()
            );
            let create = WorkspaceView::TaskCreation;
            assert!(eligible_project_view(DeviceKind::Phone, create));
            assert!(!eligible_project_view(
                DeviceKind::Phone,
                WorkspaceView::GroupChanges
            ));
            assert!(!access.project(&roster, computer, folder, create)?);
            assert!(
                access
                    .set_project(&roster, id, folder.into(), create, true, at)
                    .is_err()
            );
            let groups = WorkspaceView::GroupChanges;
            assert!(
                access
                    .set_project(&roster, id, folder.into(), groups, true, at)
                    .is_err()
            );
            access.set_project(
                &roster,
                id,
                folder.into(),
                WorkspaceView::AgentSetup,
                true,
                at,
            )?;
            assert!(!access.project(&roster, computer, folder, WorkspaceView::Tasks)?);

            access.set_project(&roster, id, folder.into(), WorkspaceView::Tasks, true, at)?;
            let mut reopened = Access::new(folder);
            assert!(reopened.project(&roster, computer, folder, WorkspaceView::Tasks)?);
            let control = WorkspaceView::ScheduleControl;
            let creation = WorkspaceView::ScheduleCreation;
            assert!(!reopened.project(&roster, computer, folder, control)?);
            assert!(
                reopened
                    .set_project(&roster, id, folder.into(), creation, true, at)
                    .is_err()
            );
            reopened.set_project(&roster, id, folder.into(), control, true, at)?;
            assert!(!reopened.project(&roster, computer, folder, creation)?);
            reopened.set_project(&roster, id, folder.into(), creation, true, at)?;
            assert!(
                reopened
                    .creation_grant(&roster, computer, folder)?
                    .is_some()
            );
            reopened.set_project(&roster, id, folder.into(), control, false, at)?;
            assert!(
                reopened
                    .creation_grant(&roster, computer, folder)?
                    .is_none()
            );
            assert!(!reopened.project(&roster, computer, folder, create)?);
            reopened.set_project(&roster, id, folder.into(), create, true, at)?;
            assert!(reopened.project(&roster, computer, folder, create)?);
            assert!(
                reopened
                    .task_access(&roster, computer, folder, false)?
                    .is_none()
            );
            reopened.set(&roster, id, true, Permission::Chat, at)?;
            assert!(
                reopened
                    .task_access(&roster, computer, folder, false)?
                    .is_none()
            );
            reopened.set(&roster, id, true, Permission::Terminal, at)?;
            let original = reopened
                .task_access(&roster, computer, folder, false)?
                .unwrap();
            assert!(
                reopened
                    .task_access(&roster, computer, folder, true)?
                    .is_none()
            );
            let mut reopened = Access::new(folder);
            assert!(
                reopened
                    .task_access(&roster, computer, folder, false)?
                    .as_ref()
                    == Some(&original)
            );
            reopened.set(&roster, id, false, Permission::Terminal, at)?;
            reopened.set(&roster, id, true, Permission::Terminal, at)?;
            assert!(
                reopened
                    .task_access(&roster, computer, folder, false)?
                    .is_some_and(|next| next != original)
            );
            reopened.set(&roster, id, false, Permission::Terminal, at)?;
            assert!(!reopened.project(&roster, computer, folder, WorkspaceView::Inbox)?);
            assert!(!reopened.project(&roster, computer, folder, WorkspaceView::Calendar)?);
            for view in [
                WorkspaceView::Inbox,
                WorkspaceView::InboxChat,
                WorkspaceView::InboxAgents,
                WorkspaceView::GithubAgents,
                WorkspaceView::CalendarAgents,
                WorkspaceView::Calendar,
            ] {
                assert!(!eligible_project_view(DeviceKind::Server, view));
            }
            assert!(
                reopened
                    .set_project(
                        &roster,
                        id,
                        folder.into(),
                        WorkspaceView::InboxChat,
                        true,
                        at
                    )
                    .is_err()
            );
            reopened.set_project(&roster, id, folder.into(), WorkspaceView::Inbox, true, at)?;
            assert!(reopened.inbox_epoch(&roster, computer, folder)?.is_none());
            reopened.set_project(
                &roster,
                id,
                folder.into(),
                WorkspaceView::InboxChat,
                true,
                at,
            )?;
            reopened.set_project(
                &roster,
                id,
                folder.into(),
                WorkspaceView::Calendar,
                true,
                at,
            )?;
            let mut reopened = Access::new(folder);
            let first_inbox = reopened.inbox_epoch(&roster, computer, folder)?.unwrap();
            let first_preparation = reopened
                .preparation_epoch(&roster, computer, folder)?
                .unwrap();
            let mut reopened = Access::new(folder);
            assert_eq!(
                reopened
                    .preparation_epoch(&roster, computer, folder)?
                    .as_ref(),
                Some(&first_preparation)
            );
            reopened.set_project(
                &roster,
                id,
                folder.into(),
                WorkspaceView::Calendar,
                false,
                at,
            )?;
            assert!(
                reopened
                    .preparation_epoch(&roster, computer, folder)?
                    .is_none()
            );
            reopened.set_project(
                &roster,
                id,
                folder.into(),
                WorkspaceView::Calendar,
                true,
                at,
            )?;
            assert_ne!(
                reopened
                    .preparation_epoch(&roster, computer, folder)?
                    .unwrap(),
                first_preparation
            );
            assert!(!reopened.project(
                &roster,
                computer,
                &folder.join("other"),
                WorkspaceView::Calendar
            )?);
            reopened.set_project(&roster, id, folder.into(), WorkspaceView::Inbox, false, at)?;
            assert!(reopened.inbox_epoch(&roster, computer, folder)?.is_none());
            assert!(reopened.project(&roster, computer, folder, WorkspaceView::Calendar)?);
            reopened.set_project(&roster, id, folder.into(), WorkspaceView::Inbox, true, at)?;
            assert!(reopened.inbox_epoch(&roster, computer, folder)?.is_none());
            reopened.set_project(
                &roster,
                id,
                folder.into(),
                WorkspaceView::InboxChat,
                true,
                at,
            )?;
            assert_ne!(
                first_inbox,
                reopened.inbox_epoch(&roster, computer, folder)?.unwrap()
            );
            for view in [WorkspaceView::Inbox, WorkspaceView::Calendar] {
                reopened.set_project(&roster, id, folder.into(), view, false, at)?;
            }
            assert!(!reopened.project(
                &roster,
                computer,
                &folder.join("another"),
                WorkspaceView::Tasks
            )?);
            let mut rejoined = computer.clone();
            rejoined.joined_at = Some(computer.membership() + 1);
            assert!(!reopened.project(&roster, &rejoined, folder, WorkspaceView::Tasks)?);
            reopened.set_project(&roster, id, folder.into(), WorkspaceView::Tasks, false, at)?;
            let mut reopened = Access::new(folder);
            assert!(!reopened.project(&roster, computer, folder, WorkspaceView::Tasks)?);
            assert!(!reopened.project(&roster, computer, folder, create)?);
            assert!(reopened.project(&roster, computer, folder, WorkspaceView::AgentSetup)?);
            reopened.set(&roster, id, true, Permission::Chat, at)?;
            assert!(reopened.group_grants(&roster, computer, folder)?.is_none());
            reopened.set_project(&roster, id, folder.into(), groups, true, at)?;
            let mut reopened = Access::new(folder);
            let first = reopened
                .group_grants(&roster, computer, folder)?
                .unwrap()
                .groups;
            assert!(reopened.group_grants(&roster, &rejoined, folder)?.is_none());
            assert!(
                reopened
                    .group_grants(&roster, computer, &folder.join("private"))?
                    .is_none()
            );
            reopened.set_project(
                &roster,
                id,
                folder.into(),
                WorkspaceView::AgentSetup,
                false,
                at,
            )?;
            reopened.set_project(
                &roster,
                id,
                folder.into(),
                WorkspaceView::AgentSetup,
                true,
                at,
            )?;
            assert!(reopened.group_grants(&roster, computer, folder)?.is_none());
            reopened.set_project(&roster, id, folder.into(), groups, true, at)?;
            assert_ne!(
                reopened
                    .group_grants(&roster, computer, folder)?
                    .unwrap()
                    .groups,
                first
            );
            Ok(())
        })();
        result.and(vault.remove_test_key())
    }

    #[test]
    fn a_message_counts_once_a_day_for_each_device_unless_it_is_given_back() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path();
        let vault = Vault::new(folder)?;
        let result = (|| -> Result<()> {
            let fixture: serde_json::Value = serde_json::from_str(include_str!(
                "../../../reach/tests/legacy-phone-fixture.json"
            ))?;
            let at = fixture["now"].as_u64().context("Missing fixture time")?;
            let book: BookData = serde_json::from_value(fixture["membership"]["book"].clone())?;
            let member = |role| {
                let mut members = book.members.iter();
                members.find(|pass| pass.role == role).context("Missing")
            };
            let (computer, phone) = (member(DeviceKind::Computer)?, member(DeviceKind::Phone)?);
            let id = "0123456789abcdef01234567";
            let mut access = Access::new(folder);
            for wrong in [
                "",
                &id[1..],
                "0123456789ABCDEF01234567",
                "../3456789abcdef01234567",
            ] {
                assert!(access.reserve_reply(phone, wrong, at, at).is_err());
            }
            let late = access.reserve_reply(phone, id, at, at + MAX_REPLY_AGE + 1);
            assert_eq!(late.unwrap_err().to_string(), "This message expired");
            // A phone's clock can be a little ahead.
            assert!(access.reserve_reply(phone, id, at + 10_001, at).is_err());
            assert!(access.reserve_reply(phone, id, at + 10_000, at)?);
            assert!(!access.reserve_reply(phone, id, at, at)?);
            // It still counts after the host started again.
            let mut access = Access::new(folder);
            assert!(!access.reserve_reply(phone, id, at, at)?);
            assert!(access.reserve_reply(computer, id, at, at)?);
            access.release_reply(phone, id)?;
            let mut access = Access::new(folder);
            assert!(!access.reserve_reply(computer, id, at, at)?);
            assert!(access.reserve_reply(phone, id, at, at)?);
            let device = &phone.keys.device;
            let many: BTreeMap<_, _> = (0..2000)
                .map(|index| (format!("{device}:{index:024x}"), at))
                .collect();
            vault.save(Record::ReplyReceipts, &serde_json::to_string(&many)?)?;
            let mut access = Access::new(folder);
            assert!(access.reserve_reply(phone, id, at, at).is_err());
            // A day later the old ones are gone.
            assert!(access.reserve_reply(phone, id, at + 1, at + 1)?);
            let left = vault
                .read(Record::ReplyReceipts)?
                .context("Nothing saved")?;
            let left: BTreeMap<String, u64> = serde_json::from_str(&left)?;
            assert_eq!(
                left,
                BTreeMap::from([(format!("{device}:{id}"), at + 1 + MAX_REPLY_AGE)])
            );
            Ok(())
        })();
        result.and(vault.remove_test_key())
    }

    #[test]
    fn phone_task_start_always_needs_current_chat_terminal_and_project_access() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path();
        let vault = Vault::new(folder)?;
        let result = (|| -> Result<()> {
            let fixture: serde_json::Value = serde_json::from_str(include_str!(
                "../../../reach/tests/legacy-phone-fixture.json"
            ))?;
            let at = fixture["now"].as_u64().unwrap();
            let book: BookData = serde_json::from_value(fixture["membership"]["book"].clone())?;
            let manager = book
                .members
                .iter()
                .find(|pass| Some(&pass.keys.device) == book.owner.as_ref())
                .unwrap()
                .keys
                .clone();
            let roster = Roster::open(manager, book, at)?;
            let phone = roster
                .devices(at)
                .find(|pass| pass.role == DeviceKind::Phone)
                .unwrap();
            let mut access = Access::new(folder);
            let grant = |access: &mut Access, view, enabled| {
                access.set_project(
                    &roster,
                    &phone.keys.device,
                    folder.into(),
                    view,
                    enabled,
                    at,
                )
            };
            let task = WorkspaceView::TaskCreation;
            let device = &phone.keys.device;
            assert!(grant(&mut access, task, true).is_err());
            grant(&mut access, WorkspaceView::Tasks, true)?;
            grant(&mut access, WorkspaceView::AgentSetup, true)?;
            assert!(grant(&mut access, task, true).is_err());
            access.set(&roster, device, true, Permission::Chat, at)?;
            access.set(&roster, device, true, Permission::Terminal, at)?;
            assert!(access.task_access(&roster, phone, folder, false)?.is_none());
            grant(&mut access, task, true)?;
            let first_task = access.task_access(&roster, phone, folder, false)?.unwrap();
            assert!(access.task_access(&roster, phone, folder, true)?.is_none());
            access.set(&roster, device, false, Permission::Terminal, at)?;
            access.set(&roster, device, true, Permission::Terminal, at)?;
            assert!(access.task_access(&roster, phone, folder, false)?.is_none());
            grant(&mut access, task, true)?;
            assert!(first_task != access.task_access(&roster, phone, folder, false)?.unwrap());
            access.set(&roster, device, false, Permission::Chat, at)?;
            access.set(&roster, device, true, Permission::Chat, at)?;
            access.set(&roster, device, true, Permission::Terminal, at)?;
            assert!(access.task_access(&roster, phone, folder, false)?.is_none());
            grant(&mut access, task, true)?;
            assert!(
                access
                    .task_access(&roster, phone, &folder.join("private"), false)?
                    .is_none()
            );
            grant(&mut access, WorkspaceView::AgentSetup, false)?;
            assert!(access.task_access(&roster, phone, folder, false)?.is_none());
            grant(&mut access, WorkspaceView::Tasks, false)?;
            Ok(())
        })();
        result.and(vault.remove_test_key())
    }

    #[test]
    fn a_phone_asks_for_briefs_with_the_calendar_and_a_right_of_its_own() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path();
        let vault = Vault::new(folder)?;
        let result = (|| -> Result<()> {
            let fixture: serde_json::Value = serde_json::from_str(include_str!(
                "../../../reach/tests/legacy-phone-fixture.json"
            ))?;
            let at = fixture["now"].as_u64().unwrap();
            let book: BookData = serde_json::from_value(fixture["membership"]["book"].clone())?;
            let manager = book
                .members
                .iter()
                .find(|pass| Some(&pass.keys.device) == book.owner.as_ref())
                .unwrap()
                .keys
                .clone();
            let roster = Roster::open(manager, book, at)?;
            let phone = roster
                .devices(at)
                .find(|pass| pass.role == DeviceKind::Phone)
                .unwrap();
            let mut access = Access::new(folder);
            let set = |access: &mut Access, view, enabled| {
                let device = &phone.keys.device;
                access.set_project(&roster, device, folder.into(), view, enabled, at)
            };
            let epoch = |access: &mut Access| access.preparation_epoch(&roster, phone, folder);
            let briefs = WorkspaceView::BriefRequests;
            assert!(set(&mut access, briefs, true).is_err());
            set(&mut access, WorkspaceView::Calendar, true)?;
            assert!(epoch(&mut access)?.is_none());
            set(&mut access, briefs, true)?;
            let first = epoch(&mut access)?.unwrap();
            assert!(!access.project(&roster, phone, folder, WorkspaceView::AgentSetup)?);

            // The calendar comes back without the briefs.
            set(&mut access, WorkspaceView::Calendar, false)?;
            set(&mut access, WorkspaceView::Calendar, true)?;
            assert!(epoch(&mut access)?.is_none());
            assert!(!access.project(&roster, phone, folder, briefs)?);
            set(&mut access, briefs, true)?;
            assert_ne!(epoch(&mut access)?.unwrap(), first);

            // The setup of agents includes them.
            set(&mut access, WorkspaceView::AgentSetup, true)?;
            set(&mut access, briefs, false)?;
            assert!(epoch(&mut access)?.is_some());
            set(&mut access, WorkspaceView::AgentSetup, false)?;
            assert!(epoch(&mut access)?.is_none());
            Ok(())
        })();
        result.and(vault.remove_test_key())
    }

    #[test]
    fn controlling_jobs_requires_a_current_phone_and_its_own_tasks_grant() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path();
        let vault = Vault::new(folder)?;
        let result = (|| -> Result<()> {
            let fixture: serde_json::Value = serde_json::from_str(include_str!(
                "../../../reach/tests/legacy-phone-fixture.json"
            ))?;
            let at = fixture["now"].as_u64().unwrap();
            let book: BookData = serde_json::from_value(fixture["membership"]["book"].clone())?;
            let manager = book
                .members
                .iter()
                .find(|pass| Some(&pass.keys.device) == book.owner.as_ref())
                .unwrap()
                .keys
                .clone();
            let roster = Roster::open(manager, book, at)?;
            let phone = roster
                .devices(at)
                .find(|pass| pass.role == DeviceKind::Phone)
                .unwrap();
            let mut access = Access::new(folder);
            let grant = |access: &mut Access, view, enabled| {
                access.set_project(
                    &roster,
                    &phone.keys.device,
                    folder.into(),
                    view,
                    enabled,
                    at,
                )
            };
            use togle_session::Service;
            for (read, setup, service, other) in [
                (
                    WorkspaceView::Inbox,
                    WorkspaceView::InboxAgents,
                    Service::Email,
                    Service::Github,
                ),
                (
                    WorkspaceView::Inbox,
                    WorkspaceView::GithubAgents,
                    Service::Github,
                    Service::Jira,
                ),
                (
                    WorkspaceView::Calendar,
                    WorkspaceView::CalendarAgents,
                    Service::Calendar,
                    Service::Slack,
                ),
            ] {
                assert!(grant(&mut access, setup, true).is_err());
                grant(&mut access, read, true)?;
                assert!(
                    access
                        .worker_epoch(&roster, phone, folder, service)?
                        .is_none()
                );
                grant(&mut access, setup, true)?;
                let first = access
                    .worker_epoch(&roster, phone, folder, service)?
                    .unwrap();
                assert!(
                    access
                        .worker_epoch(&roster, phone, folder, other)?
                        .is_none()
                );
                grant(&mut access, read, false)?;
                grant(&mut access, read, true)?;
                assert!(
                    access
                        .worker_epoch(&roster, phone, folder, service)?
                        .is_none()
                );
                grant(&mut access, setup, true)?;
                assert_ne!(
                    first,
                    access
                        .worker_epoch(&roster, phone, folder, service)?
                        .unwrap()
                );
                grant(&mut access, setup, false)?;
                assert!(
                    access
                        .worker_epoch(&roster, phone, folder, service)?
                        .is_none()
                );
                assert!(access.project(&roster, phone, folder, read)?);
                grant(&mut access, read, false)?;
            }
            let create = WorkspaceView::ScheduleCreation;
            let control = WorkspaceView::ScheduleControl;
            assert!(grant(&mut access, create, true).is_err());
            assert!(grant(&mut access, control, true).is_err());
            grant(&mut access, WorkspaceView::Tasks, true)?;
            grant(&mut access, WorkspaceView::TaskChanges, true)?;
            assert!(access.schedule_epoch(&roster, phone, folder)?.is_none());
            grant(&mut access, control, true)?;
            let mut access = Access::new(folder);
            let first = access.schedule_epoch(&roster, phone, folder)?.unwrap();
            assert!(access.creation_grant(&roster, phone, folder)?.is_none());
            grant(&mut access, create, true)?;
            let mut access = Access::new(folder);
            let initial = access.creation_grant(&roster, phone, folder)?.unwrap();
            assert_ne!(first, initial);
            grant(&mut access, create, false)?;
            assert!(access.creation_grant(&roster, phone, folder)?.is_none());
            assert_eq!(
                access.schedule_epoch(&roster, phone, folder)?,
                Some(first.clone())
            );
            grant(&mut access, create, true)?;
            assert_ne!(
                access.creation_grant(&roster, phone, folder)?.unwrap(),
                initial
            );
            assert!(
                access
                    .schedule_epoch(&roster, phone, &folder.join("other"))?
                    .is_none()
            );
            let mut changed = phone.clone();
            changed.joined_at = Some(phone.membership() + 1);
            assert!(access.schedule_epoch(&roster, &changed, folder)?.is_none());
            assert!(access.creation_grant(&roster, &changed, folder)?.is_none());
            grant(&mut access, control, false)?;
            assert!(access.creation_grant(&roster, phone, folder)?.is_none());
            assert!(access.project(&roster, phone, folder, WorkspaceView::Tasks)?);
            assert!(access.schedule_epoch(&roster, phone, folder)?.is_none());
            grant(&mut access, control, true)?;
            assert_ne!(
                first,
                access.schedule_epoch(&roster, phone, folder)?.unwrap()
            );
            grant(&mut access, WorkspaceView::Tasks, false)?;
            grant(&mut access, WorkspaceView::Tasks, true)?;
            assert!(access.schedule_epoch(&roster, phone, folder)?.is_none());
            Ok(())
        })();
        result.and(vault.remove_test_key())
    }

    #[test]
    fn geni_requires_its_own_persisted_and_current_grant() -> Result<()> {
        let root = tempfile::tempdir()?;
        let vault = Vault::new(root.path())?;
        let result = (|| -> Result<()> {
            let fixture: serde_json::Value = serde_json::from_str(include_str!(
                "../../../reach/tests/legacy-phone-fixture.json"
            ))?;
            let at = fixture["now"].as_u64().context("Missing fixture time")?;
            let book: BookData = serde_json::from_value(fixture["membership"]["book"].clone())?;
            let manager = book
                .members
                .iter()
                .find(|pass| Some(&pass.keys.device) == book.owner.as_ref())
                .context("Missing fixture manager")?
                .keys
                .clone();
            let roster = Roster::open(manager, book, at)?;
            let host = roster
                .trusted(&roster.owner().device, at)
                .context("Missing fixture computer")?;
            let phone = roster
                .devices(at)
                .find(|pass| pass.role == DeviceKind::Phone)
                .context("Missing fixture phone")?;
            let device = &phone.keys.device;
            let folder = root.path();
            let mut access = Access::new(folder);
            access.set(&roster, device, true, Permission::Chat, at)?;
            access.set_project(
                &roster,
                device,
                folder.to_owned(),
                WorkspaceView::Calendar,
                true,
                at,
            )?;
            assert_eq!(access.geni_epoch(&roster, host, phone, folder)?, None);
            assert!(
                access
                    .set_geni(&roster, host, &host.keys.device, folder, true, at)
                    .is_err()
            );
            access.set_geni(&roster, host, device, folder, true, at)?;
            let mut reopened = Access::new(folder);
            let initial = reopened
                .geni_epoch(&roster, host, phone, folder)?
                .context("The grant did not persist")?;
            assert_eq!(
                reopened.geni_epoch(&roster, host, phone, &folder.join("another-project"))?,
                None
            );
            // A yes to this folder is not a yes to every project.
            let calendar = WorkspaceView::Calendar;
            assert!(reopened.project(&roster, phone, folder, calendar)?);
            sharing_everything(|| -> Result<()> {
                assert_eq!(reopened.geni_epoch(&roster, host, phone, folder)?, None);
                assert!(!reopened.project(&roster, phone, folder, calendar)?);
                let mut wide = Access::new(folder);
                let inbox = WorkspaceView::Inbox;
                wide.set_project(&roster, device, folder.into(), inbox, true, at)?;
                assert!(wide.project(&roster, phone, folder, inbox)?);
                assert!(!wide.project(&roster, phone, folder, calendar)?);
                Ok(())
            })?;
            let mut narrow = Access::new(folder);
            assert!(!narrow.project(&roster, phone, folder, WorkspaceView::Inbox)?);
            narrow.set_project(&roster, device, folder.into(), calendar, true, at)?;
            let mut rejoined = phone.clone();
            rejoined.joined_at = Some(phone.membership() + 1);
            assert_eq!(reopened.geni_epoch(&roster, host, &rejoined, folder)?, None);
            // The same keys do not transfer a computer grant to a server.
            let mut server = host.clone();
            server.role = DeviceKind::Server;
            assert_eq!(reopened.geni_epoch(&roster, &server, phone, folder)?, None);
            assert!(
                reopened
                    .set_geni(&roster, phone, device, folder, true, at)
                    .is_err()
            );
            assert!(reopened.allow_checks(&roster, host, phone, folder).is_err());
            for view in [WorkspaceView::AgentSetup, WorkspaceView::Tasks] {
                reopened.set_project(&roster, device, folder.into(), view, true, at)?;
            }
            assert!(
                reopened
                    .set_project(
                        &roster,
                        device,
                        folder.into(),
                        WorkspaceView::GroupChanges,
                        true,
                        at
                    )
                    .is_err()
            );
            assert_eq!(reopened.checks_epoch(&roster, host, phone, folder)?, None);
            reopened.allow_checks(&roster, host, phone, folder)?;
            let mut reopened = Access::new(folder);
            let first = reopened
                .checks_epoch(&roster, host, phone, folder)?
                .unwrap();
            assert_eq!(
                reopened.checks_epoch(&roster, host, &rejoined, folder)?,
                None
            );
            assert_eq!(
                reopened.checks_epoch(&roster, host, phone, &folder.join("second"))?,
                None
            );
            reopened.set(&roster, device, false, Permission::Chat, at)?;
            reopened.set(&roster, device, true, Permission::Chat, at)?;
            assert_eq!(reopened.checks_epoch(&roster, host, phone, folder)?, None);
            reopened.allow_checks(&roster, host, phone, folder)?;
            assert_ne!(
                reopened
                    .checks_epoch(&roster, host, phone, folder)?
                    .unwrap(),
                first
            );
            for view in [WorkspaceView::AgentSetup, WorkspaceView::Tasks] {
                reopened.set_project(&roster, device, folder.into(), view, false, at)?;
                reopened.set_project(&roster, device, folder.into(), view, true, at)?;
                assert_eq!(reopened.checks_epoch(&roster, host, phone, folder)?, None);
                reopened.allow_checks(&roster, host, phone, folder)?;
            }
            reopened.set_geni(&roster, host, device, folder, false, at)?;
            let mut reopened = Access::new(folder);
            assert_eq!(reopened.geni_epoch(&roster, host, phone, folder)?, None);
            assert!(reopened.allowed(&roster, phone)?);
            assert_eq!(reopened.checks_epoch(&roster, host, phone, folder)?, None);
            assert!(reopened.project(&roster, phone, folder, WorkspaceView::Calendar)?);
            reopened.set_geni(&roster, host, device, folder, true, at)?;
            assert!(
                reopened
                    .geni_epoch(&roster, host, phone, folder)?
                    .is_some_and(|epoch| epoch != initial)
            );
            Ok(())
        })();
        let cleanup = vault.remove_test_key();
        result.and(cleanup)
    }
}
