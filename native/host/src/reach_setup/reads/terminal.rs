use super::{PeerBinding, Query, ReadReply, Reads};
use crate::reach_setup::files::Sending;
use anyhow::{Context, Result, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use flate2::read::DeflateDecoder;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::Read,
    time::{Duration, Instant},
};
use togle_native_reach::{CHANGES, LiveTerminal, Screens};
use togle_session::{
    INPUT_BYTES, PairedTerminalRequest, PairedTerminalScreen, PairedTerminalView, Reply,
    SharedTerminalPane, TerminalMarks, Wheel,
};

const LEASE_TIMEOUT: Duration = Duration::from_secs(24);
const MAX_SCREEN: usize = 384 * 1024;

pub(super) struct Operation {
    id: String,
    request: Value,
    pub pending: Pending,
}

#[derive(Clone)]
pub(super) enum Pending {
    Open {
        binding: PeerBinding,
        task: String,
    },
    Update {
        handle: u64,
        /// The rows that a page may be back, and the lines printed by then.
        history: Option<(u32, Option<u64>)>,
    },
    Close,
}

#[derive(Debug, Default)]
pub(super) struct Response {
    pub lease: String,
    pub revision: u64,
    pub screen: Option<PairedTerminalScreen>,
    pub agent_status: Option<togle_session::AgentStatus>,
    pub usage: Option<togle_session::Usage>,
    pub panes: Option<Vec<SharedTerminalPane>>,
    pub pane_token: Option<String>,
    pub master_ended: bool,
    pub pane_error: Option<String>,
    pub input_notice: Option<String>,
    pub input_refused: bool,
    pub added_pane: Option<String>,
    pub files: bool,
    pub can_fit: bool,
    /// This is a shell, and the host answers questions about it.
    pub shell_help: bool,
    /// The host sends each new screen by itself.
    pub live: bool,
    /// The number of the last keys that the host took.
    pub sequence: Option<u64>,
    /// The bytes of this window that the program had time to show.
    pub taken: Option<u64>,
    /// The host looked again for this receipt, and the newest screen here is
    /// still the one that it has.
    pub still: bool,
}

impl Response {
    /// Goes on with what came later. Nothing that a window has to know once
    /// gets lost.
    pub fn add(&mut self, later: Self) {
        let same = later.screen.is_none();
        let earlier = std::mem::replace(self, later);
        self.screen = self.screen.take().or(earlier.screen);
        self.agent_status = self.agent_status.or(earlier.agent_status);
        self.usage = self.usage.take().or(earlier.usage);
        if self.panes.is_none() {
            self.panes = earlier.panes;
            self.pane_token = earlier.pane_token;
            self.master_ended = earlier.master_ended;
        }
        self.pane_error = self.pane_error.take().or(earlier.pane_error);
        if earlier.input_refused && !self.input_refused {
            self.input_notice = earlier.input_notice;
        } else {
            self.input_notice = self.input_notice.take().or(earlier.input_notice);
        }
        self.input_refused |= earlier.input_refused;
        self.can_fit |= earlier.can_fit;
        self.added_pane = self.added_pane.take().or(earlier.added_pane);
        self.sequence = self.sequence.or(earlier.sequence);
        // The newest receipt can come without any pixels. The count for
        // the screen stays with it even when the two arrive out of order.
        self.still = same
            && match self.taken {
                Some(_) => self.still && self.taken >= earlier.taken,
                None => earlier.still,
            };
        self.taken = self.taken.max(earlier.taken);
    }

    fn view(self, handle: u64) -> Reply {
        // The window has not drawn a screen that goes with its receipt yet.
        let still = self.still && self.screen.is_none();
        Reply::PairedTerminal(PairedTerminalView {
            handle,
            screen: self.screen,
            agent_status: self.agent_status,
            usage: self.usage,
            panes: self.panes,
            pane_token: self.pane_token,
            master_ended: self.master_ended,
            pane_error: self.pane_error,
            input_notice: self.input_notice,
            input_refused: self.input_refused,
            added_pane: self.added_pane,
            files: self.files,
            can_fit: self.can_fit,
            shell_help: self.shell_help,
            live: self.live,
            taken: self.taken,
            still,
        })
    }
}

