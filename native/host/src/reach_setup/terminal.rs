use super::reports::{Peer, in_scope, read_id};
use crate::codex::{Codex, RemoteYolo};
use crate::server::SessionState;
use anyhow::{Context, Result, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use flate2::{Compression, write::DeflateEncoder};
use serde_json::{Value, json};
use std::sync::Arc;
use std::{collections::BTreeMap, fmt::Write as _, io::Write as _, path::Path};
use togle_native_reach::DeviceKind;
use togle_session::{Frame, INPUT_BYTES, Rgb, SharedTerminalPane};
use unicode_width::UnicodeWidthStr;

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

pub struct TerminalAccess<'a> {
    pub input: bool,
    pub yolo: bool,
    pub agents: &'a BTreeMap<u64, Codex>,
}

struct Lease {
    peer: String,
    connection: String,
    revision: u64,
    until: u64,
    session: u64,
    primary: u64,
    sequence: u64,
    compressed: bool,
    yolo: Option<Arc<RemoteYolo>>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(yolo) = &self.yolo {
            yolo.sustain(false);
        }
    }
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

    pub fn release_yolo(&mut self, session: u64) {
        for lease in self
            .leases
            .values_mut()
            .filter(|lease| lease.session == session)
        {
            if let Some(grant) = lease.yolo.take() {
                grant.sustain(false);
            }
        }
    }

    pub fn requested_primary(note: &Value, now: u64) -> Option<u64> {
        let id = note["id"].as_str()?;
        let at = note["at"].as_u64()?;
        let request = &note["request"];
        (valid_id(id) && fresh(at, now) && request["op"] == "open" && request["shell"].is_null())
            .then(|| read_id(request, "task"))
            .flatten()
    }

    pub fn request(
        &mut self,
        sessions: &BTreeMap<u64, SessionState>,
        root: &Path,
        peer: &Peer<'_>,
        access: TerminalAccess<'_>,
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
        if !access.input || !fresh(at, peer.now) {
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
            self.update(sessions, root, peer, operation, request, &access)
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
        if access.yolo
            && let Some(lease) = frame["lease"].as_str().and_then(|key| self.leases.get(key))
            && lease.session == lease.primary
            && let Some(agent) = access.agents.get(&lease.session)
        {
            let (state, controlled) = agent.remote_yolo_status(lease.yolo.as_ref());
            frame["nativeYolo"] = json!({"state": state, "controlled": controlled});
        }
        if peer.pass.role == DeviceKind::Computer
            && let Some(lease) = frame["lease"].as_str().and_then(|key| self.leases.get(key))
            && lease.session == lease.primary
        {
            frame["desktopPanes"] = json!(panes(sessions, lease.primary));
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
            Some(shell) => pane_session(shell).context("Invalid split")?,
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
                peer: peer.pass.keys.device.clone(),
                connection: peer.connection.to_owned(),
                revision: peer.book.revision(),
                until: peer.now.saturating_add(LEASE),
                session,
                primary,
                sequence: 0,
                compressed,
                yolo: None,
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
        access: &TerminalAccess<'_>,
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
        if operation == "yolo" {
            ensure!(
                access.yolo && lease.session == lease.primary && state.owner.is_none(),
                "This phone cannot control YOLO for that session"
            );
            let agent = access
                .agents
                .get(&lease.session)
                .context("This terminal has no YOLO setting")?;
            let enabled = request["enabled"]
                .as_bool()
                .context("Missing YOLO decision")?;
            let version = request["version"]
                .as_u64()
                .context("Missing YOLO version")?;
            lease.yolo = agent.set_remote_yolo(lease.yolo.as_ref(), enabled, version)?;
        } else if let Some(yolo) = &lease.yolo {
            yolo.sustain(access.yolo && request["keepYolo"] == true);
        }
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
            state.process.send(input.as_bytes().to_vec())?;
            lease.sequence = next;
        } else {
            ensure!(
                matches!(operation, "watch" | "keep" | "read" | "yolo"),
                "Unknown terminal operation"
            );
        }
        lease.until = peer.now.saturating_add(LEASE);
        screen(state, id, Some(after), 0, lease.compressed)
    }
}

pub(super) fn panes(
    sessions: &BTreeMap<u64, SessionState>,
    primary: u64,
) -> Vec<SharedTerminalPane> {
    sessions
        .iter()
        .filter_map(|(id, state)| {
            let row = &state.process.session;
            (row.parent == Some(primary) && !state.process.ended()).then(|| SharedTerminalPane {
                id: pane_key(*id),
                label: row.label.clone().unwrap_or_else(|| "Project shell".into()),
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
            && (primary == session
                || (pane.process.session.parent == Some(primary)
                    && pane.process.session.folder == parent.process.session.folder)),
        "This terminal is outside the shared folder"
    );
    ensure!(!pane.process.ended(), ClosedPane);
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

fn ansi(frame: Frame) -> Result<String> {
    let mut text = String::from("\x1b[0m\x1b[?25l\x1b[2J");
    let mut previous = None;
    for (row, cells) in frame.rows.into_iter().enumerate() {
        write!(text, "\x1b[{};1H", row + 1)?;
        let mut skip = 0usize;
        for cell in cells {
            if skip > 0 && cell.text.is_empty() {
                skip -= 1;
                continue;
            }
            let color = (cell.foreground, cell.background);
            if previous != Some(color) {
                let (Rgb(r, g, b), Rgb(br, bg, bb)) = color;
                write!(text, "\x1b[38;2;{r};{g};{b};48;2;{br};{bg};{bb}m")?;
                previous = Some(color);
            }
            let glyph: String = cell.text.chars().filter(|ch| !ch.is_control()).collect();
            if glyph.is_empty() {
                text.push(' ');
                skip = 0;
            } else {
                text.push_str(&glyph);
                skip = glyph.width().saturating_sub(1);
            }
            ensure!(
                text.len() <= 384 * 1024,
                "This terminal screen is too large"
            );
        }
    }
    text.push_str("\x1b[0m");
    if let Some((x, y)) = frame.cursor {
        write!(
            text,
            "\x1b[{};{}H\x1b[?25h",
            u32::from(y) + 1,
            u32::from(x) + 1
        )?;
    }
    Ok(text)
}

fn valid_id(s: &str) -> bool {
    s.len() == 22
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

pub fn pane_key(id: u64) -> String {
    format!(
        "pane/{}",
        URL_SAFE_NO_PAD.encode(u128::from(id).to_be_bytes())
    )
}

fn pane_session(id: &str) -> Option<u64> {
    let raw: [u8; 16] = URL_SAFE_NO_PAD
        .decode(id.strip_prefix("pane/")?)
        .ok()?
        .try_into()
        .ok()?;
    u64::try_from(u128::from_be_bytes(raw)).ok()
}
