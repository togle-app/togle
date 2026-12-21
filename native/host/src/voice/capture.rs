use super::store::{self, Key, Scope};
use super::{
    MAX_BYTES,
    realtime::{Feed, capture_epoch, capture_stopped},
};
use anyhow::{Context, Result, bail, ensure};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::time::Duration;

type Frames = (u64, Vec<u8>);
type InputError = (u64, &'static str);

struct Input {
    control: Arc<AtomicU64>,
    epoch: u64,
    frames: SyncSender<Frames>,
    errors: SyncSender<InputError>,
}

pub struct Files {
    pub clips: VecDeque<(PathBuf, Scope)>,
    pub active: Option<Arc<AtomicU64>>,
}

struct Clip {
    file: File,
    scope: Scope,
    pending: Vec<u8>,
    block: u32,
    total: u64,
}

impl Clip {
    fn open(path: &Path, mut scope: Scope, rate: u32, active: Option<&AtomicU64>) -> Result<Self> {
        scope.rate = rate;
        if let Some(active) = active {
            active.store(scope.clip, Ordering::Release);
        }
        let directory = path.parent().context("Recording directory is missing")?;
        let mut staged = tempfile::NamedTempFile::new_in(directory)?;
        store::header(&mut staged, rate)?;
        Ok(Self {
            file: staged.persist_noclobber(path)?,
            scope,
            pending: Vec::with_capacity(rate as usize * 2 + 65_536),
            block: 0,
            total: 0,
        })
    }

    fn append(&mut self, key: &Key, frames: &[u8]) -> Result<()> {
        let block_bytes = self.scope.rate as usize * 2;
        self.pending.extend_from_slice(frames);
        while self.pending.len() >= block_bytes {
            key.seal(
                &mut self.file,
                self.scope,
                self.block,
                &self.pending[..block_bytes],
            )?;
            self.pending.drain(..block_bytes);
            self.file.sync_data()?;
            self.block += 1;
        }
        self.total += frames.len() as u64;
        Ok(())
    }

    fn finish(&mut self, key: &Key) -> Result<()> {
        if !self.pending.is_empty() {
            key.seal(&mut self.file, self.scope, self.block, &self.pending)?;
            self.pending.clear();
        }
        self.file.flush()?;
        self.file.sync_all()?;
        Ok(())
    }
}

fn append_recording(
    clip: &mut Clip,
    files: &mut Files,
    key: &Key,
    limit: u64,
    frames: &[u8],
) -> Result<bool> {
    let available = (limit - clip.total).min(frames.len() as u64) as usize;
    clip.append(key, &frames[..available])?;
    if clip.total < limit {
        return Ok(true);
    }
    if files.clips.is_empty() {
        return Ok(false);
    }
    if available < frames.len() {
        let (path, scope) = files.clips.pop_front().expect("available recording slot");
        clip.finish(key)?;
        *clip = Clip::open(&path, scope, clip.scope.rate, files.active.as_deref())?;
        clip.append(key, &frames[available..])?;
    }
    Ok(true)
}

pub fn record(
    mut files: Files,
    key: Key,
    control: Arc<AtomicU64>,
    seconds: u64,
    mut feed: Option<Feed>,
) -> Result<()> {
    let device = cpal::default_host()
        .default_input_device()
        .context("No microphone is available")?;
    let supported = device
        .default_input_config()
        .context("Could not open the microphone")?;
    let config = supported.config();
    let rate = config.sample_rate;
    ensure!(
        (8_000..=192_000).contains(&rate) && (1..=32).contains(&config.channels),
        "The microphone format is unsupported"
    );
    let (tx, rx) = mpsc::sync_channel(24);
    let (error_tx, error_rx) = mpsc::sync_channel(4);
    let open_input = |epoch| -> Result<Option<cpal::Stream>> {
        if epoch & 1 != 0 {
            return Ok(None);
        }
        let input = Input {
            control: control.clone(),
            epoch,
            frames: tx.clone(),
            errors: error_tx.clone(),
        };
        let input = match supported.sample_format() {
            SampleFormat::F32 => stream::<f32>(&device, &config, input),
            SampleFormat::I16 => stream::<i16>(&device, &config, input),
            SampleFormat::U16 => stream::<u16>(&device, &config, input),
            _ => bail!("The microphone sample format is unsupported"),
        }?;
        if control.load(Ordering::Acquire) != epoch {
            return Ok(None);
        }
        input.play().context("Allow microphone access to record")?;
        Ok(Some(input))
    };
    let mut input_epoch = control.load(Ordering::Acquire);
    if capture_stopped(input_epoch) {
        return Ok(());
    }
    let mut input = open_input(input_epoch)?;
    let (path, scope) = files
        .clips
        .pop_front()
        .context("No recording can be saved")?;
    let mut clip = Clip::open(&path, scope, rate, files.active.as_deref())?;
    let limit = MAX_BYTES.min(u64::from(rate) * 2 * seconds);
    let mut reached_limit = false;
    let result = loop {
        let state = control.load(Ordering::Acquire);
        let epoch = capture_epoch(state);
        let (frame_epoch, frames) = if capture_stopped(state) {
            drop(input.take());
            match rx.try_recv() {
                Ok(frame) => frame,
                Err(_) => break Ok(()),
            }
        } else {
            if epoch != input_epoch {
                // Release the microphone on backends without hardware pause.
                drop(input.take());
                while error_rx.try_recv().is_ok() {}
                input = match open_input(epoch) {
                    Ok(input) => input,
                    Err(error) => break Err(error),
                };
                input_epoch = epoch;
            }
            if let Ok((failed_epoch, error)) = error_rx.try_recv()
                && failed_epoch == control.load(Ordering::Acquire)
            {
                break Err(anyhow::anyhow!(error));
            }
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(frame) => frame,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break Ok(()),
            }
        };
        if frame_epoch != capture_epoch(control.load(Ordering::Acquire)) {
            continue;
        }
        let remaining = (limit - clip.total).min(frames.len() as u64) as usize;
        let caption_bytes = if files.clips.is_empty() {
            remaining
        } else {
            frames.len()
        };
        if let Some(sender) = &feed
            && sender
                .try_send((frame_epoch, rate, frames[..caption_bytes].to_vec()))
                .is_err()
        {
            feed = None;
        }
        if !append_recording(&mut clip, &mut files, &key, limit, &frames)? {
            reached_limit = true;
            break Ok(());
        }
    };
    drop(input);
    clip.finish(&key)?;
    result?;
    ensure!(
        !reached_limit,
        "Recording saved at the available clip limit"
    );
    Ok(())
}

