use super::{Peer, Setup};
use crate::geni::{AskMode, Geni, Turn};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::mpsc::TryRecvError;
use togle_session::{DeviceGeniRequest, DeviceGeniResult, DeviceGeniScope, GeniConnection};

const RESPONSE_LIMIT: u64 = 120_000;

#[cfg(feature = "geni-api")]
mod recent;

/// Saved preferences are reviewed and changed on the computer that runs Geni.
/// A paired device is not offered them, also when it may read the history,
/// and no request of a device reaches them.
fn for_device(connection: GeniConnection) -> GeniConnection {
    GeniConnection {
        memory: false,
        ..connection
    }
}

pub(crate) struct Assistant<'a> {
    #[cfg(feature = "geni-api")]
    pub question: Option<crate::geni::workspace::Question>,
    #[cfg(feature = "geni-api")]
    pub checking_schedule: bool,
    /// For a question that may read agent work.
    #[cfg(feature = "geni-api")]
    pub work: Option<crate::geni::work::Job>,
    pub geni: &'a mut Geni,
    #[cfg(feature = "geni-api")]
    pub goal_sessions: Option<crate::geni::goals::Sessions<'a>>,
    pub profiles: &'a mut crate::codex::Profiles,
    pub workspace: &'a crate::workspace::Workspace,
    pub sessions: Vec<togle_session::Session>,
    pub notices: BTreeMap<u64, togle_session::DeviceNotice>,
    pub read: &'a mut std::collections::BTreeSet<togle_session::AttentionId>,
}

#[derive(Default)]
pub(crate) struct PairedGeni {
    pending: BTreeMap<String, Pending>,
    #[cfg(feature = "geni-api")]
    recent: recent::Recent,
}

struct Pending {
    scope: DeviceGeniScope,
    channel: String,
    ticket: String,
    until: u64,
    discarded: bool,
    turn: Turn,
    #[cfg(feature = "geni-api")]
    recent: Option<recent::Next>,
}

impl Pending {
    /// Nobody may read the answer any more, so the work ends too.
    fn discard(&mut self) {
        self.discarded = true;
        self.turn.stop();
    }

    fn belongs_to(&self, scope: &DeviceGeniScope, channel: &str, ticket: &str, at: u64) -> bool {
        !self.discarded
            && self.scope == *scope
            && self.channel == channel
            && self.ticket == ticket
            && self.until > at
    }
}

fn activity(
    assistant: &Assistant<'_>,
    setup: &mut Setup,
    folder: &crate::reach_setup::SharedFolder,
    peer: &Peer<'_>,
) -> Result<togle_session::GeniActivity> {
    let mut report = togle_session::GeniActivity::count(
        assistant
            .sessions
            .iter()
            .filter(|session| super::in_scope(session, folder)),
    );
    if setup.access.project(
        peer.book,
        peer.pass,
        folder,
        togle_session::WorkspaceView::Tasks,
    )? {
        let schedules = assistant.workspace.scheduled_jobs((peer.now / 1000) as i64);
        report = report.with_jobs(
            schedules
                .jobs
                .iter()
                .filter(|job| super::reports::shared_schedule(job, folder)),
        );
    }
    Ok(report)
}

impl PairedGeni {
    #[cfg(feature = "geni-api")]
    pub(crate) fn workspace_plan(
        &self,
        peer: &Peer<'_>,
        request: &Value,
    ) -> Option<(DeviceGeniScope, crate::geni::workspace::Plan)> {
        if request["operation"] != "answer" {
            return None;
        }
        let DeviceGeniRequest::Answer { scope, ticket } =
            serde_json::from_value(request.clone()).ok()?
        else {
            return None;
        };
        let item = self.pending.get(&peer.pass.keys.device)?;
        if !item.belongs_to(&scope, peer.connection, &ticket, peer.now) {
            return None;
        }
        Some((scope, item.turn.workspace.clone()?))
    }

    /// How far the open question of this phone is.
    #[cfg(feature = "geni-api")]
    pub(crate) fn progress(
        &self,
        scope: &DeviceGeniScope,
        peer: &Peer<'_>,
        ticket: &str,
    ) -> Option<togle_session::geni_work::Progress> {
        let item = self.pending.get(&peer.pass.keys.device)?;
        item.belongs_to(scope, peer.connection, ticket, peer.now)
            .then(|| item.turn.progress())?
    }

    #[cfg(feature = "geni-api")]
    pub(crate) fn busy(&self, now: u64) -> bool {
        self.pending
            .values()
            .any(|work| !work.discarded && work.until > now)
    }

    pub(crate) fn revoke(&mut self, device: &str) {
        #[cfg(feature = "geni-api")]
        self.recent.forget(device);
        if let Some(work) = self.pending.get_mut(device) {
            work.discard();
        }
    }

