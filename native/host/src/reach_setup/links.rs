//! What this computer reads from its paired devices, with a lock of its own.
//! Someone who types on another device does not wait for the session table.
use super::{Connection, Record, Signal, Vault, drafts, now, reads};
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};
use togle_native_reach::{DeviceKind, Identity, JoinedDevice};
use togle_session::{
    Action, PairedDraftEdit, PairedDraftReply, PairedDraftRequest, PairedTerminalRequest, Reply,
};

/// These never touch the sessions, tasks or settings of this computer.
pub(crate) fn asks_a_device(action: &Action) -> bool {
    matches!(
        action,
        Action::StartDeviceRead { .. }
            | Action::StartDeviceHistory { .. }
            | Action::StartEarlierPairedChat { .. }
            | Action::StartDeviceChatAction { .. }
            | Action::StartPairedMessage { .. }
            | Action::StartPairedTaskChange { .. }
            | Action::StartPairedPlans { .. }
            | Action::StartPairedAgentUsage { .. }
            | Action::StartPairedService { .. }
            | Action::StartPairedProjectTasks { .. }
            | Action::StartDeviceAgentRequest { .. }
            | Action::EditPairedChatDraft { .. }
            | Action::DeviceRead { .. }
            | Action::OpenPairedTerminal { .. }
            | Action::PairedTerminal { .. }
    )
}

pub(crate) struct Links {
    root: PathBuf,
    reads: Mutex<reads::Reads>,
}

impl Links {
    pub fn new(root: &Path, signal: Signal) -> Self {
        Self {
            root: root.to_owned(),
            reads: Mutex::new(reads::Reads::new(signal)),
        }
    }

