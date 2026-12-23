use super::reports::{Peer, in_scope, read_id};
use crate::server::SessionState;
use crate::terminal_ansi::ansi;
use anyhow::{Context, Result, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use flate2::{Compression, write::DeflateEncoder};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Write as _, path::Path};
use togle_native_reach::DeviceKind;
use togle_session::{INPUT_BYTES, SharedTerminalPane};

mod edit;
pub(crate) use edit::Edit as PaneEdit;

const LEASE: u64 = 24_000;

#[derive(Debug)]
struct ClosedPane;

impl std::fmt::Display for ClosedPane {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("This terminal closed")
    }
}

impl std::error::Error for ClosedPane {}

#[derive(Default)]
pub struct Terminals {
    leases: BTreeMap<String, Lease>,
}

struct Lease {
    review: Option<edit::Review>,
    peer: String,
    connection: String,
    revision: u64,
    until: u64,
    session: u64,
    primary: u64,
    sequence: u64,
    compressed: bool,
}

impl Terminals {
    pub(crate) fn has_live_lease(&self, session: u64, now: u64) -> bool {
        self.leases.values().any(|lease| {
            lease.until > now && (lease.session == session || lease.primary == session)
        })
    }

    pub fn clear(&mut self, device: &str) {
        self.leases.retain(|_, lease| lease.peer != device);
    }

    pub fn request(
        &mut self,
        sessions: &BTreeMap<u64, SessionState>,
        root: &Path,
        peer: &Peer<'_>,
        input: bool,
        note: Value,
    ) -> Result<Vec<Value>> {
        let id = note["id"]
            .as_str()
            .filter(|id| valid_id(id))
            .context("Invalid terminal request ID")?;
        let at = note["at"]
            .as_u64()
            .context("Missing terminal request time")?;
        let request = &note["request"];
        let operation = request["op"]
            .as_str()
            .context("Missing terminal operation")?;
        self.leases
            .retain(|_, lease| lease.until > peer.now && lease.revision == peer.book.revision());
        if !input || !fresh(at, peer.now) {
            self.clear(&peer.pass.keys.device);
            return Ok(vec![
                json!({"kind": "terminal-response", "id": id, "error": "Terminal access is unavailable."}),
            ]);
        }
        if let "close" | "receipt" = operation {
            if operation == "close"
                && let Some(id) = request["lease"].as_str()
                && self.leases.get(id).is_some_and(|lease| owns(lease, peer))
            {
                self.leases.remove(id);
            }
            if operation == "close" && peer.pass.role == DeviceKind::Computer {
                return Ok(vec![
                    json!({"kind": "terminal-response", "id": id, "closed": true}),
                ]);
            }
            return Ok(Vec::new());
        }
        let result = if operation == "open" {
            self.open(sessions, root, peer, request)
        } else {
            self.update(sessions, root, peer, operation, request)
        };
        let mut frame = match result {
            Ok(frame) => frame,
            Err(error) => {
                let mut response =
                    json!({"kind": "terminal-response", "id": id, "error": error.to_string()});
                if error.is::<ClosedPane>() {
                    response["code"] = json!("pane-closed");
                    if let Some(lease) = request["lease"].as_str()
                        && self
                            .leases
                            .get(lease)
                            .is_some_and(|lease| owns(lease, peer))
                    {
                        self.leases.remove(lease);
                    }
                }
                return Ok(vec![response]);
            }
        };
        if peer.pass.role == DeviceKind::Computer
            && let Some(lease) = frame["lease"].as_str().and_then(|key| self.leases.get(key))
            && lease.session == lease.primary
        {
            frame["desktopPanes"] = json!(panes(sessions, lease.primary));
        }
        if let Some(lease) = frame["lease"]
            .as_str()
            .and_then(|key| self.leases.get_mut(key))
        {
            lease.offer(sessions, &mut frame)?;
        }
        let mut response = Vec::new();
        if !matches!(operation, "open" | "history") && frame["reset"] == true {
            response.push(json!({"kind": "terminal-output", "frame": frame}));
        }
        response.push(json!({"kind": "terminal-response", "id": id, "frame": frame}));
        Ok(response)
    }

