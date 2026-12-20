use crate::geni::api::Credential;
use anyhow::{Context, Result, anyhow, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    io::ErrorKind,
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
const MAX_TEXT: usize = 64 * 1024;
pub const STOP: u64 = u64::MAX;
pub const CANCEL: u64 = u64::MAX - 1;
pub type Feed = SyncSender<(u64, u32, Vec<u8>)>;

#[derive(Default)]
pub struct Caption {
    items: Vec<CaptionItem>,
}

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
            .map(|item| item.text.as_str())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if text.len() > MAX_TEXT {
            text[text.ceil_char_boundary(text.len() - MAX_TEXT)..].to_owned()
        } else {
            text
        }
    }

    fn receive(&mut self, event: &Value) -> Result<()> {
        let kind = event["type"].as_str().unwrap_or_default();
        let done = match kind {
            "conversation.item.input_audio_transcription.delta" => false,
            "conversation.item.input_audio_transcription.completed" => true,
            "conversation.item.input_audio_transcription.failed" | "error" => {
                anyhow::bail!("OpenAI could not continue live transcription");
            }
            _ => return Ok(()),
        };
        let id = event["item_id"]
            .as_str()
            .filter(|id| (1..=128).contains(&id.len()))
            .context("The transcript omitted its segment ID")?;
        let text = event[if done { "transcript" } else { "delta" }]
            .as_str()
            .filter(|text| text.len() <= 16_000)
            .context("The transcript segment is unavailable")?;
        if self.items.iter().all(|item| item.id != id) {
            if self.items.len() >= 512 {
                self.items.remove(0);
            }
            self.items.push(CaptionItem {
                id: id.to_owned(),
                text: String::new(),
                done: false,
            });
        }
        let item = self
            .items
            .iter_mut()
            .find(|item| item.id == id)
            .expect("caption item inserted");
        if done {
            item.text = text.to_owned();
            item.done = true;
        } else if !item.done && item.text.len() + text.len() <= 16_000 {
            item.text.push_str(text);
        }
        Ok(())
    }
}

pub fn transcribe(
    credential: Credential,
    samples: Receiver<(u64, u32, Vec<u8>)>,
    control: Arc<AtomicU64>,
    captions: Arc<Mutex<Caption>>,
) -> Result<()> {
    if control.load(Ordering::Acquire) >= CANCEL {
        return Ok(());
    }
    let mut socket = connect(credential)?;
    if control.load(Ordering::Acquire) >= CANCEL {
        return Ok(());
    }
    send(
        &mut socket,
        json!({"type": "session.update", "session": {
            "type": "transcription",
            "audio": {"input": {
                "format": {"type": "audio/pcm", "rate": RATE},
                "transcription": {"model": "gpt-live-transcribe"},
                "turn_detection": null
            }}
        }}),
    )?;
    let mut audio = Resample::default();
    let mut pending_samples = 0usize;
    let mut silence = 0usize;
    let mut finish = None;
    let mut generation = control.load(Ordering::Acquire);
    loop {
        let current = control.load(Ordering::Acquire);
        if current == CANCEL {
            let _ = socket.close(None);
            return Ok(());
        }
        if current != generation && current != STOP {
            send(&mut socket, json!({"type": "input_audio_buffer.clear"}))?;
            generation = current;
            pending_samples = 0;
            silence = 0;
            audio = Resample::default();
        }
        let mut drained = current == STOP;
        for _ in 0..8 {
            match samples.try_recv() {
                Ok((epoch, rate, pcm)) if epoch == current && current & 1 == 0 => {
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
                    if control.load(Ordering::Acquire) == current {
                        send(
                            &mut socket,
                            json!({"type": "input_audio_buffer.append", "audio": STANDARD.encode(encoded)}),
                        )?;
                        pending_samples += count;
                    }
                    if pending_samples >= RATE as usize / 3
                        && (silence >= RATE as usize / 2 || pending_samples >= RATE as usize * 9)
                        && control.load(Ordering::Acquire) == current
                    {
                        send(&mut socket, json!({"type": "input_audio_buffer.commit"}))?;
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
            let stopped_from_live = current == STOP && generation & 1 == 0;
            if stopped_from_live
                && pending_samples >= RATE as usize / 10
                && control.load(Ordering::Acquire) == STOP
            {
                send(&mut socket, json!({"type": "input_audio_buffer.commit"}))?;
            }
            finish = Some(Instant::now() + Duration::from_secs(4));
        }
        if finish.is_some_and(|deadline| Instant::now() >= deadline) {
            let _ = socket.close(None);
            return Ok(());
        }
        match socket.read() {
            Ok(Message::Text(message)) => captions
                .lock()
                .unwrap()
                .receive(&serde_json::from_str(&message)?)?,
            Ok(Message::Close(_)) if finish.is_some() => return Ok(()),
            Ok(Message::Close(_)) => anyhow::bail!("Live transcription disconnected"),
            Ok(_) => {}
            Err(tungstenite::Error::Io(error))
                if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {}
            Err(_) => anyhow::bail!("Live transcription disconnected"),
        }
    }
}

fn connect(credential: Credential) -> Result<WebSocket<MaybeTlsStream<TcpStream>>> {
    let mut request = ENDPOINT.into_client_request()?;
    request
        .headers_mut()
        .insert("Authorization", credential.authorization().parse()?);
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

fn send(socket: &mut WebSocket<MaybeTlsStream<TcpStream>>, value: Value) -> Result<()> {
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

    #[test]
    fn final_caption_replaces_partial_never_duplicates_and_stays_in_order() -> Result<()> {
        let mut captions = Caption::default();
        captions.receive(
            &json!({"type": "conversation.item.input_audio_transcription.delta",
            "item_id": "first", "delta": "Review"}),
        )?;
        captions.receive(
            &json!({"type": "conversation.item.input_audio_transcription.completed",
            "item_id": "second", "transcript": "Thursday."}),
        )?;
        assert_eq!(captions.visible(false), "Thursday.");
        captions.receive(
            &json!({"type": "conversation.item.input_audio_transcription.completed",
            "item_id": "first", "transcript": "Review the budget."}),
        )?;
        captions.receive(
            &json!({"type": "conversation.item.input_audio_transcription.delta",
            "item_id": "first", "delta": "Ignored"}),
        )?;
        assert_eq!(captions.visible(true), "Review the budget.\nThursday.");
        Ok(())
    }
}