pub(super) struct Lease {
    client: u64,
    binding: PeerBinding,
    /// The agent session that this terminal belongs to.
    task: String,
    remote: String,
    revision: u64,
    sequence: u64,
    /// The polling viewer's latest grid, for its next write.
    size: Option<(u16, u16)>,
    busy: bool,
    /// The host sends its screens, so nobody waits for an answer.
    live: bool,
    /// When this computer last looked at the saved pairing.
    checked: Instant,
    expires: Instant,
}

impl Reads {
    pub(in crate::reach_setup) fn open_terminal(
        &mut self,
        client: u64,
        binding: PeerBinding,
        task: String,
        pane: Option<String>,
        live: bool,
        size: Option<(u16, u16)>,
    ) -> Result<Reply> {
        ensure!(
            (1..=200).contains(&task.len()) && !task.chars().any(char::is_control),
            "Invalid terminal session"
        );
        let mut request = json!({"op": "open", "task": task, "screenCompression": true,
            "live": live, "attempts": live});
        if live {
            // This computer puts each screen together from what changed.
            request["changes"] = json!(CHANGES);
        }
        if let Some((cols, rows)) = size {
            request["size"] = json!({"cols": cols, "rows": rows});
        }
        if let Some(pane) = pane {
            ensure!(valid_pane(&pane), "Invalid split");
            request["shell"] = json!(pane);
        }
        self.terminals
            .retain(|_, lease| lease.expires > Instant::now());
        ensure!(
            self.terminals.len() < 16,
            "Too many paired terminals are open"
        );
        let pending = Pending::Open {
            binding: binding.clone(),
            task,
        };
        let ticket = self.send_terminal(client, binding, request, pending)?;
        Ok(Reply::DeviceReadTicket(ticket))
    }

    pub(in crate::reach_setup) fn terminal_binding(
        &self,
        client: u64,
        handle: u64,
    ) -> Result<&PeerBinding> {
        self.terminals
            .get(&handle)
            .filter(|lease| lease.client == client && lease.expires > Instant::now())
            .map(|lease| &lease.binding)
            .context("The paired terminal disconnected")
    }

    /// Whether this terminal was checked a moment ago. Counts as a check.
    pub(in crate::reach_setup) fn checked_lately(&mut self, handle: u64) -> bool {
        let Some(lease) = self.terminals.get_mut(&handle).filter(|lease| lease.live) else {
            return false;
        };
        let lately = lease.checked.elapsed() < Duration::from_secs(1);
        if !lately {
            lease.checked = Instant::now();
        }
        lately
    }