    fn open(
        &mut self,
        sessions: &BTreeMap<u64, SessionState>,
        root: &Path,
        peer: &Peer<'_>,
        request: &Value,
    ) -> Result<Value> {
        let primary = read_id(request, "task").context("Invalid primary session")?;
        let session = match request["shell"].as_str() {
            None => primary,
            Some(shell) => pane_session(sessions, shell).context("Invalid split")?,
        };
        let state = scoped(sessions, root, primary, session)?;
        if peer.pass.role == DeviceKind::Phone {
            self.clear(&peer.pass.keys.device);
        }
        ensure!(self.leases.len() < 16, "Too many remote terminals are open");
        ensure!(
            !self.leases.values().any(|lease| lease.session == session),
            "Another paired view is using this terminal"
        );
        let mut random = [0; 16];
        getrandom::fill(&mut random)
            .map_err(|_| anyhow::anyhow!("Could not open terminal lease"))?;
        let id = URL_SAFE_NO_PAD.encode(random);
        let compressed = request["screenCompression"] == true;
        let frame = screen(state, &id, None, 0, compressed)?;
        self.leases.insert(
            id,
            Lease {
                review: None,
                peer: peer.pass.keys.device.clone(),
                connection: peer.connection.to_owned(),
                revision: peer.book.revision(),
                until: peer.now.saturating_add(LEASE),
                session,
                primary,
                sequence: 0,
                compressed,
            },
        );
        Ok(frame)
    }

    fn update(
        &mut self,
        sessions: &BTreeMap<u64, SessionState>,
        root: &Path,
        peer: &Peer<'_>,
        operation: &str,
        request: &Value,
    ) -> Result<Value> {
        let id = request["lease"]
            .as_str()
            .filter(|id| valid_id(id))
            .context("Invalid terminal lease")?;
        let lease = self
            .leases
            .get_mut(id)
            .filter(|lease| owns(lease, peer))
            .context("The terminal was disconnected.")?;
        let state = scoped(sessions, root, lease.primary, lease.session)?;
        // A stopped master stays visible beside its surviving shells, but it
        // cannot receive keys or be used to authorize any new CLI action.
        if operation == "sync" {
            ensure!(!state.process.ended(), "This agent session ended");
        }
        ensure!(operation != "yolo", "This terminal has no YOLO setting");
        if operation == "history" {
            let rows = request["rows"]
                .as_u64()
                .filter(|rows| *rows <= 50_000)
                .context("Invalid terminal history position")?;
            lease.until = peer.now.saturating_add(LEASE);
            return screen(state, id, None, rows as u32, lease.compressed);
        }
        let after = request["from"]
            .as_u64()
            .context("Invalid terminal position")?;
        let mut notice = None;
        if operation == "sync" {
            let input = request["input"]
                .as_str()
                .context("Invalid terminal input")?;
            let next = request["sequence"]
                .as_u64()
                .context("Invalid terminal input sequence")?;
            ensure!(
                next == lease.sequence.saturating_add(1),
                "Stale terminal input"
            );
            ensure!(state.owner.is_none(), "The terminal is in use on the host");
            ensure!(
                !input.is_empty() && input.len() <= INPUT_BYTES && !input.contains('\0'),
                "Invalid terminal input length"
            );
            // Advance before the delayed screen read. A lost response cannot repeat the keys.
            notice = state.process.send(input.as_bytes().to_vec())?;
            lease.sequence = next;
        } else {
            ensure!(
                matches!(operation, "watch" | "keep" | "read"),
                "Unknown terminal operation"
            );
        }
        lease.until = peer.now.saturating_add(LEASE);
        let mut frame = screen(state, id, Some(after), 0, lease.compressed)?;
        if let Some(note) = notice {
            frame["inputNotice"] = json!(note);
        }
        Ok(frame)
    }
}

/// Keep a stopped CLI visible until its last project shell closes. The
/// process table retains its exact record for as long as a shell needs it.
pub(super) fn retained_master(
    sessions: &BTreeMap<u64, SessionState>,
    master: &togle_session::Session,
) -> bool {
    master.cli.is_some()
        && master.agent_item()
        && sessions.values().any(|state| {
            state.pane_key.is_some()
                && state.process.session.shell_of(master)
                && !state.process.ended()
        })
}

