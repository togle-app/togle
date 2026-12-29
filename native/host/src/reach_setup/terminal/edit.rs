//! Edits use the concrete list reviewed over this lease. A consumed token
//! cannot create a second terminal after a lost response. Only the host
//! chooses a program, a working folder and the owner of a new pane.
use super::{Lease, Terminals, fresh, owns, pane_session, panes, scoped, valid_id};
use crate::{reach_setup::Peer, server::SessionState};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const STALE: &str = "The open terminals changed. Check the session and try again.";

pub(super) struct Review {
    master_ended: bool,
    token: String,
    ids: Vec<String>,
}

impl Lease {
    pub(super) fn offer(
        &mut self,
        sessions: &BTreeMap<u64, SessionState>,
        frame: &mut Value,
    ) -> Result<()> {
        let Some(agent) = sessions
            .get(&self.primary)
            .filter(|s| s.process.session.agent_item() && s.process.session.cli.is_some())
        else {
            self.review = None;
            return Ok(());
        };
        let rows = panes(sessions, agent.process.session.id);
        let master_ended = agent.process.ended();
        let same = self.review.as_ref().is_some_and(|review| {
            review.master_ended == master_ended && review.ids.iter().eq(rows.iter().map(|p| &p.id))
        });
        if !same {
            let mut nonce = [0u8; 16];
            getrandom::fill(&mut nonce)
                .map_err(|_| anyhow::anyhow!("Cannot prepare terminal controls"))?;
            self.review = Some(Review {
                master_ended,
                token: URL_SAFE_NO_PAD.encode(nonce),
                ids: rows.iter().map(|p| p.id.clone()).collect(),
            });
        }
        if let Some(review) = &self.review {
            frame["paneOffer"] = json!(togle_session::PaneOffer {
                token: review.token.clone(),
                master_ended,
                panes: rows,
            });
        }
        Ok(())
    }
}

pub(crate) enum Edit {
    Add(u64),
    Close(u64),
}

impl Terminals {
    pub(crate) fn forget_master(&mut self, primary: u64) {
        // A continued master has a new process. Its shells still have the
        // same IDs and PIDs. Keep their input leases, but expire old edits.
        let mut replaced = Vec::new();
        for (id, lease) in &mut self.leases {
            if lease.primary == primary {
                lease.review = None;
            }
            if lease.session == primary {
                replaced.push(id.clone());
            }
        }
        for id in replaced {
            self.end(&id);
        }
    }

    pub(crate) fn edit(
        &mut self,
        sessions: &BTreeMap<u64, SessionState>,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        note: &Value,
    ) -> Result<Edit> {
        ensure!(
            note["id"].as_str().is_some_and(valid_id)
                && note["at"].as_u64().is_some_and(|at| fresh(at, peer.now)),
            STALE
        );
        let request = &note["request"];
        ensure!(
            request["op"] == "change-pane" && request["from"].is_u64(),
            STALE
        );
        let key = request["lease"]
            .as_str()
            .filter(|s| valid_id(s))
            .context(STALE)?;
        let lease = self
            .leases
            .get_mut(key)
            .filter(|lease| {
                owns(lease, peer)
                    && lease.until > peer.now
                    && lease.revision == peer.book.revision()
            })
            .context(STALE)?;
        let primary = lease.primary;
        scoped(sessions, folder, primary, lease.session)?;
        let master = scoped(sessions, folder, primary, primary)?;
        ensure!(
            master.process.session.agent_item() && master.process.session.cli.is_some(),
            "Choose a running agent"
        );
        let review = lease
            .review
            .as_ref()
            .filter(|offer| {
                offer.master_ended == master.process.ended()
                    && request["token"].as_str() == Some(&offer.token)
                    && offer
                        .ids
                        .iter()
                        .eq(panes(sessions, primary).iter().map(|p| &p.id))
            })
            .context(STALE)?;
        let edit = match request.get("close") {
            None => {
                ensure!(
                    !review.master_ended,
                    "Continue this agent before adding a terminal"
                );
                Edit::Add(primary)
            }
            Some(raw) => {
                let id = raw
                    .as_str()
                    .filter(|value| review.ids.iter().any(|id| id == value))
                    .and_then(|key| pane_session(sessions, key))
                    .context(STALE)?;
                let child = scoped(sessions, folder, primary, id)?;
                ensure!(
                    child.process.session.shell_of(&master.process.session),
                    STALE
                );
                ensure!(
                    !child.entry.hold().has_local_viewers(),
                    "This terminal is in use on its computer"
                );
                Edit::Close(id)
            }
        };
        // Consume before the process call. Failed operations must be reviewed
        // against the latest view as well.
        lease.review = None;
        if let Edit::Close(id) = edit {
            ensure!(
                !self.leases.values().any(|other| other.session == id
                    && other.until > peer.now
                    && other.revision == peer.book.revision()
                    && !owns(other, peer)),
                "Another device is using this terminal"
            );
        }
        Ok(edit)
    }
}
