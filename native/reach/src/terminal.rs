use crate::{
    DeviceReader,
    reader::{now, random_id},
};
use anyhow::{Context, Result, bail, ensure};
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

const MAX_OUTPUT: usize = 384 * 1024;

#[derive(Debug)]
pub struct ClosedPane;

impl std::fmt::Display for ClosedPane {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("This terminal closed")
    }
}

impl std::error::Error for ClosedPane {}

#[derive(Deserialize)]
struct Frame {
    #[serde(rename = "paneOffer")]
    panes: Option<togle_session::PaneOffer>,
    #[serde(rename = "addedPane")]
    added: Option<String>,
    #[serde(rename = "paneError")]
    pane_error: Option<String>,
    #[serde(rename = "inputNotice")]
    input_notice: Option<String>,
    lease: String,
    data: String,
    next: u64,
    end: u64,
    #[serde(default)]
    reset: bool,
    #[serde(default)]
    compressed: bool,
    size: Option<Size>,
    #[serde(rename = "historyRows", default)]
    history_rows: u32,
    #[serde(rename = "nativeYolo")]
    yolo: Option<TerminalYolo>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct TerminalYolo {
    state: YoloState,
    pub controlled: bool,
}

impl TerminalYolo {
    pub fn enabled(self) -> bool {
        self.state.enabled
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
struct YoloState {
    enabled: bool,
    version: u64,
}

#[derive(Deserialize)]
struct Size {
    cols: u16,
    rows: u16,
}

pub struct TerminalUpdate {
    pub bytes: Vec<u8>,
    pub size: Option<(u16, u16)>,
    pub reset: bool,
}

pub struct TerminalStream {
    input_notice: Option<String>,
    panes: Option<togle_session::PaneOffer>,
    reader: DeviceReader,
    lease: String,
    next: u64,
    sequence: u64,
    yolo: Option<TerminalYolo>,
    visible: bool,
}

impl TerminalStream {
    pub fn open(
        mut reader: DeviceReader,
        task: &str,
        pane: Option<&str>,
        cols: u16,
        rows: u16,
    ) -> Result<(Self, Vec<TerminalUpdate>)> {
        let open = open_frame(&mut reader, task, pane, cols, rows)?;
        let mut stream = Self {
            panes: None,
            reader,
            lease: String::new(),
            next: 0,
            sequence: 0,
            yolo: None,
            visible: false,
            input_notice: None,
        };
        let updates = stream.install(open)?;
        Ok((stream, updates))
    }

    pub fn select(
        &mut self,
        task: &str,
        pane: Option<&str>,
        cols: u16,
        rows: u16,
    ) -> Result<Vec<TerminalUpdate>> {
        self.close();
        let open = open_frame(&mut self.reader, task, pane, cols, rows)?;
        self.install(open)
    }

    fn install(&mut self, open: Frame) -> Result<Vec<TerminalUpdate>> {
        self.panes = open.panes.clone().filter(togle_session::PaneOffer::valid);
        self.lease = open.lease.clone();
        self.next = 0;
        self.sequence = 0;
        self.yolo = open.yolo;
        let mut updates = Vec::new();
        self.apply(open, &mut updates)?;
        updates
            .extend(self.request(json!({"op": "watch", "lease": self.lease, "from": self.next}))?);
        Ok(updates)
    }

    pub fn read(&mut self) -> Result<Vec<TerminalUpdate>> {
        self.request(json!({"op": "keep", "lease": self.lease, "from": self.next}))
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    pub fn yolo(&self) -> Option<TerminalYolo> {
        self.yolo
    }

    pub fn panes(&self) -> Option<&togle_session::PaneOffer> {
        self.panes.as_ref()
    }

    /// The lease determines the agent. Closing the selected extra pane
    /// returns ClosedPane, just like typing exit in that shell.
    pub fn change_pane(
        &mut self,
        token: &str,
        close: Option<&str>,
    ) -> Result<(Vec<TerminalUpdate>, Option<String>)> {
        ensure!(
            self.visible
                && self
                    .panes
                    .as_ref()
                    .is_some_and(|offer| offer.allows(token, close)),
            "Check the open terminals before trying again."
        );
        let mut request = json!({"op":"change-pane", "lease":self.lease, "from":self.next,
            "token":token, "keepYolo":self.visible});
        if let Some(id) = close {
            request["close"] = json!(id);
        }
        self.panes = None;
        let (frame, output) = exchange(&mut self.reader, request)?;
        if let Some(error) = &frame.pane_error {
            bail!("{}", error.chars().take(180).collect::<String>());
        }
        let added = frame.added.clone();
        let updates = self.accept(frame, output)?;
        if close.is_none() {
            ensure!(
                self.panes()
                    .is_some_and(|offer| offer.panes.iter().any(|p| Some(&p.id) == added.as_ref())),
                "Check the open terminals before adding another."
            );
        }
        Ok((updates, added))
    }

    pub fn set_yolo(
        &mut self,
        enabled: bool,
        reviewed: TerminalYolo,
    ) -> Result<Vec<TerminalUpdate>> {
        ensure!(
            self.visible && self.yolo == Some(reviewed),
            "Review the current YOLO setting first"
        );
        ensure!(
            reviewed.controlled || !reviewed.enabled(),
            "YOLO is controlled by a different window"
        );
        self.request(json!({"op":"yolo", "lease":self.lease, "from":self.next,
            "enabled":enabled, "version":reviewed.state.version}))
    }

    pub fn connection(&mut self) -> &mut DeviceReader {
        &mut self.reader
    }

    pub fn history(&mut self, rows: u32) -> Result<(TerminalUpdate, u32)> {
        ensure!(rows <= 50_000, "Invalid terminal history position");
        let (frame, _) = exchange(
            &mut self.reader,
            json!({"op": "history", "lease": self.lease, "rows": rows, "keepYolo": self.visible}),
        )?;
        ensure!(
            frame.lease == self.lease && frame.reset && frame.history_rows <= rows,
            "Terminal history is unavailable"
        );
        let actual = frame.history_rows;
        self.yolo = frame.yolo;
        self.panes = frame.panes.clone().filter(togle_session::PaneOffer::valid);
        let (size, bytes) = reset_frame(&frame)?;
        Ok((
            TerminalUpdate {
                bytes,
                size,
                reset: true,
            },
            actual,
        ))
    }

    pub fn input_notice(&self) -> Option<&str> {
        self.input_notice.as_deref()
    }

    pub fn input(&mut self, text: &str) -> Result<Vec<TerminalUpdate>> {
        ensure!(
            !text.is_empty() && text.len() <= 4096,
            "Invalid terminal input"
        );
        self.sequence = self
            .sequence
            .checked_add(1)
            .context("Reopen the terminal")?;
        self.request(json!({"op": "sync", "lease": self.lease, "from": self.next,
            "sequence": self.sequence, "input": text}))
            .context(
                "The terminal did not confirm those keys. Check its screen before typing again.",
            )
    }

    pub fn close(&mut self) {
        let Ok(n) = random_id::<16>() else { return };
        let Ok(at) = now() else { return };
        let _ = self.reader.send(
            &json!({"kind": "terminal-request", "id": URL_SAFE_NO_PAD.encode(n), "at": at,
            "request": {"op": "close", "lease": self.lease}}),
        );
    }

    fn request(&mut self, mut request: Value) -> Result<Vec<TerminalUpdate>> {
        request["keepYolo"] = json!(self.visible);
        let (response, output) = exchange(&mut self.reader, request)?;
        self.accept(response, output)
    }

    fn accept(&mut self, response: Frame, output: Vec<Frame>) -> Result<Vec<TerminalUpdate>> {
        ensure!(
            response.lease == self.lease && response.next <= response.end,
            "Invalid terminal response"
        );
        self.yolo = response.yolo;
        self.input_notice = response
            .input_notice
            .as_ref()
            .map(|text| text.chars().take(180).collect());
        self.panes = response
            .panes
            .clone()
            .filter(togle_session::PaneOffer::valid);
        let mut updates = Vec::new();
        for frame in output {
            if frame.lease == self.lease {
                self.apply(frame, &mut updates)?;
            }
        }
        if updates.is_empty() || response.next > self.next {
            self.apply(response, &mut updates)?;
        }
        Ok(updates)
    }

    fn apply(&mut self, frame: Frame, updates: &mut Vec<TerminalUpdate>) -> Result<()> {
        ensure!(
            frame.lease == self.lease && frame.next <= frame.end,
            "Invalid terminal response"
        );
        if frame.next < self.next || (!frame.reset && frame.next == self.next) {
            return Ok(());
        }
        let (size, bytes) = if frame.reset {
            reset_frame(&frame)?
        } else {
            ensure!(
                frame.data.len() <= 48_000 && !frame.compressed,
                "Invalid terminal output"
            );
            let units: Vec<_> = frame.data.encode_utf16().collect();
            let start = frame
                .next
                .checked_sub(units.len() as u64)
                .context("Invalid terminal position")?;
            ensure!(
                start <= self.next,
                "Terminal output fell behind. Reopen Terminal."
            );
            let offset = usize::try_from(self.next - start)?;
            (None, String::from_utf16(&units[offset..])?.into_bytes())
        };
        self.next = frame.next;
        updates.push(TerminalUpdate {
            bytes,
            size,
            reset: frame.reset,
        });
        Ok(())
    }
}

fn open_frame(
    reader: &mut DeviceReader,
    task: &str,
    pane: Option<&str>,
    cols: u16,
    rows: u16,
) -> Result<Frame> {
    ensure!((1..=200).contains(&task.len()), "Invalid terminal session");
    let mut request = json!({"op": "open", "task": task, "size": {"cols": cols, "rows": rows}, "screenCompression": true});
    if let Some(pane) = pane {
        ensure!(
            pane.strip_prefix("pane/").is_some_and(valid_id),
            "Invalid split"
        );
        request["shell"] = json!(pane);
    }
    let (open, _) = exchange(reader, request)?;
    ensure!(valid_id(&open.lease), "Invalid terminal lease");
    Ok(open)
}

type DecodedFrame = (Option<(u16, u16)>, Vec<u8>);

fn reset_frame(frame: &Frame) -> Result<DecodedFrame> {
    let size = frame.size.as_ref().map(|size| (size.cols, size.rows));
    ensure!(
        size.is_none_or(|(cols, rows)| (2..=500).contains(&cols) && (2..=500).contains(&rows)),
        "Invalid terminal dimensions"
    );
    let bytes = if frame.compressed {
        ensure!(frame.data.len() <= 48_000, "Terminal screen is too large");
        let data = STANDARD.decode(&frame.data)?;
        let mut bytes = Vec::new();
        DeflateDecoder::new(data.as_slice())
            .take((MAX_OUTPUT + 1) as u64)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= MAX_OUTPUT, "Terminal screen is too large");
        bytes
    } else {
        ensure!(
            frame.data.len() <= MAX_OUTPUT,
            "Terminal screen is too large"
        );
        frame.data.as_bytes().to_vec()
    };
    Ok((size, bytes))
}

fn exchange(reader: &mut DeviceReader, request: Value) -> Result<(Frame, Vec<Frame>)> {
    let id = URL_SAFE_NO_PAD.encode(random_id::<16>()?);
    reader
        .send(&json!({"kind": "terminal-request", "id": id, "at": now()?, "request": request}))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut updates = Vec::new();
    let mut total = 0;
    loop {
        let Some(note) = reader.receive(deadline)? else {
            continue;
        };
        if note["kind"] == "terminal-response" && note["id"] == id {
            if let Some(error) = note["error"].as_str() {
                if note["code"] == "pane-closed" {
                    return Err(ClosedPane.into());
                }
                bail!("{}", error.chars().take(240).collect::<String>());
            }
            let frame = serde_json::from_value(note["frame"].clone())
                .context("Invalid terminal response")?;
            return Ok((frame, updates));
        }
        if note["kind"] == "terminal-output" {
            let frame: Frame =
                serde_json::from_value(note["frame"].clone()).context("Invalid terminal output")?;
            total += frame.data.len();
            ensure!(
                updates.len() < 64 && total <= MAX_OUTPUT,
                "Terminal output fell behind. Reopen Terminal."
            );
            updates.push(frame);
        }
    }
}

fn valid_id(id: &str) -> bool {
    id.len() == 22
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}