pub(super) fn panes(
    sessions: &BTreeMap<u64, SessionState>,
    primary: u64,
) -> Vec<SharedTerminalPane> {
    let Some(master) = sessions.get(&primary) else {
        return Vec::new();
    };
    sessions
        .values()
        .filter_map(|state| {
            let key = state.pane_key.as_ref()?;
            let row = &state.process.session;
            (row.shell_of(&master.process.session) && !state.process.ended()).then(|| {
                SharedTerminalPane {
                    id: key.clone(),
                    label: row.label.clone().unwrap_or_else(|| "Project shell".into()),
                }
            })
        })
        .collect()
}

fn fresh(at: u64, now: u64) -> bool {
    now.saturating_sub(at) <= LEASE && at <= now.saturating_add(10_000)
}

fn owns(lease: &Lease, peer: &Peer<'_>) -> bool {
    lease.peer == peer.pass.keys.device && lease.connection == peer.connection
}

fn scoped<'a>(
    sessions: &'a BTreeMap<u64, SessionState>,
    root: &Path,
    primary: u64,
    session: u64,
) -> Result<&'a SessionState> {
    let parent = sessions
        .get(&primary)
        .context("This session has no open terminal")?;
    let pane = sessions.get(&session).ok_or(ClosedPane)?;
    ensure!(
        in_scope(&parent.process.session, root)
            && (primary == session || pane.process.session.shell_of(&parent.process.session)),
        "This terminal is outside the shared folder"
    );
    if pane.process.ended() {
        ensure!(
            primary == session && retained_master(sessions, &parent.process.session),
            ClosedPane
        );
    }
    Ok(pane)
}

fn screen(
    state: &SessionState,
    lease: &str,
    after: Option<u64>,
    rows_back: u32,
    compressed: bool,
) -> Result<Value> {
    let screen = state
        .process
        .screen(after, rows_back)?
        .context("This terminal has no screen")?;
    let revision = screen.revision;
    let Some(frame) = screen.frame else {
        return Ok(json!({"lease": lease, "data": "", "next": revision, "end": revision}));
    };
    let cols = frame.rows.first().map_or(0, Vec::len);
    let rows = frame.rows.len();
    ensure!(
        (2..=500).contains(&cols) && (2..=500).contains(&rows),
        "Invalid terminal size"
    );
    let viewport = ansi(frame)?;
    let mut response = json!({"lease": lease, "next": revision, "end": revision, "reset": true,
        "historyRows": screen.history_rows,
        "size": {"cols": cols, "rows": rows}});
    if viewport.len() <= 12_000 {
        response["data"] = json!(viewport);
    } else if compressed {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(viewport.as_bytes())?;
        let data = STANDARD.encode(encoder.finish()?);
        ensure!(data.len() <= 48_000, "This terminal screen is too large");
        response["data"] = json!(data);
        response["compressed"] = json!(true);
    } else {
        anyhow::bail!("Update this phone to display the terminal");
    }
    Ok(response)
}

fn valid_id(s: &str) -> bool {
    s.len() == 22
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

/// The host can reuse numeric session IDs after a restart. Issue a separate
/// opaque key for the lifetime of each child PTY and none for its parent.
pub fn pane_key() -> Result<String> {
    let mut key = [0u8; 16];
    getrandom::fill(&mut key).map_err(|_| anyhow::anyhow!("Cannot identify the new terminal"))?;
    Ok(format!("pane/{}", URL_SAFE_NO_PAD.encode(key)))
}

fn pane_session(sessions: &BTreeMap<u64, SessionState>, key: &str) -> Option<u64> {
    sessions
        .iter()
        .find_map(|(id, state)| (state.pane_key.as_deref() == Some(key)).then_some(*id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restarting_a_host_cannot_reassign_a_shell_tab() {
        let a = pane_key().unwrap();
        assert_ne!(a, pane_key().unwrap());
        assert_eq!(a.len(), 27);
    }
}
