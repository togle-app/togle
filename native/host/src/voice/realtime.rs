use crate::geni::api::Credential;
use anyhow::{Context, Result, anyhow, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    io::{ErrorKind, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, SyncSender, TryRecvError},
    },
    time::{Duration, Instant},
};
use tungstenite::{
    Message, WebSocket, client::IntoClientRequest, protocol::WebSocketConfig,
    stream::MaybeTlsStream,
};

const ENDPOINT: &str = "wss://api.openai.com/v1/realtime?intent=transcription";
const RATE: u32 = 24_000;
const MODEL: &str = "gpt-live-transcribe";
const MAX_TEXT: usize = 64 * 1024;
/// Above the last part of long captions.
const EARLIER: &str = "[Earlier captions show again after the recording.]";
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(8);
// Keep the capture epoch through Stop so the consumer can drain its queued frames.
const STOP: u64 = 1 << 63;
pub type Feed = SyncSender<(u64, u32, Vec<u8>)>;

pub fn stop_capture(control: &AtomicU64) {
    control.fetch_or(STOP, Ordering::AcqRel);
}

pub fn capture_stopped(state: u64) -> bool {
    state & STOP != 0
}

pub fn capture_epoch(state: u64) -> u64 {
    state & !STOP
}

#[derive(Default)]
pub struct Caption {
    /// What was said before the first item. A long meeting has more items
    /// than anyone has to look through for each new word.
    earlier: String,
    items: Vec<CaptionItem>,
    drafts: Vec<CaptionItem>,
    show_drafts: bool,
}

#[derive(Default)]
struct CaptionItem {
    id: String,
    text: String,
    done: bool,
}

impl Caption {
    pub fn visible(&self, include_partial: bool) -> String {
        let text = self
            .items
            .iter()
            .filter(|item| include_partial || item.done)
            .chain(
                self.drafts
                    .iter()
                    .filter(|_| include_partial && self.show_drafts),
            )
            .map(|item| item.text.as_str())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let cut = text.len() > MAX_TEXT || !self.earlier.is_empty();
        if cut {
            let from = text.ceil_char_boundary(text.len().saturating_sub(MAX_TEXT));
            format!("{EARLIER}\n{}", &text[from..])
        } else {
            text
        }
    }

    #[cfg(test)]
    pub fn said(text: &str) -> Self {
        Self {
            items: vec![CaptionItem {
                id: "one".into(),
                text: text.into(),
                done: true,
            }],
            ..Self::default()
        }
    }

    /// Everything that was said, without what can still change.
    pub fn whole(&self) -> String {
        let done = self.items.iter().filter(|item| item.done);
        let done = done.map(|item| item.text.as_str());
        let earlier = std::iter::once(self.earlier.as_str());
        let lines = earlier.chain(done).filter(|text| !text.is_empty());
        lines.collect::<Vec<_>>().join("\n")
    }

    fn commit(&mut self, event: &Value) -> Result<bool> {
        let id = segment_id(event)?;
        if self.items.iter().any(|item| item.id == id) {
            return Ok(false);
        }
        let position = event["previous_item_id"]
            .as_str()
            .and_then(|previous| self.items.iter().position(|item| item.id == previous))
            .map_or(self.items.len(), |index| index + 1);
        let item = self
            .drafts
            .iter()
            .position(|item| item.id == id)
            .map(|index| self.drafts.remove(index))
            .unwrap_or_else(|| CaptionItem {
                id: id.to_owned(),
                ..Default::default()
            });
        self.items.insert(position, item);
        if self.items.len() > 512 {
            let first = self.items.remove(0);
            if !first.text.is_empty() {
                if !self.earlier.is_empty() {
                    self.earlier.push('\n');
                }
                self.earlier.push_str(&first.text);
            }
        }
        Ok(true)
    }

