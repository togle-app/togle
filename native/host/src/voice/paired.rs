use crate::realtime_captions::{self as realtime, CANCEL, stop_capture};
use anyhow::{Context, Result, anyhow, ensure};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    },
    time::{Duration, Instant},
};
use togle_session::{CAPTION_RATE, CAPTION_SAMPLES, DeviceCaptionResult};

const IDLE: Duration = Duration::from_secs(10);
const LIMIT: Duration = Duration::from_secs(60 * 60);

pub struct PairedCaptions {
    control: Arc<AtomicU64>,
    send: Option<realtime::Feed>,
    result: Receiver<Result<()>>,
    text: Arc<Mutex<realtime::Caption>>,
    started: Instant,
    last_audio: Instant,
    stopped: Option<Instant>,
    samples: u64,
    next: u64,
    ended: bool,
    paused: bool,
}

impl PairedCaptions {
    pub fn start(root: &Path) -> Result<Self> {
        let credential = crate::geni::api::load(root)?
            .context("Connect an AI model on the host to use live captions")?;
        Self::spawn(move |audio, control, text, done| {
            let _ = done.send(realtime::transcribe(credential, audio, control, text));
        })
    }

    fn spawn(
        worker: impl FnOnce(
            Receiver<(u64, u32, Vec<u8>)>,
            Arc<AtomicU64>,
            Arc<Mutex<realtime::Caption>>,
            SyncSender<Result<()>>,
        ) + Send
        + 'static,
    ) -> Result<Self> {
        let control = Arc::new(AtomicU64::new(0));
        let text = Arc::new(Mutex::new(realtime::Caption::default()));
        // The phone can send several frames while the provider opens the session.
        let (send, audio) = sync_channel(64);
        let (done, result) = sync_channel(1);
        let worker_control = control.clone();
        let worker_text = text.clone();
        std::thread::Builder::new()
            .name("togle-paired-live-captions".into())
            .spawn(move || worker(audio, worker_control, worker_text, done))?;
        let started = Instant::now();
        Ok(Self {
            control,
            send: Some(send),
            result,
            text,
            started,
            last_audio: started,
            stopped: None,
            samples: 0,
            next: 0,
            ended: false,
            paused: false,
        })
    }

    pub fn audio(&mut self, sequence: u64, samples: &[i16]) -> Result<()> {
        self.expire();
        ensure!(
            self.stopped.is_none() && !self.ended && !self.paused,
            "Live captions have ended"
        );
        ensure!(
            sequence == self.next && (1..=CAPTION_SAMPLES).contains(&samples.len()),
            "The microphone frame is out of order or too large"
        );
        let total = self.samples + samples.len() as u64;
        let allowance = u64::from(CAPTION_RATE) * (self.started.elapsed().as_secs() + 3);
        ensure!(total <= allowance, "The microphone sent audio too quickly");
        let bytes: Vec<u8> = samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        if self
            .send
            .as_ref()
            .context("Live captions have ended")?
            .try_send((self.control.load(Ordering::Acquire), CAPTION_RATE, bytes))
            .is_err()
        {
            self.stop();
            return Err(anyhow!("The host could not keep up with live captions"));
        }
        self.samples = total;
        self.next += 1;
        self.last_audio = Instant::now();
        Ok(())
    }

    pub fn stop(&mut self) {
        if self.stopped.is_none() {
            stop_capture(&self.control);
            self.send = None;
            self.stopped = Some(Instant::now());
        }
    }

    pub fn expire(&mut self) {
        if self.last_audio.elapsed() >= IDLE || self.started.elapsed() >= LIMIT {
            self.cancel();
        }
    }

    fn cancel(&mut self) {
        if self.stopped.is_none() {
            self.control.store(CANCEL, Ordering::Release);
            self.send = None;
            self.stopped = Some(Instant::now());
        }
    }

    pub fn pause(&mut self, pause: bool) -> Result<()> {
        self.expire();
        ensure!(
            self.stopped.is_none() && !self.ended,
            "Live captions have ended"
        );
        if self.paused != pause {
            self.paused = pause;
            let epoch = self.control.load(Ordering::Acquire);
            self.control.store(epoch + 1, Ordering::Release);
        }
        self.last_audio = Instant::now();
        Ok(())
    }

    pub fn stale(&self) -> bool {
        self.stopped
            .is_some_and(|stopped| stopped.elapsed() >= Duration::from_secs(30))
    }

    pub fn status(&mut self) -> Result<DeviceCaptionResult> {
        self.expire();
        if self.paused && self.stopped.is_none() {
            self.last_audio = Instant::now();
        }
        if !self.ended {
            match self.result.try_recv() {
                Ok(result) => {
                    self.ended = true;
                    self.stop();
                    result?;
                }
                Err(TryRecvError::Disconnected) => {
                    self.ended = true;
                    self.stop();
                    return Err(anyhow!("Live captions disconnected"));
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let text = self.text.lock().unwrap().visible(!self.ended);
        Ok(if self.ended {
            DeviceCaptionResult::Ended(text)
        } else {
            DeviceCaptionResult::Captions(text)
        })
    }
}

impl Drop for PairedCaptions {
    fn drop(&mut self) {
        self.control.store(CANCEL, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn microphone_frames_are_ordered_and_pause_rejects_audio() -> Result<()> {
        let (received, output) = sync_channel(4);
        let mut session = PairedCaptions::spawn(move |audio, _, _, done| {
            for _ in 0..2 {
                let Ok(frame) = audio.recv_timeout(Duration::from_secs(1)) else {
                    let _ = done.send(Err(anyhow!("A synthetic microphone frame was missing")));
                    return;
                };
                let _ = received.send(frame);
            }
            let _ = done.send(Ok(()));
        })?;
        session.audio(0, &[11, -11])?;
        assert!(session.audio(0, &[22]).is_err());
        session.pause(true)?;
        assert!(session.audio(1, &[33]).is_err());
        session.pause(false)?;
        session.audio(1, &[44])?;
        let first = output.recv_timeout(Duration::from_secs(1))?;
        let second = output.recv_timeout(Duration::from_secs(1))?;
        assert_eq!((first.0, first.1), (0, CAPTION_RATE));
        assert_eq!(
            (second.0, second.1, second.2),
            (2, CAPTION_RATE, 44i16.to_le_bytes().to_vec())
        );
        session.stop();
        assert!(session.audio(2, &[55]).is_err());
        Ok(())
    }

    #[test]
    fn abandoned_capture_discards_uncommitted_audio() -> Result<()> {
        let mut session = PairedCaptions::spawn(|_, _, _, _| {})?;
        session.last_audio -= IDLE;
        session.expire();
        assert_eq!(session.control.load(Ordering::Acquire), CANCEL);
        assert!(session.audio(0, &[11]).is_err());
        Ok(())
    }
}