    pub(in crate::reach_setup) fn terminal(
        &mut self,
        client: u64,
        handle: u64,
        request: PairedTerminalRequest,
    ) -> Result<Reply> {
        if matches!(request, PairedTerminalRequest::Close) {
            self.close_terminal(client, handle);
            return Ok(Reply::Ok);
        }
        let now = Instant::now();
        let lease = self
            .terminals
            .get_mut(&handle)
            .filter(|lease| lease.client == client && lease.expires > now)
            .context("The paired terminal disconnected")?;
        let request = match request {
            PairedTerminalRequest::Follow { size } => {
                ensure!(lease.live, "This terminal does not send its screens");
                lease.expires = now + LEASE_TIMEOUT;
                let taken = self.follows.take(&lease.remote, size, now);
                let (news, says) = match taken {
                    Ok(taken) => taken,
                    Err(error) => {
                        self.close_terminal(client, handle);
                        return Err(error);
                    }
                };
                if says {
                    self.signal.raise();
                }
                return Ok(news.map_or(Reply::DeviceReadPending, |news| news.view(handle)));
            }
            PairedTerminalRequest::Input { text, size } if lease.live => {
                ensure!(valid_input(&text), "Invalid terminal input");
                let fits = self.follows.type_at(&lease.remote, &text, size)?;
                self.signal.raise();
                return Ok(match fits {
                    true => Reply::Ok,
                    false => Reply::DeviceReadPending,
                });
            }
            request => request,
        };
        if let PairedTerminalRequest::Files { paths } = request {
            // The terminal goes on while the files are on their way.
            let sending = Sending::new(lease.task.clone(), &paths)?;
            let binding = lease.binding.clone();
            let remote = binding.remote.clone();
            let query = Query::Files(Box::new(sending));
            let ticket = self.enqueue(client, remote, query, Some(binding))?;
            return Ok(Reply::DeviceReadTicket(ticket));
        }
        if let PairedTerminalRequest::Shell { ask } = request {
            // The answer takes longer than a key, and the keys go on.
            let query = Query::Shell(super::shell::Question::new(&lease.remote, ask)?);
            let binding = lease.binding.clone();
            let remote = binding.remote.clone();
            let ticket = self.enqueue(client, remote, query, Some(binding))?;
            return Ok(Reply::DeviceReadTicket(ticket));
        }
        ensure!(!lease.busy, "Wait for the previous terminal request");
        if let Some(seen) = self.follows.seen(&lease.remote) {
            lease.revision = seen;
        }
        let mut history = None;
        let mut sequence = lease.sequence;
        let note = match request {
            PairedTerminalRequest::Read { size } => {
                // Older hosts resize the PTY on receiving a size, even if
                // the viewer is just reading. Keep this preference here.
                if size.is_some() {
                    lease.size = size;
                }
                json!({"op": "keep", "lease": lease.remote, "from": lease.revision})
            }
            PairedTerminalRequest::History {
                rows,
                printed,
                drawing,
            } => {
                ensure!(rows <= 50_000, "Invalid terminal history position");
                history = Some((rows, printed));
                let mut note = json!({"op": "history", "lease": lease.remote, "rows": rows});
                if let Some(printed) = printed {
                    note["printed"] = json!(printed);
                }
                if let Some(drawing) = drawing {
                    note["drawing"] = json!(drawing);
                }
                note
            }
            PairedTerminalRequest::ChangePane { token, close } => {
                ensure!(
                    valid_id(&token) && close.as_deref().is_none_or(valid_pane),
                    "Invalid terminal change"
                );
                let mut note = json!({"op": "change-pane", "lease":lease.remote, "from":lease.revision, "token":token});
                if let Some(id) = close {
                    note["close"] = json!(id);
                }
                note
            }
            PairedTerminalRequest::Input { text, size } => {
                ensure!(valid_input(&text), "Invalid terminal input");
                sequence = sequence.checked_add(1).context("Reopen the terminal")?;
                let mut note = json!({"op": "sync", "lease": lease.remote, "from": lease.revision, "sequence": sequence, "input": text});
                if let Some((cols, rows)) = size.or(lease.size)
                    && !Wheel::navigation_only(&text)
                {
                    note["size"] = json!({"cols": cols, "rows": rows});
                }
                note
            }
            PairedTerminalRequest::Fit { size: (cols, rows) } => {
                lease.size = Some((cols, rows));
                json!({
                    "op": "fit",
                    "lease": lease.remote,
                    "from": lease.revision,
                    "size": {"cols": cols, "rows": rows},
                })
            }
            PairedTerminalRequest::Files { .. }
            | PairedTerminalRequest::Shell { .. }
            | PairedTerminalRequest::Follow { .. }
            | PairedTerminalRequest::Close => {
                unreachable!("handled before polling")
            }
        };
        let binding = lease.binding.clone();
        let ticket =
            self.send_terminal(client, binding, note, Pending::Update { handle, history })?;
        let lease = self
            .terminals
            .get_mut(&handle)
            .expect("current paired terminal");
        lease.sequence = sequence;
        lease.busy = true;
        Ok(Reply::DeviceReadTicket(ticket))
    }

    fn send_terminal(
        &mut self,
        client: u64,
        binding: PeerBinding,
        request: Value,
        pending: Pending,
    ) -> Result<u64> {
        let operation = Operation {
            id: request_id()?,
            request,
            pending,
        };
        self.enqueue(
            client,
            binding.remote.clone(),
            Query::Terminal(operation),
            Some(binding),
        )
    }

    fn close_terminal(&mut self, client: u64, handle: u64) {
        if self
            .terminals
            .get(&handle)
            .is_some_and(|lease| lease.client == client)
            && let Some(lease) = self.terminals.remove(&handle)
        {
            if lease.live {
                // The last keys go there before the terminal closes.
                self.follows.close(&lease.remote);
                self.signal.raise();
                return;
            }
            let note = json!({"op": "close", "lease": lease.remote});
            if let Ok(ticket) = self.send_terminal(client, lease.binding, note, Pending::Close) {
                // Closing releases local access immediately. The remote lease also expires.
                self.tickets.remove(&ticket);
            }
        }
    }