    fn receive(&mut self, event: &Value, accept_preview: bool) -> Result<()> {
        let kind = event["type"].as_str().unwrap_or_default();
        let done = match kind {
            "conversation.item.input_audio_transcription.delta" => false,
            "conversation.item.input_audio_transcription.completed" => true,
            "conversation.item.input_audio_transcription.failed" => {
                let id = segment_id(event)?;
                ensure!(
                    !self.items.iter().any(|item| item.id == id) && !accept_preview,
                    "OpenAI could not transcribe part of the live audio"
                );
                return Ok(());
            }
            "error" => {
                anyhow::bail!("OpenAI could not continue live transcription");
            }
            _ => return Ok(()),
        };
        let id = segment_id(event)?;
        let item = if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
            item
        } else if !accept_preview {
            return Ok(());
        } else if let Some(index) = self.drafts.iter().position(|item| item.id == id) {
            &mut self.drafts[index]
        } else {
            if self.drafts.len() >= 8 {
                self.drafts.remove(0);
            }
            self.drafts.push(CaptionItem {
                id: id.to_owned(),
                ..Default::default()
            });
            self.drafts.last_mut().expect("caption draft inserted")
        };
        if item.done {
            return Ok(());
        }
        let text = event[if done { "transcript" } else { "delta" }]
            .as_str()
            .filter(|text| text.len() <= 16_000)
            .context("The transcript segment is unavailable")?;
        if done {
            item.text = text.to_owned();
            item.done = true;
        } else if item.text.len() + text.len() <= 16_000 {
            item.text.push_str(text);
        }
        Ok(())
    }
}

fn segment_id(event: &Value) -> Result<&str> {
    event["item_id"]
        .as_str()
        .filter(|id| (1..=128).contains(&id.len()))
        .context("The transcript omitted its segment ID")
}

pub fn transcribe(
    credential: Credential,
    samples: Receiver<(u64, u32, Vec<u8>)>,
    control: Arc<AtomicU64>,
    captions: Arc<Mutex<Caption>>,
) -> Result<()> {
    stream_transcript(connect(credential)?, samples, control, captions)
}

fn stream_transcript(
    mut socket: WebSocket<impl Read + Write>,
    samples: Receiver<(u64, u32, Vec<u8>)>,
    control: Arc<AtomicU64>,
    captions: Arc<Mutex<Caption>>,
) -> Result<()> {
    send(
        &mut socket,
        json!({"type": "session.update", "session": {
            "type": "transcription",
            "audio": {"input": {
                "format": {"type": "audio/pcm", "rate": RATE},
                "transcription": {"model": MODEL},
                "turn_detection": null
            }}
        }}),
    )?;
    let setup_deadline = Instant::now() + RESPONSE_TIMEOUT;
    loop {
        ensure!(
            Instant::now() < setup_deadline,
            "OpenAI did not confirm live transcription"
        );
        let Some(event) = read_event(&mut socket)? else {
            continue;
        };
        match event["type"].as_str() {
            Some("session.updated") => {
                let input = &event["session"]["audio"]["input"];
                ensure!(
                    event["session"]["type"] == "transcription"
                        && input["transcription"]["model"] == MODEL
                        && input["turn_detection"].is_null(),
                    "OpenAI returned a different live transcription configuration"
                );
                break;
            }
            Some("error") => anyhow::bail!("OpenAI could not configure live transcription"),
            _ => {}
        }
    }
    let mut audio = Resample::default();
    let mut pending_samples = 0usize;
    let mut silence = 0usize;
    let mut finish = None;
    let mut clearing = None;
    let mut commits = 0usize;
    let mut generation = capture_epoch(control.load(Ordering::Acquire));
    loop {
        let current = control.load(Ordering::Acquire);
        let epoch = capture_epoch(current);
        if epoch != generation {
            captions.lock().unwrap().show_drafts = false;
            if pending_samples > 0 {
                send(&mut socket, json!({"type": "input_audio_buffer.clear"}))?;
                clearing = Some(Instant::now() + RESPONSE_TIMEOUT);
            }
            generation = epoch;
            pending_samples = 0;
            silence = 0;
            audio = Resample::default();
        }
        ensure!(
            clearing.is_none_or(|deadline| Instant::now() < deadline),
            "OpenAI did not confirm the live audio buffer was cleared"
        );
        let mut drained = false;
        for _ in 0..8 {
            if clearing.is_some() || finish.is_some() {
                break;
            }
            match samples.try_recv() {
                Ok((frame_epoch, rate, pcm)) if frame_epoch == epoch && epoch & 1 == 0 => {
                    let encoded = audio.pcm(rate, &pcm);
                    let count = encoded.len() / 2;
                    if count == 0 {
                        continue;
                    }
                    if voiced(&encoded) {
                        silence = 0;
                    } else if pending_samples == 0 {
                        continue;
                    } else {
                        silence += count;
                    }
                    if capture_epoch(control.load(Ordering::Acquire)) == epoch {
                        send(
                            &mut socket,
                            json!({"type": "input_audio_buffer.append", "audio": STANDARD.encode(encoded)}),
                        )?;
                        pending_samples += count;
                    }
                    if pending_samples >= RATE as usize / 3
                        && (silence >= RATE as usize / 2 || pending_samples >= RATE as usize * 9)
                        && capture_epoch(control.load(Ordering::Acquire)) == epoch
                    {
                        send(&mut socket, json!({"type": "input_audio_buffer.commit"}))?;
                        commits += 1;
                        pending_samples = 0;
                    }
                }
                Ok(_) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    drained = true;
                    break;
                }
            }
        }
        if drained && finish.is_none() {
            if generation & 1 == 0
                && pending_samples >= RATE as usize / 10
                && capture_epoch(control.load(Ordering::Acquire)) == epoch
            {
                send(&mut socket, json!({"type": "input_audio_buffer.commit"}))?;
                commits += 1;
            }
            finish = Some(Instant::now() + RESPONSE_TIMEOUT);
        }
        if let Some(deadline) = finish {
            if commits == 0 && captions.lock().unwrap().items.iter().all(|item| item.done) {
                let _ = socket.close(None);
                return Ok(());
            }
            ensure!(
                Instant::now() < deadline,
                "Some live captions did not finish in time"
            );
        }
        let Some(event) = read_event(&mut socket)? else {
            continue;
        };
        let mut captions = captions.lock().unwrap();
        match event["type"].as_str() {
            Some("input_audio_buffer.committed") if commits > 0 => {
                if captions.commit(&event)? {
                    commits -= 1;
                }
            }
            Some("input_audio_buffer.cleared") if clearing.take().is_some() => {
                captions.drafts.clear();
            }
            _ => {
                captions.show_drafts = clearing.is_none()
                    && (pending_samples > 0 || commits > 0)
                    && epoch & 1 == 0
                    && !capture_stopped(current)
                    && current == control.load(Ordering::Acquire);
                let accept_preview = commits > 0 || captions.show_drafts;
                captions.receive(&event, accept_preview)?;
            }
        }
    }
}

