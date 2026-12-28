//! The original user request stays with the in-flight model turn.
//! An expired, revoked or failed turn cannot trigger a workspace action.
use super::{Host, Reply};
use crate::geni::workspace::{Input, Plan, Purpose};
use anyhow::{Result, ensure};
use std::path::PathBuf;
use togle_session::{
    GeniActivity,
    geni_workspace::{Answer, Prompt},
    schedules::chat,
};

fn status(result: Result<chat::Reply>) -> chat::Reply {
    result.unwrap_or_else(|error| {
        chat::Reply::Note(crate::credentials::redacted(&error.to_string(), 240))
    })
}
impl Host {
    /// The allowance scan runs off the host loop. Wait on the outstanding
    /// ticket so a refresh never looks like an empty list of workers. A slow
    /// or unavailable scan must still fail closed at the final approval.
    pub(super) fn checking_schedule(&mut self, plan: Option<&Plan>) -> bool {
        let Some(plan) = plan else {
            return false;
        };
        let Some(command) = &plan.schedule else {
            return false;
        };
        if matches!(command, chat::Request::Cancel { .. })
            || plan.started.elapsed() >= std::time::Duration::from_secs(45)
            || !self
                .geni
                .connection()
                .is_ok_and(|c| c.context.as_ref() == Some(&plan.context))
        {
            return false;
        }
        let chat::Request::Propose { text } = command else {
            return self.meter.settling();
        };
        if !matches!(
            chat::parse(text),
            Some(chat::Intent::New { .. } | chat::Intent::Move { .. })
        ) {
            return false;
        }
        // A proposal may need both the local usage scan and an idle
        // account reading. Poll the same choice list used by Scheduled
        // before consuming the response. Never resubmit the AI question.
        if self.meter.review_settling() {
            return true;
        }
        plan.folder.is_absolute()
            && plan.folder.canonicalize().ok().is_some_and(|folder| {
                self.schedule_workers(&folder)
                    .is_ok_and(|roster| roster.reading)
            })
    }

    #[cfg(feature = "reach-setup")]
    pub(super) fn checking_phone_schedule(
        &mut self,
        folder: &std::path::Path,
        peer: &crate::reach_setup::Peer<'_>,
        scope: &togle_session::DeviceGeniScope,
        plan: &Plan,
    ) -> bool {
        let Some(grant) = plan.grant.as_ref() else {
            return false;
        };
        // A stale Geni ticket cannot start a subscription lookup. These
        // permissions are checked again when applying the returned answer.
        plan.schedule.is_some()
            && plan.folder == folder
            && scope.connection == plan.context
            && self
                .reach_setup
                .geni_epoch(folder, peer)
                .ok()
                .flatten()
                .as_ref()
                == Some(&scope.grant)
            && self
                .reach_setup
                .access
                .creation_grant(peer.book, peer.pass, folder)
                .ok()
                .flatten()
                .as_ref()
                == Some(grant)
            && self.checking_schedule(Some(plan))
    }

    pub(super) fn workspace_question(
        &mut self,
        client: u64,
        context: String,
        folder: PathBuf,
        mut prompt: Prompt,
    ) -> Result<Reply> {
        if let Some(thread) = &mut prompt.thread {
            // The answer goes to the agent that has the item now.
            thread.topic = self.workspace.assignments().keep(thread.topic.clone());
        }
        // A question about one item is never a command.
        let question = match prompt.thread {
            Some(_) => None,
            None => self.desktop_purpose(client, &prompt),
        };
        let activity = if question
            .as_ref()
            .is_some_and(|q| matches!(q.purpose, Purpose::Activity))
        {
            let sessions = self.list_sessions();
            let schedules = self.workspace.scheduled_jobs(crate::workspace::now());
            Some(GeniActivity::count(&sessions).with_jobs(&schedules.jobs))
        } else {
            None
        };
        let work = if prompt.work && question.is_none() {
            let viewer = super::geni_work::Viewer::Window(client);
            Some(self.work_job(viewer, &context, &folder, &prompt.text)?)
        } else {
            None
        };
        let input = Input {
            context,
            folder,
            question,
            prompt,
            activity,
            phone: false,
            prior: Vec::new(),
            grant: None,
            work,
        };
        Ok(Reply::GeniTicket(self.geni.ask_workspace(
            client,
            input,
            &mut self.profiles,
        )?))
    }
    pub(super) fn workspace_answer(
        &mut self,
        client: u64,
        plan: Plan,
        text: String,
    ) -> Result<Reply> {
        ensure!(
            !text.trim().is_empty()
                && self.geni.connection()?.context.as_ref() == Some(&plan.context),
            "Geni could not finish this request. Check the connection and try again."
        );
        let schedule = plan.schedule.map(|command| {
            status(self.desktop_schedule_chat(client, Some(plan.context), plan.folder, command))
        });
        Ok(Reply::GeniWorkspace(Answer {
            text,
            schedule,
            control: plan.control,
        }))
    }

    #[cfg(feature = "reach-setup")]
    pub(super) fn phone_workspace_answer(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &crate::reach_setup::Peer<'_>,
        plan: Plan,
        text: String,
    ) -> Result<togle_session::DeviceGeniResult> {
        use togle_session::{DeviceGeniResult as Device, WorkspaceView};
        if plan.folder != **folder
            || self.geni.connection()?.context.as_ref() != Some(&plan.context)
            || (plan.includes_jobs
                && !self.reach_setup.access.project(
                    peer.book,
                    peer.pass,
                    folder,
                    WorkspaceView::Tasks,
                )?)
        {
            return Ok(Device::Denied);
        }
        ensure!(
            !text.trim().is_empty(),
            "Geni returned an empty answer. Try again."
        );
        let schedule = plan.schedule.map(|command| {
            status(self.device_schedule_chat(folder, peer, plan.grant, plan.context, command))
        });
        Ok(Device::Workspace {
            data: Answer {
                text,
                schedule,
                control: plan.control,
            },
        })
    }
}