    pub(super) fn close_client_terminals(&mut self, client: u64) {
        let handles: Vec<_> = self
            .terminals
            .iter()
            .filter_map(|(handle, lease)| (lease.client == client).then_some(*handle))
            .collect();
        for handle in handles {
            self.close_terminal(client, handle);
        }
    }

    pub(super) fn finish_terminal(
        &mut self,
        client: u64,
        ticket: u64,
        pending: Pending,
        result: Result<ReadReply>,
    ) -> Result<Reply> {
        let frame = || match result? {
            ReadReply::Terminal(frame) => Ok(*frame),
            _ => anyhow::bail!("Invalid terminal response"),
        };
        let expires = Instant::now() + LEASE_TIMEOUT;
        let (handle, response) = match pending {
            Pending::Open { binding, task } => {
                let response = frame()?;
                ensure!(
                    response.screen.is_some(),
                    "The paired host did not return a terminal screen"
                );
                self.terminals.insert(
                    ticket,
                    Lease {
                        client,
                        binding,
                        task,
                        remote: response.lease.clone(),
                        revision: response.revision,
                        sequence: 0,
                        size: None,
                        busy: false,
                        live: response.live,
                        checked: Instant::now(),
                        expires,
                    },
                );
                (ticket, response)
            }
            Pending::Update { handle, history } => {
                let updated = frame().and_then(|response| {
                    let lease = self
                        .terminals
                        .get_mut(&handle)
                        .filter(|lease| lease.client == client)
                        .context("The paired terminal disconnected")?;
                    ensure!(
                        response.lease == lease.remote,
                        "The paired terminal changed"
                    );
                    if let Some((rows, printed)) = history {
                        ensure!(
                            response.screen.as_ref().is_some_and(|screen| {
                                let printed = printed.unwrap_or(screen.scrolled);
                                let more = screen.scrolled.saturating_sub(printed);
                                u64::from(screen.history) <= u64::from(rows).saturating_add(more)
                            }),
                            "Terminal history is unavailable"
                        );
                    } else {
                        ensure!(
                            response.revision >= lease.revision,
                            "The paired terminal went back to an earlier screen"
                        );
                        lease.revision = response.revision;
                    }
                    lease.busy = false;
                    lease.expires = expires;
                    Ok(response)
                });
                if updated.is_err() {
                    self.close_terminal(client, handle);
                }
                (handle, updated?)
            }
            Pending::Close => return Ok(Reply::Ok),
        };
        Ok(response.view(handle))
    }
}

impl Operation {
    pub fn note(&self, at: u64) -> Value {
        json!({"kind": "terminal-request", "id": self.id, "at": at, "request": self.request})
    }

    /// The terminal at its first screen, if this answer opens one that
    /// sends its screens by itself.
    pub fn follows(&self, note: &Value, now: Instant) -> Option<(PeerBinding, LiveTerminal)> {
        let Pending::Open { binding, .. } = &self.pending else {
            return None;
        };
        let frame = &note["frame"];
        let ours = note["kind"] == "terminal-response" && note["id"] == self.id;
        let lease = frame["lease"].as_str().filter(|lease| valid_id(lease))?;
        if !ours || !note["error"].is_null() || frame["live"] != true {
            return None;
        }
        let seen = frame["next"].as_u64()?;
        let live = LiveTerminal::new(lease.to_owned(), seen, frame["attempts"] == true, now);
        let screens = Screens::opened(frame).ok()?.1;
        Some((binding.clone(), live.with_screens(screens)))
    }

    pub fn receive(&self, note: &Value) -> Option<Result<Response>> {
        (note["kind"] == "terminal-response" && note["id"] == self.id).then(|| {
            if let Some(message) = note["error"].as_str() {
                anyhow::bail!("{}", message.chars().take(240).collect::<String>());
            }
            if matches!(self.pending, Pending::Close) {
                anyhow::bail!("The terminal closed");
            }
            response(&Screens::opened(&note["frame"])?.0)
        })
    }
}

