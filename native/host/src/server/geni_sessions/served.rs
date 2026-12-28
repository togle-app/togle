//! Paired devices that ask about Geni sessions here: what they see, and the
//! agents that start for them.
use super::{Asker, Host, Mark, PairedAsker, account_name, folder_name, refused};
use crate::{
    geni::goals::peer::Viewer,
    reach_setup::{Peer, folders, in_scope},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::path::Path;
use togle_session::{
    DeviceGeniRequest, DeviceGeniResult, WorkspaceView,
    team::{Account, CHILD_CLI, Key, MEMBERS, NAME, NAME_CHILD, Request, Response},
};

/// Hires that were taken back before they arrived.
const WITHDRAWN: usize = 64;
const TAKEN_BACK: &str = "This start was taken back.";

/// A paired device names a folder within the shared one.
fn placed(asker: &Asker, request: &mut Request) -> Result<()> {
    let Some(device) = &asker.device else {
        return Ok(());
    };
    let place = |folder: &mut String| -> Result<()> {
        let path = folders::resolve(&device.folder, folder)?;
        *folder = path.to_string_lossy().into_owned();
        Ok(())
    };
    match request {
        Request::Create {
            folder, children, ..
        } => {
            place(folder)?;
            for child in children.iter_mut().filter(|child| child.host.is_none()) {
                place(&mut child.folder)?;
            }
        }
        Request::Save { children, .. } => {
            for child in children.iter_mut().filter(|child| child.host.is_none()) {
                place(&mut child.folder)?;
            }
        }
        Request::Hire { folder, .. } => place(folder)?,
        _ => {}
    }
    Ok(())
}

impl Mark {
    fn of(asker: &Asker, mark: String) -> Result<Self> {
        let named = !mark.is_empty() && mark.len() <= 64;
        ensure!(
            named && mark.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "Invalid request"
        );
        Ok(Self {
            asker: asker.id.clone(),
            mark,
        })
    }
}

impl Host {
    /// Whether a device may know about a session of this computer.
    pub(super) fn sees_session(&mut self, asker: &Asker, id: u64) -> bool {
        let Some(device) = &asker.device else {
            return true;
        };
        let archived = self
            .groups
            .read()
            .map_or(true, |groups| groups.archived.contains(&id));
        !archived
            && self
                .record(id)
                .is_some_and(|(row, _)| row.agent_item() && in_scope(&row, &device.folder))
    }

    /// Whether a device may know about a linked agent. A paired computer sees
    /// its own and those of this computer. A phone sees those of another
    /// computer when that computer shows them to it.
    pub(super) fn sees(&mut self, asker: &Asker, key: &Key) -> bool {
        let Some(device) = &asker.device else {
            return true;
        };
        match key.host.as_deref() {
            None => self.sees_session(asker, key.session),
            Some(host) if !device.phone => host == device.id,
            Some(_) => self.known_paired(key).is_some(),
        }
    }

    /// Takes out of an answer what its device does not see.
    pub(super) fn keep_seen(&mut self, asker: &Asker, response: &mut Response) {
        if asker.device.is_none() {
            return;
        }
        match response {
            Response::Leads { leads, writes, .. } => {
                leads.retain(|lead| self.sees_session(asker, lead.session));
                for lead in leads.iter_mut() {
                    lead.members.retain(|key| self.sees(asker, key));
                }
                *writes = asker.writes();
            }
            Response::Open { view } => {
                let linked = view.members.len();
                view.members
                    .retain(|member| self.sees(asker, &member.agent.key));
                view.hidden = view.members.len() < linked;
                view.lead.members.retain(|key| self.sees(asker, key));
                let over = view.turns.len().saturating_sub(super::DEVICE_TURNS);
                view.turns.drain(..over);
                view.earlier |= over > 0;
            }
            Response::Choices { agents, missing } => {
                agents.retain(|agent| self.sees(asker, &agent.key));
                if asker.phone().is_none() {
                    missing.clear();
                }
            }
            Response::Review { review } => {
                review.agents.retain(|row| self.sees(asker, &row.agent.key));
            }
            _ => {}
        }
    }

    pub(super) fn places(&mut self, asker: &Asker) -> Result<Response> {
        let device = asker
            .device
            .as_ref()
            .context("Use New session on this computer.")?;
        let mut shared = vec![String::new()];
        shared.extend(folders::list(&device.folder, "", 0)?.names);
        shared.truncate(64);
        let setup = self.local_setup()?;
        let profiles = setup.defaults().ordered().into_iter();
        let profiles = profiles
            .filter(|profile| account_name(&profile.name).is_some())
            .take(500)
            .cloned()
            .collect();
        Ok(Response::Places {
            computer: crate::computer::label(),
            folders: shared,
            shared: folder_name(&device.folder),
            profiles,
        })
    }

    /// Starts an agent that a Geni session on another computer will lead.
    pub(super) fn hire(
        &mut self,
        asker: &Asker,
        account: Account,
        folder: String,
        title: String,
        mark: String,
    ) -> Result<Response> {
        let mark = Mark::of(asker, mark)?;
        ensure!(!self.leading.withdrawn.contains(&mark), TAKEN_BACK);
        let title = title.trim();
        ensure!(!title.is_empty(), NAME_CHILD);
        ensure!(
            title.chars().count() <= NAME && !crate::credentials::contains_secret(title),
            "Use a shorter name, and leave credentials out."
        );
        let folder = self
            .prepared(&account, &folder)
            .map_err(|_| anyhow::anyhow!(CHILD_CLI))?;
        let cli = &self.cli;
        self.leading.hired.retain(|id, _| cli.contains_key(id));
        let waiting = self
            .leading
            .hired
            .values()
            .filter(|by| by.asker == asker.id);
        ensure!(
            waiting.count() < 4 * MEMBERS,
            "Too many agents started from this device. Link or end some first."
        );
        let id = self.start_named(&account, folder, title)?;
        self.leading.hired.insert(id, mark);
        let groups = self.groups.read()?.clone();
        let known = self
            .known_here(&groups, id)
            .context("The agent did not start.")?;
        Ok(Response::Hired {
            agent: Box::new(known.agent),
        })
    }

    /// Ends an agent again for the device that started it, while nothing was
    /// asked of it. The hire may still be on its way.
    pub(super) fn release(&mut self, asker: &Asker, mark: String) -> Result<Response> {
        let mark = Mark::of(asker, mark)?;
        let mut hired = self.leading.hired.iter();
        let Some(session) = hired.find(|(_, by)| **by == mark).map(|(id, _)| *id) else {
            let withdrawn = &mut self.leading.withdrawn;
            if !withdrawn.contains(&mark) {
                withdrawn.truncate(WITHDRAWN - 1);
                withdrawn.push_front(mark);
            }
            return Ok(Response::Done);
        };
        let unused = self
            .cli
            .get(&session)
            .is_none_or(|journal| journal.first_words().is_none());
        ensure!(unused, "This agent has work. End it on its computer.");
        self.leading.hired.remove(&session);
        self.undo_start(&[session]);
        Ok(Response::Done)
    }

    /// One request of a paired device, with what it may do now.
    pub(super) fn serve(&mut self, asker: Asker, mut request: Request) -> Response {
        if let Err(error) = placed(&asker, &mut request) {
            return refused(&error.to_string());
        }
        self.leading.paired.phone = asker.phone().map(str::to_owned);
        if asker.phone().is_some() {
            self.ask_paired();
        }
        let response = self.geni_sessions_for(&asker, request);
        self.leading.paired.phone = None;
        response
    }

    /// Whether a device may start agents here.
    fn may_start(&mut self, folder: &Path, peer: &Peer<'_>, pass_of: Option<&Viewer>) -> bool {
        let book = peer.book;
        let mut passes = vec![peer.pass];
        if let Some(phone) = pass_of {
            let pass = book
                .trusted(&phone.device, peer.now)
                .filter(|pass| pass.membership() == phone.membership);
            let Some(pass) = pass else {
                return false;
            };
            passes.push(pass);
        }
        passes.into_iter().all(|pass| {
            let access = &mut self.reach_setup.access;
            access
                .project(book, pass, folder, WorkspaceView::AgentSetup)
                .unwrap_or(false)
        })
    }

    /// A paired computer asks. `control` says whether it, and the phone that it
    /// asks for, may type into the sessions here.
    pub(in crate::server) fn goal_team(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        phone: Option<&Viewer>,
        control: bool,
        request: Request,
    ) -> Response {
        let starts = control && self.may_start(folder, peer, phone);
        let mut devices = vec![peer.sender()];
        devices.extend(phone.map(Viewer::sender));
        let asker = Asker::paired(PairedAsker {
            id: peer.pass.keys.device.clone(),
            phone: false,
            folder: folder.to_owned(),
            writes: control,
            starts,
            devices,
        });
        self.serve(asker, request)
    }

    /// The paired phone asks, with the permission that Ask Geni has.
    pub(in crate::server) fn device_team(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        note: &Value,
    ) -> Result<DeviceGeniResult> {
        let Some(grant) = self.reach_setup.geni_epoch(folder, peer)? else {
            return Ok(DeviceGeniResult::Denied);
        };
        let DeviceGeniRequest::Team { scope, request } =
            serde_json::from_value(note["request"].clone()).context("Invalid Ask Geni request")?
        else {
            bail!("Invalid Ask Geni request");
        };
        let connection = self.geni.connection()?.context;
        // What agents said is part of their chats.
        if scope.grant != grant
            || connection.as_ref() != Some(&scope.connection)
            || !self.reach_setup.access.allowed(peer.book, peer.pass)?
        {
            return Ok(DeviceGeniResult::Denied);
        }
        let at = note["at"].as_u64().context("Missing request time")?;
        ensure!(
            peer.now.saturating_sub(at) <= 35_000 && at <= peer.now.saturating_add(10_000),
            "The Ask Geni request expired"
        );
        if request.writes() {
            let id = note["n"].as_str().context("Missing request ID")?;
            let access = &mut self.reach_setup.access;
            ensure!(
                access.reserve_reply(peer.pass, id, at, peer.now)?,
                "This request was already received."
            );
        }
        let writes = self.reach_setup.access.terminal(peer.book, peer.pass)?;
        let starts = writes && self.may_start(folder, peer, None);
        let asker = Asker::paired(PairedAsker {
            id: peer.pass.keys.device.clone(),
            phone: true,
            folder: folder.to_owned(),
            writes,
            starts,
            devices: vec![peer.sender()],
        });
        Ok(DeviceGeniResult::Team {
            data: Box::new(self.serve(asker, request)),
        })
    }
}