    pub fn reads(&self) -> MutexGuard<'_, reads::Reads> {
        self.reads.lock().unwrap()
    }

    /// Answers whatever only needs the saved pairing and the connection to the
    /// other device. Nothing if the session table has to answer.
    pub fn answer(&self, client: u64, action: &mut Action) -> Option<Result<Reply>> {
        if let Action::DeviceRead { ticket } = action
            && self.reads().waits(client, *ticket)
        {
            return Some(Ok(Reply::DeviceReadPending));
        }
        asks_a_device(action).then(|| {
            let action = std::mem::replace(action, Action::HostInfo);
            self.ask(client, action)
        })
    }

    pub fn ask(&self, client: u64, action: Action) -> Result<Reply> {
        match action {
            Action::StartDeviceRead {
                device,
                task,
                include_setup,
                rich_chat,
            } => self.start_read(client, device, task, include_setup, rich_chat),
            Action::StartDeviceHistory { device, window } => {
                self.start_history(client, &device, window)
            }
            Action::StartEarlierPairedChat {
                device,
                task,
                before,
            } => self.start_earlier_chat(client, &device, task, before),
            Action::StartDeviceChatAction {
                device,
                task,
                request,
            } => self.reads().chat_action(client, device, task, request),
            Action::StartPairedMessage { device, message } => {
                self.start_message(client, &device, message)
            }
            Action::StartPairedTaskChange {
                device,
                scope,
                change,
            } => self.start_task_change(client, &device, &scope, change),
            Action::StartPairedPlans { device, command } => {
                self.start_plans(client, &device, command)
            }
            Action::StartPairedAgentUsage { device } => self.start_agent_usage(client, &device),
            Action::StartPairedService {
                device,
                scope,
                request,
            } => self.start_service(client, &device, &scope, request),
            Action::StartPairedProjectTasks { device } => self.start_project_tasks(client, &device),
            Action::StartDeviceAgentRequest { device, request } => Ok(Reply::DeviceReadTicket(
                self.reads().agent(client, device, request)?,
            )),
            Action::EditPairedChatDraft { request } => self.edit_draft(client, request),
            Action::DeviceRead { ticket } => self.read_result(client, ticket),
            Action::OpenPairedTerminal {
                device,
                task,
                pane,
                live,
                size,
            } => self.open_terminal(client, device, task, pane, live, size),
            Action::PairedTerminal { handle, request } => self.terminal(client, handle, request),
            _ => anyhow::bail!("This request is not for a paired device"),
        }
    }

    pub fn membership(&self) -> Result<(Identity, JoinedDevice, u64)> {
        let connection = Connection::configured().context("Device connections are unavailable")?;
        let data = Vault::of(&self.root, &connection.service())?
            .read(Record::Membership)?
            .context("Pair this computer first")?;
        let at = now()?;
        let (identity, joined) = JoinedDevice::restore(&data, &connection.scope(), at)?;
        Ok((identity, joined, at))
    }

    /// Everyone who is in this computer's group now.
    fn group(&self) -> Result<drafts::Group> {
        let (identity, joined, at) = self.membership()?;
        let own = identity.public_keys().device;
        Ok(drafts::Group { joined, own, at })
    }

    pub(super) fn paired_peer(&self, host: &str) -> Result<drafts::PeerBinding> {
        ensure!(
            std::env::var_os("TOGLE_NATIVE_HEADLESS").is_none(),
            "Only a desktop can open paired conversations"
        );
        let (identity, joined, at) = self.membership()?;
        let local = identity.public_keys().device;
        let local_pass = joined
            .roster
            .trusted(&local, at)
            .filter(|pass| pass.role == DeviceKind::Computer)
            .context("This computer is no longer paired")?;
        let remote = joined
            .roster
            .trusted(host, at)
            .filter(|pass| matches!(pass.role, DeviceKind::Computer | DeviceKind::Server))
            .context("The other computer is no longer paired")?;
        Ok(drafts::PeerBinding {
            account: joined.relay_pass.account_id().into(),
            owner: joined.roster.owner().device.clone(),
            local,
            local_membership: local_pass.membership(),
            remote: host.into(),
            remote_membership: remote.membership(),
        })
    }

    fn terminal(&self, client: u64, handle: u64, request: PairedTerminalRequest) -> Result<Reply> {
        let known = match request {
            PairedTerminalRequest::Close => true,
            // A window asks for these many times in a second. The device
            // connection checks the pairing with every message as well.
            PairedTerminalRequest::Follow { .. } | PairedTerminalRequest::Input { .. } => {
                self.reads().checked_lately(handle)
            }
            _ => false,
        };
        if !known {
            self.check_terminal(client, handle)?;
        }
        self.reads().terminal(client, handle, request)
    }

    fn check_terminal(&self, client: u64, handle: u64) -> Result<()> {
        let binding = self.reads().terminal_binding(client, handle)?.clone();
        if self
            .paired_peer(&binding.remote)
            .is_ok_and(|current| binding == current)
        {
            return Ok(());
        }
        let _ = self
            .reads()
            .terminal(client, handle, PairedTerminalRequest::Close);
        anyhow::bail!("Pairing changed. Reopen Terminal.")
    }

    fn start_read(
        &self,
        client: u64,
        device: String,
        task: Option<String>,
        include_setup: bool,
        rich_chat: bool,
    ) -> Result<Reply> {
        let binding = (rich_chat && (task.is_some() || include_setup))
            .then(|| self.paired_peer(&device))
            .transpose()?;
        Ok(Reply::DeviceReadTicket(self.reads().start(
            client,
            device,
            task,
            include_setup,
            rich_chat,
            binding,
        )?))
    }

    fn start_history(
        &self,
        client: u64,
        host: &str,
        window: togle_session::SessionWindow,
    ) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        let ticket = self.reads().history(client, binding, window)?;
        Ok(Reply::DeviceReadTicket(ticket))
    }

    fn start_earlier_chat(
        &self,
        client: u64,
        host: &str,
        task: String,
        before: String,
    ) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        let ticket = self.reads().earlier_chat(client, binding, task, before)?;
        Ok(Reply::DeviceReadTicket(ticket))
    }

    fn start_message(
        &self,
        client: u64,
        host: &str,
        message: togle_session::PairedMessage,
    ) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        ensure!(
            !message.link_task || message.conversation.is_some(),
            "Review the agent before creating a task."
        );
        self.reads().message(client, binding, message)
    }

    fn start_agent_usage(&self, client: u64, host: &str) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        Ok(Reply::DeviceReadTicket(
            self.reads().agent_usage(client, binding)?,
        ))
    }

    fn start_service(
        &self,
        client: u64,
        host: &str,
        scope: &str,
        request: togle_session::group_reports::Request,
    ) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        ensure!(
            binding.project_tasks_scope()? == scope,
            "Pairing changed. Refresh this view before continuing."
        );
        ensure!(request.valid(), "Invalid service request");
        Ok(Reply::DeviceReadTicket(
            self.reads().service(client, binding, request)?,
        ))
    }

    fn start_project_tasks(&self, client: u64, host: &str) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        Ok(Reply::DeviceReadTicket(
            self.reads().project_tasks(client, binding)?,
        ))
    }

    fn start_plans(
        &self,
        client: u64,
        host: &str,
        command: togle_session::plans::Command,
    ) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        Ok(Reply::DeviceReadTicket(
            self.reads().plans(client, binding, command)?,
        ))
    }

    fn start_task_change(
        &self,
        client: u64,
        host: &str,
        scope: &str,
        change: togle_session::ProjectTaskChange,
    ) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        ensure!(
            binding.project_tasks_scope()? == scope,
            "Pairing changed. Reopen Tasks."
        );
        ensure!(change.valid(), "Invalid task change");
        Ok(Reply::DeviceReadTicket(
            self.reads().task_change(client, binding, change)?,
        ))
    }

    fn read_result(&self, client: u64, ticket: u64) -> Result<Reply> {
        let (mut reply, metadata) = self.reads().result(client, ticket)?;
        if let Reply::PairedTerminal(view) = &reply {
            self.check_terminal(client, view.handle)?;
        }
        if let Some(reads::ReadContext::Workspace(binding)) = &metadata {
            ensure!(
                *binding == self.paired_peer(&binding.remote)?,
                "Pairing changed. Refresh this device to load its shared data."
            );
        }
        if let (Reply::PairedChat(view), Some(reads::ReadContext::Draft(binding, task))) =
            (&mut reply, metadata)
        {
            ensure!(
                binding == self.paired_peer(&binding.remote)?,
                "Pairing changed. Reopen this conversation."
            );
            let Some(conversation) = view.conversation.clone() else {
                return Ok(reply);
            };
            let draft = (|| {
                let runner = view
                    .runner
                    .clone()
                    .context("The paired host did not identify this agent")?;
                let talk = drafts::Talk {
                    binding,
                    task,
                    runner,
                    conversation,
                };
                drafts::reconcile(&self.root, talk, &view.receipts, || self.group())
            })();
            match draft {
                Ok(draft) => view.draft = Some(draft),
                Err(error) => {
                    view.can_send = false;
                    view.draft_error = Some(error.to_string());
                }
            }
        }
        Ok(reply)
    }

    fn open_terminal(
        &self,
        client: u64,
        device: String,
        task: String,
        pane: Option<String>,
        live: bool,
        size: Option<(u16, u16)>,
    ) -> Result<Reply> {
        let binding = self.paired_peer(&device)?;
        self.reads()
            .open_terminal(client, binding, task, pane, live, size)
    }

    fn edit_draft(&self, client: u64, request: PairedDraftRequest) -> Result<Reply> {
        let PairedDraftRequest {
            device,
            task,
            runner,
            conversation,
            scope,
            version,
            edit,
        } = request;
        let binding = self.paired_peer(&device)?;
        let talk = drafts::Talk {
            binding: binding.clone(),
            task: task.clone(),
            runner,
            conversation,
        };
        ensure!(
            scope == talk.scope()?,
            "Pairing or agent changed. Reopen this conversation."
        );
        let group = || self.group();
        let draft = drafts::edit(&self.root, talk, version, group, |row| {
            match &edit {
                PairedDraftEdit::Save { text, quote } => {
                    ensure!(text.len() <= 16_000, "Drafts can be up to 16 KB");
                    row.text.clone_from(text);
                    row.quote.clone_from(quote);
                }
                PairedDraftEdit::Clear { id } => {
                    ensure!(
                        row.pending
                            .as_ref()
                            .is_some_and(|pending| pending.id == *id),
                        "The saved reply no longer matches"
                    );
                    row.pending = None;
                }
                PairedDraftEdit::Send => {
                    ensure!(
                        row.pending.is_none(),
                        "Check the earlier reply before sending another"
                    );
                    reads::validate_reply(&row.text)?;
                    row.pending = Some(PairedDraftReply {
                        id: reads::request_id()?,
                        text: std::mem::take(&mut row.text),
                        quote: row.quote.take(),
                    });
                }
            }
            Ok(())
        })?;
        if matches!(edit, PairedDraftEdit::Send) {
            let dispatch = self.reads().durable_reply(client, binding, task, &draft);
            let (ticket, notice) = match dispatch {
                Ok(ticket) => (Some(ticket), None),
                Err(error) => (None, Some(error.to_string())),
            };
            Ok(Reply::PairedChatDraftTicket {
                draft,
                ticket,
                notice,
            })
        } else {
            Ok(Reply::PairedChatDraft(draft))
        }
    }
}
