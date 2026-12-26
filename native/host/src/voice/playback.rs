//! Plays a recording. Its files follow each other without a pause, and only
//! the next one is in memory.
use anyhow::{Context, Result, bail, ensure};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError, TrySendError};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// The start of a sound file, before its samples.
const HEADER: usize = 44;
/// The speakers took nothing for this long.
const STUCK: Duration = Duration::from_secs(5);

/// A sound file, and where in the recording it begins, in milliseconds.
pub struct Wave {
    sound: Zeroizing<Vec<u8>>,
    rate: u64,
    at: u64,
}

impl Wave {
    /// `skip` leaves out the first milliseconds.
    pub fn new(sound: Vec<u8>, at: u64, skip: u64) -> Result<Self> {
        let mut sound = Zeroizing::new(sound);
        ensure!(sound.len() > HEADER, "This recording has no audio");
        let rate = u64::from(u32::from_le_bytes(sound[24..28].try_into()?));
        ensure!(rate > 0, "This recording has no audio");
        let skipped = HEADER + (skip * rate / 1_000) as usize * 2;
        let skipped = skipped.min(sound.len());
        sound.drain(HEADER..skipped);
        Ok(Self {
            sound,
            rate,
            at: at + skip,
        })
    }

    fn sample(&self, index: usize) -> Option<f32> {
        let at = HEADER + index * 2;
        let bytes = self.sound.get(at..at + 2)?;
        Some(f32::from(i16::from_le_bytes([bytes[0], bytes[1]])) / 32_768.0)
    }

    /// Where it begins and how long it is, in milliseconds.
    #[cfg(test)]
    pub fn place(&self) -> (u64, u64) {
        (self.at, self.samples() * 1_000 / self.rate)
    }

    fn samples(&self) -> u64 {
        (self.sound.len() - HEADER) as u64 / 2
    }
}

/// What the speakers read from. It never waits.
struct Source {
    waves: Receiver<Wave>,
    now: Option<Wave>,
    /// In the samples of the wave, for each second of the speakers.
    position: u64,
    /// The samples that the speakers take in a second.
    rate: u64,
    /// Freeing a wave takes too long for the thread of the speakers.
    used: Sender<Wave>,
    heard: Arc<AtomicU64>,
    over: bool,
}

impl Source {
    fn sample(&mut self) -> Option<f32> {
        loop {
            if let Some(wave) = &self.now {
                if let Some(sample) = wave.sample((self.position / self.rate) as usize) {
                    self.position += wave.rate;
                    return Some(sample);
                }
                self.position -= wave.samples() * self.rate;
                if let Some(wave) = self.now.take() {
                    let _ = self.used.send(wave);
                }
            }
            match self.waves.try_recv() {
                Ok(wave) => self.now = Some(wave),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    self.over = true;
                    return None;
                }
            }
        }
    }

    /// Fills what the speakers want next. False when everything was played.
    fn fill(&mut self, buffer: &mut [f32]) -> bool {
        let mut played = false;
        for sample in buffer {
            let next = self.sample();
            played |= next.is_some();
            *sample = next.unwrap_or_default();
        }
        if let Some(wave) = &self.now {
            let at = wave.at + self.position / self.rate * 1_000 / wave.rate;
            self.heard.store(at, Ordering::Release);
        }
        played || !self.over
    }
}