fn stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    Input {
        control,
        epoch,
        frames,
        errors,
    }: Input,
) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    let stream_errors = errors.clone();
    Ok(device.build_input_stream::<T, _, _>(
        config,
        move |samples, _| {
            if control.load(Ordering::Acquire) != epoch {
                return;
            }
            let count = samples.len() / channels;
            if count > 32_768 {
                let _ = errors.try_send((
                    epoch,
                    "The microphone sent more data than the recorder can buffer",
                ));
                return;
            }
            let mut mono = Vec::with_capacity(count * 2);
            for frame in samples.chunks_exact(channels) {
                let average =
                    frame.iter().copied().map(f32::from_sample_).sum::<f32>() / channels as f32;
                let pcm = (average.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
                mono.extend_from_slice(&pcm.to_le_bytes());
            }
            if control.load(Ordering::Acquire) == epoch
                && matches!(
                    frames.try_send((epoch, mono)),
                    Err(mpsc::TrySendError::Full(_))
                )
            {
                let _ =
                    errors.try_send((epoch, "The recorder could not keep up with the microphone"));
            }
        },
        move |_| {
            let _ = stream_errors
                .try_send((epoch, "The microphone disconnected or stopped responding"));
        },
        None,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotating_recordings_preserve_pcm_at_the_boundary() -> Result<()> {
        let root = tempfile::tempdir()?;
        let first = root.path().join("first");
        let second = root.path().join("second");
        let key = Key::temporary()?;
        let first_scope = Scope {
            meeting: 1,
            clip: 2,
            rate: 8000,
        };
        let second_scope = Scope {
            clip: 3,
            ..first_scope
        };
        let active = Arc::new(AtomicU64::new(0));
        let mut files = Files {
            clips: [(second.clone(), second_scope)].into(),
            active: Some(active.clone()),
        };
        let mut clip = Clip::open(&first, first_scope, 8000, Some(&active))?;
        let limit = 16000;
        let expected = vec![3; 15000]
            .into_iter()
            .chain(vec![5; 8000])
            .collect::<Vec<_>>();
        assert!(append_recording(
            &mut clip,
            &mut files,
            &key,
            limit,
            &expected[..15000]
        )?);
        assert_eq!(active.load(Ordering::Acquire), 2);
        assert!(append_recording(
            &mut clip,
            &mut files,
            &key,
            limit,
            &expected[15000..]
        )?);
        assert_eq!(active.load(Ordering::Acquire), 3);
        clip.finish(&key)?;
        let mut actual = Vec::new();
        store::scan(File::open(first)?, first_scope, Some((&key, &mut actual)))?;
        store::scan(File::open(second)?, second_scope, Some((&key, &mut actual)))?;
        assert_eq!(actual, expected);
        Ok(())
    }
}