pub(super) fn request_id() -> Result<String> {
    let mut random = [0; 16];
    getrandom::fill(&mut random)
        .map_err(|_| anyhow::anyhow!("Could not prepare the terminal request"))?;
    Ok(URL_SAFE_NO_PAD.encode(random))
}

fn valid_input(text: &str) -> bool {
    !text.is_empty() && text.len() <= INPUT_BYTES && !text.contains('\0')
}

pub(super) fn response(frame: &Value) -> Result<Response> {
    let lease = frame["lease"]
        .as_str()
        .filter(|lease| valid_id(lease))
        .context("Invalid paired terminal lease")?;
    let revision = frame["next"]
        .as_u64()
        .filter(|revision| Some(*revision) == frame["end"].as_u64())
        .context("Invalid terminal revision")?;
    let data = frame["data"].as_str().context("Invalid terminal output")?;
    let taken = frame["taken"].as_u64();
    let screen = if frame["reset"] == true {
        // This is only what changed, and nobody put the screen together.
        ensure!(frame["rows"].is_null(), "Invalid terminal output");
        let dimension = |field| {
            frame["size"][field]
                .as_u64()
                .filter(|size| (2..=500).contains(size))
                .map(|size| size as u16)
                .context("Invalid terminal dimensions")
        };
        let history = frame["historyRows"]
            .as_u64()
            .filter(|rows| *rows <= 50_000)
            .context("Invalid terminal history position")? as u32;
        let ansi = if frame["compressed"] == true {
            ensure!(data.len() <= 48_000, "The terminal screen is too large");
            let compressed = STANDARD.decode(data)?;
            let mut ansi = String::new();
            DeflateDecoder::new(compressed.as_slice())
                .take((MAX_SCREEN + 1) as u64)
                .read_to_string(&mut ansi)?;
            ensure!(ansi.len() <= MAX_SCREEN, "The terminal screen is too large");
            ansi
        } else {
            ensure!(data.len() <= MAX_SCREEN, "The terminal screen is too large");
            data.into()
        };
        Some(PairedTerminalScreen {
            cols: dimension("cols")?,
            rows: dimension("rows")?,
            history,
            taken,
            scrolled: frame["scrolled"].as_u64().unwrap_or_default(),
            kept: frame["kept"].as_u64(),
            wheel: Wheel::deserialize(&frame["wheel"]).unwrap_or_default(),
            drawing: frame["drawing"].as_u64(),
            clicks: Option::deserialize(&frame["clicks"]).unwrap_or_default(),
            fills: frame["fills"] == true,
            ansi,
            marks: marks(frame),
        })
    } else {
        ensure!(
            data.is_empty(),
            "The paired host sent unsupported terminal output"
        );
        None
    };
    let panes: Option<Vec<_>> = frame["desktopPanes"].as_array().map(|panes| {
        panes
            .iter()
            .filter_map(|value| {
                let id = value["id"].as_str().filter(|id| valid_pane(id))?.to_owned();
                let label = value["label"].as_str()?.chars().take(80).collect();
                Some(SharedTerminalPane { id, label })
            })
            .take(togle_session::MAX_TERMINAL_PANES - 1)
            .collect()
    });
    let offer: Option<togle_session::PaneOffer> =
        serde_json::from_value(frame["paneOffer"].clone())?;
    let offer = offer.filter(|offer| offer.valid() && panes.as_ref() == Some(&offer.panes));
    let master_ended = offer.as_ref().is_some_and(|offer| offer.master_ended);
    let pane_token = offer.map(|offer| offer.token);
    let added_pane = frame["addedPane"]
        .as_str()
        .filter(|id| panes.iter().flatten().any(|p| p.id == *id))
        .map(str::to_owned);
    let pane_error = frame["paneError"]
        .as_str()
        .map(|text| text.chars().take(180).collect());
    Ok(Response {
        master_ended,
        agent_status: togle_session::AgentStatus::deserialize(&frame["agentStatus"]).ok(),
        usage: serde_json::from_value(frame["usage"].clone()).ok(),
        pane_token,
        pane_error,
        input_notice: frame["inputNotice"]
            .as_str()
            .map(|text| text.chars().take(180).collect()),
        input_refused: false,
        added_pane,
        lease: lease.into(),
        revision,
        screen,
        panes,
        files: frame["files"] == true,
        can_fit: frame["canFit"] == true,
        shell_help: frame["shellHelp"] == true,
        live: frame["live"] == true,
        sequence: frame["sequence"].as_u64(),
        taken,
        still: false,
    })
}