    pub(crate) fn reply(
        &mut self,
        setup: &mut Setup,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        assistant: Assistant<'_>,
        note: &Value,
    ) -> Result<DeviceGeniResult> {
        use DeviceGeniResult as Reply;
        #[cfg(feature = "geni-api")]
        let mut assistant = assistant;
        let device = &peer.pass.keys.device;
        self.pending.retain(|_, pending| {
            pending.until > peer.now
                && (!pending.discarded
                    || matches!(pending.turn.answer.try_recv(), Err(TryRecvError::Empty)))
        });
        let Some(grant) = setup.geni_epoch(folder, peer)? else {
            self.revoke(device);
            return Ok(Reply::Denied);
        };
        let provider = for_device(assistant.geni.connection()?);
        let Some(connection) = provider.context.clone() else {
            self.revoke(device);
            return Ok(Reply::NoConnection);
        };
        let can_read_history = setup.access.history_allowed(device, &grant)?;
        let current = DeviceGeniScope { grant, connection };
        #[cfg(feature = "geni-api")]
        self.recent
            .check(device, &current, peer.connection, peer.now);
        if let Some(pending) = self.pending.get_mut(device)
            && (pending.scope != current || pending.channel != peer.connection)
        {
            pending.discard();
        }
        let request = serde_json::from_value::<DeviceGeniRequest>(note["request"].clone())
            .context("Invalid Ask Geni request")?;
        if matches!(request, DeviceGeniRequest::Status) {
            return Ok(Reply::Ready {
                scope: current,
                skills: cfg!(feature = "geni-api"),
                goals: cfg!(feature = "geni-api") && setup.access.allowed(peer.book, peer.pass)?,
                models: provider.chat_model.is_some(),
                memory: provider.memory,
                team: cfg!(feature = "geni-api"),
                history: provider.history && can_read_history,
                checks: setup.current_checks(folder, device)?,
                #[cfg(feature = "geni-api")]
                scheduling: if super::schedule_creation_available() {
                    setup.access.creation_grant(peer.book, peer.pass, folder)?
                } else {
                    None
                },
                #[cfg(not(feature = "geni-api"))]
                scheduling: None,
                choose_schedule_host: cfg!(feature = "geni-api"),
                manage: false,
                work: cfg!(feature = "geni-api"),
                model: provider.display_model().map(str::to_owned),
                assistant: provider.assistant,
            });
        }
        let at = note["at"].as_u64().context("Missing request time")?;
        ensure!(
            peer.now.saturating_sub(at) <= 35_000 && at <= peer.now.saturating_add(10_000),
            "The Ask Geni request expired"
        );
        #[cfg(feature = "geni-api")]
        let mut workspace = None;
        #[cfg(feature = "geni-api")]
        let mut recent = None;
        let mut skill = None;
        let request = match request {
            #[cfg(feature = "geni-api")]
            DeviceGeniRequest::History { scope, command }
                if scope == current && can_read_history =>
            {
                if matches!(command, togle_session::geni_history::Command::Clear { .. }) {
                    let id = note["n"].as_str().context("Missing request ID")?;
                    ensure!(
                        setup.access.reserve_reply(peer.pass, id, at, peer.now)?,
                        "The conversation request was already received"
                    );
                }
                return Ok(Reply::History {
                    data: assistant.geni.history(&scope.connection, command)?,
                });
            }
            #[cfg(feature = "geni-api")]
            DeviceGeniRequest::Goal { scope, command } if scope == current => {
                if !setup.access.allowed(peer.book, peer.pass)? {
                    assistant.geni.revoke_goals(device);
                    return Ok(Reply::Denied);
                }
                if command.writes() {
                    let id = note["n"].as_str().context("Missing request ID")?;
                    ensure!(
                        setup.access.reserve_reply(peer.pass, id, at, peer.now)?,
                        "The goal request was already received"
                    );
                }
                let origin = if matches!(command, togle_session::goals::GoalCommand::Send { .. }) {
                    Some(togle_session::PairedReply {
                        device: device.clone(),
                        membership: peer.pass.membership(),
                        request: note["n"].as_str().context("Missing request ID")?.into(),
                    })
                } else {
                    None
                };
                let audience = crate::geni::goals::Audience::Phone {
                    device: device.clone(),
                    channel: peer.connection.into(),
                    grant: scope.grant,
                    folder: folder.clone(),
                    terminal: setup.access.terminal(peer.book, peer.pass)?,
                };
                return Ok(Reply::Goal {
                    data: assistant.geni.goal(
                        audience,
                        Some(&scope.connection),
                        command,
                        assistant
                            .goal_sessions
                            .context("Could not read the agent list.")?,
                        crate::geni::goals::remote::Pairing { setup, origin },
                        assistant.profiles,
                    )?,
                });
            }
            #[cfg(feature = "geni-api")]
            DeviceGeniRequest::RenameAssistant { scope, change } if scope == current => {
                let id = note["n"].as_str().context("Missing request ID")?;
                ensure!(
                    setup.access.reserve_reply(peer.pass, id, at, peer.now)?,
                    "The assistant request was already received"
                );
                return Ok(Reply::Renamed {
                    assistant: assistant.geni.rename_assistant(
                        &scope.connection,
                        change,
                        self.busy(peer.now),
                    )?,
                });
            }
            #[cfg(feature = "geni-api")]
            DeviceGeniRequest::Models { scope, command } if scope == current => {
                if matches!(command, togle_session::models::ModelCommand::Choose { .. }) {
                    let id = note["n"].as_str().context("Missing request ID")?;
                    ensure!(
                        setup.access.reserve_reply(peer.pass, id, at, peer.now)?,
                        "The model request was already received"
                    );
                }
                return Ok(Reply::Models {
                    data: assistant.geni.models(
                        &scope.connection,
                        command,
                        self.busy(peer.now),
                        assistant.profiles,
                    )?,
                });
            }
            DeviceGeniRequest::Skills { scope, command } if scope == current => {
                if command.writes() {
                    let id = note["n"].as_str().context("Missing request ID")?;
                    ensure!(
                        setup.access.reserve_reply(peer.pass, id, at, peer.now)?,
                        "The skill request was already received"
                    );
                }
                return Ok(Reply::Skills {
                    data: assistant.geni.skills(command)?,
                });
            }
            #[cfg(feature = "geni-api")]
            DeviceGeniRequest::Workspace {
                scope,
                prompt,
                grant,
                previous,
            } if scope == current && (prompt.history.is_none() || can_read_history) => {
                ensure!(
                    prompt.history.is_none() || previous.is_none(),
                    "Open this conversation again."
                );
                let prior = if assistant.question.is_none() && prompt.history.is_none() {
                    let Some(prior) = self.recent.previous(device, previous.as_deref()) else {
                        return Ok(Reply::ConversationExpired);
                    };
                    recent = Some(recent::Next::new(&prior, &prompt.text));
                    prior
                } else {
                    Vec::new()
                };
                use crate::geni::workspace::Purpose;
                let report = if assistant
                    .question
                    .as_ref()
                    .is_some_and(|q| matches!(q.purpose, Purpose::Activity))
                {
                    Some(activity(&assistant, setup, folder, peer)?)
                } else {
                    None
                };
                workspace = Some(crate::geni::workspace::Input {
                    context: scope.connection.clone(),
                    folder: folder.to_path_buf(),
                    grant,
                    question: assistant.question.take(),
                    prior,
                    prompt,
                    phone: true,
                    activity: report,
                    work: assistant.work.take(),
                });
                DeviceGeniRequest::Ask {
                    scope,
                    messages: Vec::new(),
                    history: None,
                }
            }
            DeviceGeniRequest::AskSkill {
                scope,
                at,
                messages,
                history,
            } if scope == current => {
                skill = Some(at);
                DeviceGeniRequest::Ask {
                    scope,
                    messages,
                    history,
                }
            }
            other => other,
        };
        match request {
            DeviceGeniRequest::ReadAttention { scope, ids } if scope == current => {
                ensure!(ids.len() <= 128, "Too many agent notices");
                if !setup.access.terminal(peer.book, peer.pass)? {
                    return Ok(Reply::AttentionRead { ids: Vec::new() });
                }
                let ids: Vec<_> = ids
                    .into_iter()
                    .filter(|id| {
                        assistant
                            .notices
                            .get(&id.session)
                            .is_some_and(|notice| notice.id == *id)
                    })
                    .collect();
                assistant.read.extend(ids.iter().copied());
                Ok(Reply::AttentionRead { ids })
            }
            DeviceGeniRequest::Activity { scope } if scope == current => {
                let report = activity(&assistant, setup, folder, peer)?;
                Ok(Reply::Activity { report })
            }
            DeviceGeniRequest::Ask {
                scope,
                messages,
                history,
            } if scope == current && (history.is_none() || can_read_history) => {
                let id = note["n"].as_str().context("Missing request ID")?;
                if let Some(pending) = self.pending.get(device) {
                    return if pending.belongs_to(&scope, peer.connection, id, peer.now) {
                        Ok(Reply::Started { ticket: id.into() })
                    } else {
                        Ok(Reply::Error {
                            message: "Geni is still answering".into(),
                        })
                    };
                }
                ensure!(self.pending.len() < 4, "Geni is busy");
                ensure!(
                    setup.access.reserve_reply(peer.pass, id, at, peer.now)?,
                    "The Ask Geni request was already received"
                );
                #[cfg(feature = "geni-api")]
                let turn = if let Some(input) = workspace {
                    assistant.geni.workspace_turn(input, assistant.profiles)?
                } else {
                    assistant.geni.begin_chat(
                        messages,
                        AskMode::Phone,
                        Some(&scope.connection),
                        crate::geni::ChatOptions::new(history, skill),
                        assistant.profiles,
                    )?
                };
                #[cfg(not(feature = "geni-api"))]
                let turn = assistant.geni.begin_chat(
                    messages,
                    AskMode::Phone,
                    Some(&scope.connection),
                    crate::geni::ChatOptions::new(history, skill),
                    assistant.profiles,
                )?;
                self.pending.insert(
                    device.clone(),
                    Pending {
                        scope,
                        channel: peer.connection.into(),
                        ticket: id.into(),
                        until: peer.now.saturating_add(RESPONSE_LIMIT),
                        discarded: false,
                        #[cfg(feature = "geni-api")]
                        recent,
                        turn,
                    },
                );
                Ok(Reply::Started { ticket: id.into() })
            }
            DeviceGeniRequest::Answer { scope, ticket } if scope == current => {
                let Some(pending) = self.pending.get(device).filter(|pending| {
                    pending.belongs_to(&scope, peer.connection, &ticket, peer.now)
                }) else {
                    return Ok(Reply::Unavailable);
                };
                #[cfg(feature = "geni-api")]
                if assistant.checking_schedule {
                    return Ok(Reply::Pending);
                }
                match pending.turn.answer.try_recv() {
                    Err(TryRecvError::Empty) => Ok(Reply::Pending),
                    answer => {
                        let work = self.pending.remove(device);
                        let response = answer.context("Geni did not return an answer")??;
                        let mut text = response.text;
                        text.truncate(text.floor_char_boundary(16_000));
                        let work = work.context("The answer expired.")?;
                        let receipt = work.turn.delivered(assistant.geni, &text)?;
                        #[cfg(feature = "geni-api")]
                        self.recent.finish(device, work, &text, peer.now);
                        Ok(Reply::Answer {
                            text,
                            receipt,
                            work: response.work,
                        })
                    }
                }
            }
            DeviceGeniRequest::Cancel { scope, ticket } if scope == current => {
                if let Some(pending) = self.pending.get_mut(device).filter(|pending| {
                    pending.belongs_to(&scope, peer.connection, &ticket, peer.now)
                }) {
                    pending.discard();
                }
                Ok(Reply::Canceled)
            }
            _ => Ok(Reply::Unavailable),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paired_device_is_offered_no_saved_preferences() {
        let here: GeniConnection = serde_json::from_value(serde_json::json!({
            "available": true, "memory": true, "history": true, "model": "example",
        }))
        .unwrap();
        let shared = for_device(here);
        assert!(!shared.memory);
        // The rest of what the owner allows stays.
        assert!(shared.available && shared.history);
    }

    #[test]
    fn paired_geni_revocation_invalidates_a_pending_answer() {
        let scope = DeviceGeniScope {
            grant: "grant".into(),
            connection: "model-context".into(),
        };
        let other_grant = DeviceGeniScope {
            grant: "re-enabled".into(),
            ..scope.clone()
        };
        let other_model = DeviceGeniScope {
            connection: "different-model".into(),
            ..scope.clone()
        };
        let (_worker, answer) = std::sync::mpsc::channel();
        let mut geni = PairedGeni::default();
        geni.pending.insert(
            "phone".into(),
            Pending {
                scope: scope.clone(),
                channel: "verified-channel".into(),
                ticket: "ticket".into(),
                until: 10_000,
                discarded: false,
                turn: Turn::fixture(answer),
                #[cfg(feature = "geni-api")]
                recent: None,
            },
        );
        let pending = &geni.pending["phone"];
        assert!(pending.belongs_to(&scope, "verified-channel", "ticket", 1));
        assert!(!pending.belongs_to(&other_grant, "verified-channel", "ticket", 1));
        assert!(!pending.belongs_to(&other_model, "verified-channel", "ticket", 1));
        assert!(!pending.belongs_to(&scope, "another-channel", "ticket", 1));
        assert!(!pending.belongs_to(&scope, "verified-channel", "another-ticket", 1));
        assert!(!pending.belongs_to(&scope, "verified-channel", "ticket", 10_000));
        geni.revoke("phone");
        assert!(!geni.pending["phone"].belongs_to(&scope, "verified-channel", "ticket", 1));
    }
}
