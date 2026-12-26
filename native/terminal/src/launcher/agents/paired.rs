//! A group action is a host preference edit, independent from the active
//! terminal, its write lease and the paired conversation's pending request.
use super::AgentList;
use crate::launcher::refresh;
use crate::{agent_group::paired::Target, devices::PairedSessions};
use eframe::egui::Context;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{Action, DeviceAgentResult, Reply, SharedGroupChange};

pub(super) struct Pending {
    target: Target,
    ticket: u64,
    since: Instant,
    checked: Option<Instant>,
}

impl AgentList {
    pub(super) fn edit_remote(
        &mut self,
        client: &mut Client,
        target: Target,
        change: SharedGroupChange,
    ) {
        if self.pending.is_some() {
            return;
        }
        let request = Action::StartDeviceAgentRequest {
            device: target.device.clone(),
            request: target.request(change),
        };
        match refresh::change(client, request) {
            Ok(Reply::DeviceReadTicket(ticket)) => {
                self.remote_problem = None;
                if let Some(editor) = &mut self.editor {
                    editor.error = None;
                }
                self.pending = Some(Pending {
                    target,
                    ticket,
                    since: Instant::now(),
                    checked: None,
                });
            }
            Ok(Reply::Error(reason)) => self.edit_failed(reason),
            _ => self.edit_failed(
                "The connection changed. Check the remote groups before retrying.".into(),
            ),
        }
    }

    fn edit_failed(&mut self, reason: String) {
        if let Some(editor) = &mut self.editor {
            editor.error = Some(reason);
        } else {
            self.remote_problem = Some(reason);
        }
    }

    pub(in crate::launcher) fn poll_group_edit(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        paired: &mut PairedSessions,
    ) {
        let Some(active) = &mut self.pending else {
            return;
        };
        let interval = Duration::from_millis(200);
        ctx.request_repaint_after(interval);
        if active.checked.is_some_and(|at| at.elapsed() < interval) {
            return;
        }
        active.checked = Some(Instant::now());
        let ticket = active.ticket;
        let result = refresh::call(client, Action::DeviceRead { ticket });
        let issue = match result {
            Ok(Reply::DeviceReadPending) if active.since.elapsed() < Duration::from_secs(42) => {
                return;
            }
            Ok(Reply::DeviceAgentResult(DeviceAgentResult::Arranged)) => None,
            Ok(
                Reply::DeviceAgentResult(DeviceAgentResult::Error(message)) | Reply::Error(message),
            ) => Some(message),
            Ok(Reply::DeviceAgentResult(DeviceAgentResult::Unavailable)) => {
                Some("Group changes are unavailable on this computer.".into())
            }
            _ => Some("The change could not be confirmed. Check the remote groups.".into()),
        };
        paired.refresh_groups(&active.target.device);
        self.pending = None;
        match issue {
            Some(message) => self.edit_failed(message),
            None => {
                self.editor = None;
                self.remote_problem = None;
            }
        }
        ctx.request_repaint();
    }
}