/// Links and wrapped rows only help. A strange one is left out.
fn marks(frame: &Value) -> TerminalMarks {
    let mut marks = TerminalMarks {
        links: serde_json::from_value(frame["links"].clone()).unwrap_or_default(),
        wrapped: serde_json::from_value(frame["wrapped"].clone()).unwrap_or_default(),
    };
    marks.links.truncate(200);
    marks.links.retain(|link| link.url.len() <= 2048);
    marks.wrapped.truncate(500);
    marks
}

fn valid_id(id: &str) -> bool {
    id.len() == 22
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

fn valid_pane(id: &str) -> bool {
    id.strip_prefix("pane/").is_some_and(valid_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::AgentStatus;

    fn frame() -> Value {
        json!({"lease":"0123456789abcdefghijkL", "next":17, "end":17, "data":"", "live":true})
    }

    #[test]
    fn status_changes_without_screen_output_are_delivered_in_order() {
        let mut packet = frame();
        packet["agentStatus"] = json!("working");
        let mut combined = response(&packet).unwrap();
        assert!(combined.screen.is_none());
        packet["agentStatus"] = json!("waiting");
        combined.add(response(&packet).unwrap());
        assert_eq!(combined.agent_status, Some(AgentStatus::Waiting));
        packet["agentStatus"] = json!("ready");
        combined.add(response(&packet).unwrap());
        combined.add(response(&frame()).unwrap());
        let Reply::PairedTerminal(shown) = combined.view(99) else {
            panic!()
        };
        assert_eq!(shown.agent_status, Some(AgentStatus::Ready));
        assert_eq!(shown.handle, 99);
        assert!(shown.screen.is_none());
        assert!(shown.panes.is_none() && !shown.files && !shown.shell_help);
        packet["shellHelp"] = json!(true);
        assert!(response(&packet).unwrap().shell_help);
    }

    fn opening() -> Operation {
        let binding = PeerBinding {
            account: "account".into(),
            owner: "owner".into(),
            local: "local".into(),
            local_membership: 1,
            remote: "remote".into(),
            remote_membership: 1,
        };
        Operation {
            id: "open".into(),
            request: Value::Null,
            pending: Pending::Open {
                binding,
                task: "7".into(),
            },
        }
    }

    /// The messages that version 5506ef3b sends for a plain shell.
    const EARLIER: [&str; 2] = [
        r#"{"attempts":true,"data":"\u001b[0m\u001b[?25l\u001b[2J\u001b[1;1H\u001b[0m$\u001b[0m\u001b[1;3H\u001b[?25h\u001b[1 q","end":3,"historyRows":0,"kept":0,"lease":"llllllllllllllllllllll","live":true,"next":3,"reset":true,"scrolled":0,"shellHelp":true,"size":{"cols":80,"rows":31},"wheel":"history"}"#,
        r#"{"compressed":true,"data":"fdQ7CsJQFIThhdzmLCEz17ywsBW3kEowkkBM8IHr98bppzpw+KuvmDRUjzScWC9p4CUNOOKcyi8iENdY5nWM7R6fqZzlFt/x9Z63tbSlKw1dk9Vk1xzUHFxTq6ld06hpXNOqaV3Tqelc06vpXYPqH6Gy0a5doK00RA1LDVnDWkPYsNiQNqw2xA3LDXnDekPgsOCQOKw4JU4rTonTilPitOKUOK04JU4rTonTilPitOKUOK04JU4rTonTimeJZyu+z0vWqpSVmcrCxPMH","end":9,"historyRows":0,"kept":0,"lease":"llllllllllllllllllllll","live":true,"next":9,"reset":true,"scrolled":0,"sequence":1,"shellHelp":true,"size":{"cols":80,"rows":31},"taken":1,"wheel":"history"}"#,
    ];

    #[test]
    fn keyboard_measurements_are_optional_on_either_version_of_the_local_host() -> Result<()> {
        #[derive(serde::Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case")]
        enum OlderRequest {
            Input { text: String },
        }
        let old = json!({"kind":"input", "text":"hello"});
        let request: PairedTerminalRequest = serde_json::from_value(old.clone())?;
        assert_eq!(serde_json::to_value(&request)?, old);
        let PairedTerminalRequest::Input { text, size: None } = request else {
            panic!("an older viewer sends ordinary keys")
        };
        let new = serde_json::to_value(PairedTerminalRequest::Input {
            text,
            size: Some((102, 31)),
        })?;
        assert_eq!(new["size"], json!([102, 31]));
        let OlderRequest::Input { text } = serde_json::from_value(new)?;
        assert_eq!(text, "hello");
        Ok(())
    }

    #[test]
    fn polling_a_legacy_host_keeps_the_grid_local_until_typing() -> Result<()> {
        if std::env::var_os("TOGLE_NATIVE_HEADLESS").is_some() {
            return Ok(());
        }
        let mut reads = Reads::new(Default::default());
        let (sent, _) = reads.take().unwrap();
        let mut pending = opening().pending;
        let Pending::Open { binding, .. } = &mut pending else {
            unreachable!()
        };
        binding.remote = "r".repeat(22);
        let mut first: Value = serde_json::from_str(EARLIER[0])?;
        first["live"] = json!(false);
        let answer = || Ok(ReadReply::Terminal(Box::new(response(&first)?)));
        reads.finish_terminal(1, 42, pending, answer())?;
        let mut post = |request| -> Result<Value> {
            reads.terminal(1, 42, request)?;
            let Query::Terminal(out) = sent.try_recv()?.query else {
                unreachable!()
            };
            reads.finish_terminal(1, 42, out.pending, answer())?;
            Ok(out.request)
        };
        for cols in [100, 120] {
            let keep = post(PairedTerminalRequest::Read {
                size: Some((cols, 32)),
            })?;
            assert_eq!(keep["op"], "keep");
            assert!(keep.get("size").is_none());
        }
        let input = |text: &str| PairedTerminalRequest::Input {
            text: text.into(),
            size: None,
        };
        assert!(post(input("\x1b[<64;5;10M"))?.get("size").is_none());
        for key in ["a", "\r"] {
            let sync = post(input(key))?;
            assert_eq!(sync["op"], "sync");
            assert_eq!(sync["size"], json!({"cols":120,"rows":32}));
        }
        let sized = post(PairedTerminalRequest::Input {
            text: "y".into(),
            size: Some((111, 42)),
        })?;
        assert_eq!(sized["size"], json!({"cols":111,"rows":42}));
        Ok(())
    }

    #[test]
    fn an_earlier_computer_shows_its_screens_as_before() {
        let now = Instant::now();
        let [first, next] = EARLIER.map(|frame| serde_json::from_str::<Value>(frame).unwrap());
        let note = json!({"kind": "terminal-response", "id": "open", "frame": first});
        let (_, mut live) = opening().follows(&note, now).unwrap();
        let opened = opening().receive(&note).unwrap().unwrap();
        assert!(opened.live && opened.shell_help);
        assert_eq!(first["data"], opened.screen.unwrap().ansi);
        let shown = response(&live.rebuilt(&next, now).unwrap()).unwrap();
        assert_eq!((shown.revision, shown.taken), (9, Some(1)));
        let shown = shown.screen.unwrap();
        assert_eq!((shown.cols, shown.rows), (80, 31));
        assert_eq!(shown.ansi.matches("a line of the old version").count(), 30);
        live.came(Some(9), Some(1), now);
        let request = live
            .due(now + Duration::from_secs(1))
            .unwrap()
            .unwrap()
            .request;
        assert_eq!(
            (&request["from"], &request["whole"]),
            (&json!(9), &Value::Null)
        );
    }

    #[test]
    fn the_first_screen_is_one_that_the_host_can_build_on() {
        use togle_native_reach::{Rows, Sent, Shown};
        let now = Instant::now();
        let mut host = Sent::default();
        let mut shows = |number, words: &str| {
            let rows = ["A long greeting for everyone", words].map(str::to_owned);
            let shown = Shown {
                number,
                scrolled: 0,
                rows: Rows::new(80, rows.into(), String::new()),
                marks: TerminalMarks::default(),
            };
            let (rows, text) = host.next(&shown);
            let whole = shown.rows.text();
            host.keep(shown);
            host.confirmed(number);
            let mut frame = frame();
            for (name, value) in [
                ("rows", rows),
                ("data", json!(text)),
                ("next", json!(number)),
                ("end", json!(number)),
                ("reset", json!(true)),
                ("historyRows", json!(0)),
                ("size", json!({"cols": 80, "rows": 2})),
                ("changes", json!(CHANGES)),
            ] {
                frame[name] = value;
            }
            (frame, whole)
        };
        let (first, whole) = shows(1, "$ ");
        let mut note = json!({"kind": "terminal-response", "id": "open", "frame": first});
        let (_, mut live) = opening().follows(&note, now).unwrap();
        let opened = opening().receive(&note).unwrap().unwrap();
        assert_eq!(opened.screen.unwrap().ansi, whole);
        let (change, whole) = shows(2, "$ l");
        assert_eq!(change["rows"]["base"], 1);
        let shown = response(&live.rebuilt(&change, now).unwrap()).unwrap();
        assert_eq!(shown.screen.unwrap().ansi, whole);
        assert!(response(&change).is_err());
        // A first screen with a mistake opens nothing.
        note["frame"]["rows"]["sum"] = json!("");
        assert!(opening().follows(&note, now).is_none());
        assert!(opening().receive(&note).unwrap().is_err());
    }

    #[test]
    fn a_legacy_view_only_has_a_receipt_and_new_views_keep_both_counts() {
        let old = json!({"handle":7,"taken":1,
            "screen":{"cols":20,"rows":4,"history":0,"ansi":"before Enter"}});
        let view: PairedTerminalView = serde_json::from_value(old).unwrap();
        assert_eq!(view.taken, Some(1));
        assert_eq!(view.screen.unwrap().taken, None);

        let mut packet = frame();
        packet["reset"] = json!(true);
        packet["size"] = json!({"cols":20,"rows":4});
        packet["historyRows"] = json!(0);
        packet["taken"] = json!(0);
        let mut combined = response(&packet).unwrap();
        let mut receipt = frame();
        receipt["taken"] = json!(1);
        combined.add(response(&receipt).unwrap());
        let Reply::PairedTerminal(view) = combined.view(7) else {
            panic!()
        };
        let wire = json!(view);
        assert_eq!(wire["taken"], 1);
        assert_eq!(wire["screen"]["taken"], 0);
        let view: PairedTerminalView = serde_json::from_value(wire).unwrap();
        assert_eq!(view.taken, Some(1));
        assert!(!view.still);
        assert_eq!(view.screen.unwrap().taken, Some(0));
    }

    #[test]
    fn a_screen_that_still_stands_is_only_said_without_a_newer_one() {
        let mut packet = frame();
        packet["taken"] = json!(3);
        let receipt = |still| Response {
            still,
            ..response(&packet).unwrap()
        };
        let view = |news: Response| match news.view(7) {
            Reply::PairedTerminal(view) => (view.still, view.taken, view.screen.is_some()),
            _ => panic!(),
        };
        // A status after the receipt changes nothing about it.
        let mut news = receipt(true);
        news.add(response(&frame()).unwrap());
        assert_eq!(view(news), (true, Some(3), false));
        // A later count that says nothing about the screen does.
        let mut news = receipt(true);
        news.add(receipt(false));
        assert_eq!(view(news), (false, Some(3), false));
        let mut drawn = packet.clone();
        drawn["reset"] = json!(true);
        drawn["size"] = json!({"cols":20,"rows":4});
        drawn["historyRows"] = json!(0);
        for screen_first in [true, false] {
            let mut pair = [response(&drawn).unwrap(), receipt(true)];
            if !screen_first {
                pair.reverse();
            }
            let [mut news, later] = pair;
            news.add(later);
            assert_eq!(view(news), (false, Some(3), true));
        }
    }

    #[test]
    fn old_and_future_hosts_can_still_send_their_terminal() {
        let mut packet = frame();
        assert!(response(&packet).unwrap().agent_status.is_none());
        for value in [
            json!("new-status"),
            json!(true),
            json!({"working":true}),
            Value::Null,
        ] {
            packet["agentStatus"] = value;
            assert!(response(&packet).unwrap().agent_status.is_none());
        }
    }
}