fn connect(credential: Credential) -> Result<WebSocket<MaybeTlsStream<TcpStream>>> {
    let mut request = ENDPOINT.into_client_request()?;
    request
        .headers_mut()
        .insert("Authorization", credential.authorization()?.parse()?);
    let stream = ("api.openai.com", 443)
        .to_socket_addrs()?
        .take(4)
        .find_map(|ip| TcpStream::connect_timeout(&ip, Duration::from_secs(3)).ok())
        .context("Could not connect to OpenAI for live transcription")?;
    stream.set_read_timeout(Some(Duration::from_secs(8)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(262_144))
        .max_frame_size(Some(262_144));
    let (mut socket, _) = tungstenite::client_tls_with_config(request, stream, Some(config), None)
        .map_err(|_| anyhow!("Could not open the live transcription session"))?;
    if let MaybeTlsStream::NativeTls(stream) = socket.get_mut() {
        stream
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(40)))?;
    }
    Ok(socket)
}

fn read_event(socket: &mut WebSocket<impl Read + Write>) -> Result<Option<Value>> {
    match socket.read() {
        Ok(Message::Text(message)) => Ok(Some(serde_json::from_str(&message)?)),
        Ok(Message::Close(_)) => anyhow::bail!("Live transcription disconnected"),
        Ok(_) => Ok(None),
        Err(tungstenite::Error::Io(error))
            if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) =>
        {
            Ok(None)
        }
        Err(_) => anyhow::bail!("Live transcription disconnected"),
    }
}

fn send(socket: &mut WebSocket<impl Read + Write>, value: Value) -> Result<()> {
    let text = value.to_string();
    ensure!(text.len() <= 300_000, "Live audio frame is too large");
    socket
        .send(Message::text(text))
        .context("Could not send live audio")
}

#[derive(Default)]
struct Resample {
    phase: u32,
}

impl Resample {
    fn pcm(&mut self, rate: u32, input: &[u8]) -> Vec<u8> {
        let mut output = Vec::with_capacity(input.len() * RATE as usize / rate as usize);
        for sample in input.as_chunks::<2>().0 {
            self.phase += RATE;
            while self.phase >= rate {
                output.extend_from_slice(sample);
                self.phase -= rate;
            }
        }
        output
    }
}