/// `next` brings the files in their order. One that nobody can read is left
/// out. `heard` is where it is, in milliseconds.
pub fn play(
    mut next: impl FnMut() -> Option<Result<Wave>>,
    heard: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
) -> Result<()> {
    let mut lost = None;
    let mut more = || loop {
        match next()? {
            Ok(wave) => return Some(wave),
            Err(error) => drop(lost.get_or_insert(error)),
        }
    };
    let Some(first) = more() else {
        return Err(lost.unwrap_or_else(|| anyhow::anyhow!("This recording has no audio")));
    };
    let device = cpal::default_host()
        .default_output_device()
        .context("No audio output is available")?;
    let format = device
        .default_output_config()
        .context("Could not open audio output")?;
    let config = format.config();
    ensure!(
        config.sample_rate > 0 && config.channels > 0,
        "The audio output format is unsupported"
    );
    let done = Arc::new(AtomicBool::new(false));
    let failed = Arc::new(AtomicBool::new(false));
    let (send, waves) = mpsc::sync_channel(1);
    let (used, over) = mpsc::channel();
    let source = Source {
        waves,
        now: Some(first),
        position: 0,
        rate: u64::from(config.sample_rate),
        used,
        heard: heard.clone(),
        over: false,
    };
    let ends = (done.clone(), failed.clone(), stop.clone());
    let output = match format.sample_format() {
        SampleFormat::F32 => stream::<f32>(&device, config, source, ends),
        SampleFormat::I16 => stream::<i16>(&device, config, source, ends),
        SampleFormat::U16 => stream::<u16>(&device, config, source, ends),
        _ => bail!("The audio output format is unsupported"),
    }?;
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    output.play()?;
    let mut send = Some(send);
    let mut waits = None;
    let mut moved = (heard.load(Ordering::Acquire), Instant::now());
    while !done.load(Ordering::Acquire) && !stop.load(Ordering::Acquire) {
        while over.try_recv().is_ok() {}
        if waits.is_none() && send.is_some() {
            waits = more();
            if waits.is_none() {
                // The source ends after what it has.
                send = None;
            }
        }
        if let (Some(wave), Some(send)) = (waits.take(), &send)
            && let Err(TrySendError::Full(wave)) = send.try_send(wave)
        {
            waits = Some(wave);
        }
        let at = heard.load(Ordering::Acquire);
        if at != moved.0 {
            moved = (at, Instant::now());
        }
        ensure!(
            !failed.load(Ordering::Acquire) && moved.1.elapsed() <= STUCK,
            "Audio playback was interrupted"
        );
        std::thread::sleep(Duration::from_millis(40));
    }
    drop(output);
    ensure!(
        lost.is_none() || stop.load(Ordering::Acquire),
        "A part of this recording can’t be read. The rest was played."
    );
    Ok(())
}

type Ends = (Arc<AtomicBool>, Arc<AtomicBool>, Arc<AtomicBool>);

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut source: Source,
    (done, failed, stop): Ends,
) -> Result<cpal::Stream> {
    let channels = usize::from(config.channels);
    let mut mono = Vec::new();
    Ok(device.build_output_stream(
        &config,
        move |buffer: &mut [T], _| {
            if stop.load(Ordering::Acquire) {
                buffer.fill(T::from_sample(0.0));
                return;
            }
            mono.resize(buffer.len() / channels, 0.0);
            if !source.fill(&mut mono) {
                done.store(true, Ordering::Release);
            }
            for (frame, sample) in buffer.chunks_mut(channels).zip(&mono) {
                frame.fill(T::from_sample(*sample));
            }
        },
        move |_| failed.store(true, Ordering::Release),
        None,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(samples: &[i16], rate: u32, at: u64, skip: u64) -> Wave {
        let mut bytes = crate::voice::wave_header(rate, samples.len() as u32 * 2).to_vec();
        bytes.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
        Wave::new(bytes, at, skip).unwrap()
    }

    #[test]
    fn files_follow_each_other_without_a_pause() {
        let (send, waves) = mpsc::sync_channel(1);
        let (used, over) = mpsc::channel();
        let heard = Arc::new(AtomicU64::new(0));
        let mut source = Source {
            waves,
            now: Some(wave(&[1_000; 8_000], 8_000, 0, 500)),
            position: 0,
            rate: 16_000,
            used,
            heard: heard.clone(),
            over: false,
        };
        send.try_send(wave(&[2_000; 8_000], 8_000, 1_000, 0)).ok();
        let level = |value: i16| f32::from(value) / 32_768.0;
        let mut buffer = vec![0.0; 8_000];
        assert!(source.fill(&mut buffer));
        assert!(buffer.iter().all(|sample| *sample == level(1_000)));
        assert!(source.fill(&mut buffer));
        assert!(buffer.iter().all(|sample| *sample == level(2_000)));
        assert_eq!(heard.load(Ordering::Acquire), 1_500);
        assert_eq!(over.try_iter().count(), 1);
        // The next file is late. That is silence, and not the end.
        assert!(source.fill(&mut vec![0.0; 8_000]));
        assert!(source.fill(&mut buffer));
        assert!(buffer.iter().all(|sample| *sample == 0.0));
        send.try_send(wave(&[3_000; 10], 8_000, 2_000, 0)).ok();
        drop(send);
        assert!(source.fill(&mut buffer));
        assert_eq!(
            (buffer[0], buffer[19], buffer[20]),
            (level(3_000), level(3_000), 0.0)
        );
        assert!(!source.fill(&mut buffer));
    }
}