fn voiced(pcm: &[u8]) -> bool {
    let samples = pcm.as_chunks::<2>().0;
    !samples.is_empty()
        && samples
            .iter()
            .map(|sample| u64::from(i16::from_le_bytes(*sample).unsigned_abs()))
            .sum::<u64>()
            / samples.len() as u64
            > 250
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, sync::mpsc::sync_channel, thread};

    #[test]
    fn final_captions_follow_audio_order_even_if_transcription_arrives_first() -> Result<()> {
        let mut captions = Caption {
            show_drafts: true,
            ..Default::default()
        };
        captions.receive(
            &json!({"type": "conversation.item.input_audio_transcription.delta",
            "item_id": "first", "delta": "Review"}),
            true,
        )?;
        assert_eq!(captions.visible(true), "Review");
        assert!(captions.visible(false).is_empty());
        captions.receive(
            &json!({"type": "conversation.item.input_audio_transcription.completed",
            "item_id": "second", "transcript": "Thursday."}),
            true,
        )?;
        assert!(captions.visible(false).is_empty());
        assert!(captions.commit(&json!({"item_id": "first"}))?);
        assert!(captions.commit(&json!({"item_id": "second", "previous_item_id": "first"}))?);
        assert!(!captions.commit(&json!({"item_id": "first"}))?);
        captions.receive(
            &json!({"type": "conversation.item.input_audio_transcription.completed",
            "item_id": "first", "transcript": "Review the budget."}),
            false,
        )?;
        captions.receive(
            &json!({"type": "conversation.item.input_audio_transcription.delta",
            "item_id": "first", "delta": "Ignored"}),
            false,
        )?;
        assert_eq!(captions.visible(false), "Review the budget.\nThursday.");
        Ok(())
    }

    #[test]
    fn websocket_waits_for_setup_clears_paused_audio_and_drains_the_stopped_capture() -> Result<()>
    {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let address = listener.local_addr()?;
        let (feed, samples) = sync_channel(8);
        let control = Arc::new(AtomicU64::new(0));
        let captions = Arc::new(Mutex::new(Caption::default()));
        let audio = |tone: i16| tone.to_le_bytes().repeat(RATE as usize / 2);
        feed.send((0, RATE, audio(900)))?;
        let worker_control = control.clone();
        let worker_text = captions.clone();
        let worker = thread::spawn(move || -> Result<()> {
            let stream = TcpStream::connect(address)?;
            stream.set_read_timeout(Some(Duration::from_millis(40)))?;
            let (socket, _) = tungstenite::client(format!("ws://{address}"), stream)?;
            stream_transcript(socket, samples, worker_control, worker_text)
        });
        let (stream, _) = listener.accept()?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut server = tungstenite::accept(stream)?;
        let config = read_event(&mut server)?.context("Missing setup")?;
        assert_eq!(config["type"], "session.update");
        let session = &config["session"];
        assert_eq!(session["audio"]["input"]["format"]["rate"], RATE);
        send(&mut server, json!({"type":"session.created"}))?;
        server
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(150)))?;
        assert!(read_event(&mut server)?.is_none());
        server
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(5)))?;
        send(
            &mut server,
            json!({"type":"session.updated", "session":session}),
        )?;
        assert_eq!(
            read_event(&mut server)?.context("Missing audio")?["audio"],
            STANDARD.encode(audio(900))
        );
        send(
            &mut server,
            json!({"type":"conversation.item.input_audio_transcription.delta","item_id":"paused","delta":"Draft"}),
        )?;

        control.store(1, Ordering::Release);
        assert_eq!(
            read_event(&mut server)?.context("Missing clear")?["type"],
            "input_audio_buffer.clear"
        );
        assert!(captions.lock().unwrap().visible(true).is_empty());
        feed.send((0, RATE, audio(800)))?;
        control.store(2, Ordering::Release);
        feed.send((2, RATE, audio(700)))?;
        feed.send((2, RATE, audio(600)))?;
        stop_capture(&control);
        drop(feed);
        send(
            &mut server,
            json!({"type":"conversation.item.input_audio_transcription.completed","item_id":"paused","transcript":"Discarded"}),
        )?;
        send(&mut server, json!({"type":"input_audio_buffer.cleared"}))?;
        assert_eq!(
            read_event(&mut server)?.context("Missing resumed audio")?["audio"],
            STANDARD.encode(audio(700))
        );
        assert_eq!(
            read_event(&mut server)?.context("Missing final audio")?["audio"],
            STANDARD.encode(audio(600))
        );
        assert_eq!(
            read_event(&mut server)?.context("Missing commit")?["type"],
            "input_audio_buffer.commit"
        );
        send(
            &mut server,
            json!({"type":"input_audio_buffer.committed","item_id":"resumed","previous_item_id":null}),
        )?;
        send(
            &mut server,
            json!({"type":"conversation.item.input_audio_transcription.completed","item_id":"resumed","transcript":"Resumed."}),
        )?;
        assert!(matches!(server.read()?, Message::Close(_)));
        worker.join().expect("transcription worker panicked")?;
        assert_eq!(captions.lock().unwrap().visible(false), "Resumed.");
        Ok(())
    }
}
