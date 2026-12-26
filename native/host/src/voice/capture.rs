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
use std::time::{Duration, Instant};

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

// Drop the local audio stream before releasing Studio's automatic session.
struct RecordingInput<S = AudioStream> {
    _stream: S,
    call: Option<super::studio::Call>,
    rate: u32,
}

enum AudioStream {
    Device {
        _stream: cpal::Stream,
    },
    #[cfg(target_os = "linux")]
    Pulse {
        _stream: Pulse,
    },
}

impl Input {
    fn open(self, default: Option<&cpal::Device>) -> Result<Option<RecordingInput>> {
        let epoch = self.epoch;
        let control = self.control.clone();
        let cancelled = || control.load(Ordering::Acquire) != epoch;
        if epoch & 1 != 0 || capture_stopped(epoch) || cancelled() {
            return Ok(None);
        }

        #[cfg(not(target_os = "linux"))]
        let studio_device;
        let (device, call) = if let Some(device) = default {
            (device, None)
        } else {
            let call = match super::studio::Call::begin(cancelled) {
                Err(_) if cancelled() => return Ok(None),
                result => result?,
            };
            if cancelled() {
                return Ok(None);
            }
            #[cfg(target_os = "linux")]
            {
                // CPAL's default ALSA input need not be the selected Pulse source.
                ensure!(
                    call.device_id() == "togle_clean_microphone",
                    "Unexpected Studio microphone."
                );
                let stream = Pulse::start(self)?;
                return Ok(Some(RecordingInput {
                    _stream: AudioStream::Pulse { _stream: stream },
                    call: Some(call),
                    rate: 48_000,
                }));
            }
            #[cfg(not(target_os = "linux"))]
            {
                #[cfg(target_os = "macos")]
                ensure!(
                    call.device_id() == "TogleMicrophone_UID",
                    "Unexpected Studio microphone."
                );
                // CPAL exposes the underlying MMDevice ID / Core Audio UID.
                // Never guess from a friendly name, or fall back to the default.
                studio_device = cpal::default_host()
                    .input_devices()?
                    .find(|d| d.id().is_ok_and(|id| id.1 == call.device_id()))
                    .context("Togle Microphone is unavailable. Check Togle Studio Setup.")?;
                (&studio_device, Some(call))
            }
        };
        let supported = device
            .default_input_config()
            .context("Could not open the microphone")?;
        let config = supported.config();
        let rate = config.sample_rate;
        ensure!(
            (8_000..=192_000).contains(&rate) && (1..=32).contains(&config.channels),
            "The microphone format is unsupported"
        );
        let stream = match supported.sample_format() {
            SampleFormat::F32 => stream::<f32>(device, &config, self),
            SampleFormat::I16 => stream::<i16>(device, &config, self),
            SampleFormat::U16 => stream::<u16>(device, &config, self),
            _ => bail!("The microphone sample format is unsupported"),
        }?;
        if cancelled() {
            return Ok(None);
        }
        stream.play().context("Allow microphone access to record")?;
        Ok(Some(RecordingInput {
            _stream: AudioStream::Device { _stream: stream },
            call,
            rate,
        }))
    }
}

#[cfg(target_os = "linux")]
mod pulse;

#[cfg(target_os = "linux")]
struct Pulse {
    closed: Arc<std::sync::atomic::AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

#[cfg(target_os = "linux")]
impl Pulse {
    fn start(input: Input) -> Result<Self> {
        let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done = closed.clone();
        let worker = std::thread::Builder::new()
            .name("togle-studio-input".into())
            .spawn(move || {
                let Input {
                    control,
                    epoch,
                    frames,
                    errors,
                } = input;
                let running =
                    || !done.load(Ordering::Acquire) && control.load(Ordering::Acquire) == epoch;
                let mut message = "Togle Microphone disconnected.";
                let result = pulse::record::<1920>(
                    "Togle",
                    "togle_clean_microphone",
                    libpulse_binding::sample::Format::S16le,
                    running,
                    |samples| {
                        if running() && frames.try_send((epoch, samples.to_vec())).is_err() {
                            message = "The recorder could not keep up with Togle Microphone.";
                            bail!(message);
                        }
                        Ok(())
                    },
                );
                if result.is_err() && running() {
                    let _ = errors.try_send((epoch, message));
                }
            })?;
        Ok(Self {
            closed,
            worker: Some(worker),
        })
    }
}

#[cfg(target_os = "linux")]
impl Drop for Pulse {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub fn record(
    files: Files,
    key: Key,
    control: Arc<AtomicU64>,
    seconds: u64,
    feed: Option<Feed>,
    use_studio: bool,
) -> Result<()> {
    let default = if use_studio {
        None
    } else {
        Some(
            cpal::default_host()
                .default_input_device()
                .context("No microphone is available")?,
        )
    };
    record_with_input(files, key, control, seconds, feed, |input| {
        input.open(default.as_ref())
    })
}

// Keep the recorder independent of the audio backend. Opening again after
// a pause always creates a fresh stream and, for Studio, a fresh connection.
fn record_with_input<S>(
    mut files: Files,
    key: Key,
    control: Arc<AtomicU64>,
    seconds: u64,
    mut feed: Option<Feed>,
    open: impl Fn(Input) -> Result<Option<RecordingInput<S>>>,
) -> Result<()> {
    let (tx, rx) = mpsc::sync_channel(24);
    let (error_tx, error_rx) = mpsc::sync_channel(4);
    let open_input = |epoch| {
        if epoch & 1 != 0 {
            return Ok(None);
        }
        open(Input {
            control: control.clone(),
            epoch,
            frames: tx.clone(),
            errors: error_tx.clone(),
        })
    };

    let (mut input_epoch, first) = loop {
        let epoch = control.load(Ordering::Acquire);
        if capture_stopped(epoch) {
            return Ok(());
        }
        if let Some(first) = open_input(epoch)? {
            break (epoch, first);
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    let rate = first.rate;
    let mut input = Some(first);
    let (path, scope) = files
        .clips
        .pop_front()
        .context("No recording can be saved")?;
    let mut clip = Clip::open(&path, scope, rate, files.active.as_deref())?;
    let limit = MAX_BYTES.min(u64::from(rate) * 2 * seconds);
    let mut reached_limit = false;
    let mut last_frame = Instant::now();
    let result = loop {
        let state = control.load(Ordering::Acquire);
        let epoch = capture_epoch(state);
        let (frame_epoch, frames) = if capture_stopped(state) {
            // Validate queued data once before releasing Studio and draining
            // the remaining callbacks from this recording.
            if epoch == input_epoch
                && let Some(call) = input.as_mut().and_then(|i| i.call.as_mut())
                && let Err(error) = call.check(Duration::ZERO)
            {
                break Err(error);
            }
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
                    Ok(Some(active)) if active.rate != rate => {
                        break Err(anyhow::anyhow!(
                            "The microphone format changed while recording was paused."
                        ));
                    }
                    Ok(input) => input,
                    Err(error) => break Err(error),
                };
                input_epoch = epoch;
                last_frame = Instant::now();
            }
            let received = rx.recv_timeout(Duration::from_millis(50));
            // A pause or input change may have happened while we waited. Check
            // the current stream before forwarding a block to either consumer.
            if epoch != capture_epoch(control.load(Ordering::Acquire)) {
                continue;
            }
            if let Some((_, error)) = error_rx.try_iter().find(|(failed, _)| *failed == epoch) {
                break Err(anyhow::anyhow!(error));
            }
            if let Some(call) = input.as_mut().and_then(|i| i.call.as_mut())
                && let Err(error) = call.check(last_frame.elapsed())
            {
                break Err(error);
            }
            match received {
                Ok(frame) => frame,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break Ok(()),
            }
        };
        if frame_epoch != capture_epoch(control.load(Ordering::Acquire)) {
            continue;
        }
        if input.as_ref().is_some_and(|i| i.call.is_some()) && !frames.is_empty() {
            last_frame = Instant::now();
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
    fn paused_stopped_or_superseded_requests_do_not_open_studio() -> Result<()> {
        let control = Arc::new(AtomicU64::new(1));
        for (epoch, state) in [(1, 1), (2, 3), (4, 6), (8, 8 | 1 << 63)] {
            control.store(state, Ordering::Release);
            let input = Input {
                control: control.clone(),
                epoch,
                frames: mpsc::sync_channel(1).0,
                errors: mpsc::sync_channel(1).0,
            };
            assert!(input.open(None)?.is_none());
        }
        Ok(())
    }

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

    // A sample block queued by an old stream after Pause must reach neither
    // the encrypted clip nor live captions. The companion run uses the real
    // Studio connection for this entire capture sequence.
    fn exercise_capture(studio_dir: Option<&Path>, disconnect: bool) -> Result<()> {
        use super::super::{stop_capture, studio::Call};
        let root = tempfile::tempdir()?;
        let file = root.path().join("meeting");
        let scope = Scope {
            meeting: 17,
            clip: 1,
            rate: 8_000,
        };
        let files = Files {
            clips: [(file.clone(), scope)].into(),
            active: None,
        };
        let key = Key::temporary()?;
        let writer = key.clone();
        let (feed, captions) = mpsc::sync_channel(8);
        let (opened, streams) = mpsc::channel();
        let control = Arc::new(AtomicU64::new(0));
        let worker_control = control.clone();
        let before = vec![21; 320];
        let after = vec![76; 320];
        let limit = Duration::from_secs(10);

        std::thread::scope(|threads| -> Result<()> {
            let worker = threads.spawn(move || {
                record_with_input(files, writer, worker_control, 120, Some(feed), |input| {
                    let call = studio_dir.map(Call::from_test_profile).transpose()?;
                    let (hold, released) = mpsc::channel::<()>();
                    opened
                        .send((input, released))
                        .map_err(|_| anyhow::anyhow!("Test stream closed."))?;
                    Ok(Some(RecordingInput {
                        _stream: hold,
                        call,
                        rate: 8_000,
                    }))
                })
            });
            // Stop the worker on early returns and assertion failures, too.
            struct Stop(Arc<AtomicU64>);
            impl Drop for Stop {
                fn drop(&mut self) {
                    stop_capture(&self.0);
                }
            }
            let _stop = Stop(control.clone());
            let (first, released) = streams.recv_timeout(limit)?;
            assert_eq!(first.epoch, 0);
            first.frames.send((first.epoch, before.clone()))?;
            assert_eq!(captions.recv_timeout(limit)?, (0, 8_000, before.clone()));

            // The overlapping call must survive both the pause and the stop.
            let mut other = studio_dir.map(Call::from_test_profile).transpose()?;
            control.store(1, Ordering::Release);
            assert!(matches!(
                released.recv_timeout(limit),
                Err(RecvTimeoutError::Disconnected)
            ));
            first.frames.send((first.epoch, vec![33; 320]))?;
            control.store(2, Ordering::Release);
            let (second, released) = streams.recv_timeout(limit)?;
            assert_eq!(second.epoch, 2);
            first
                .errors
                .send((first.epoch, "late error from old input"))?;
            first.frames.send((first.epoch, vec![44; 320]))?;
            second.frames.send((second.epoch, after.clone()))?;
            assert_eq!(captions.recv_timeout(limit)?, (2, 8_000, after.clone()));

            if disconnect {
                second
                    .errors
                    .send((second.epoch, "test microphone disconnected"))?;
            } else {
                stop_capture(&control);
            }
            assert!(matches!(
                released.recv_timeout(limit),
                Err(RecvTimeoutError::Disconnected)
            ));
            let result = worker.join().unwrap();
            if disconnect {
                assert_eq!(
                    result.unwrap_err().to_string(),
                    "test microphone disconnected"
                );
            } else {
                result?;
            }
            if let Some(call) = &mut other {
                call.check(Duration::ZERO)?;
            }
            assert!(streams.try_recv().is_err());
            assert!(captions.try_recv().is_err());
            Ok(())
        })?;

        let mut actual = Vec::new();
        store::scan(File::open(file)?, scope, Some((&key, &mut actual)))?;
        assert_eq!(actual, [before, after].concat());
        Ok(())
    }

    #[test]
    fn pause_resume_and_loss_keep_only_current_audio_in_clips_and_captions() -> Result<()> {
        exercise_capture(None, false)?;
        exercise_capture(None, true)
    }

    /// Only the private checkout's isolated Xvfb and Pulse test session can
    /// supply this fixture. The recorder goes through its regular Studio path.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an isolated Studio test session"]
    fn linux_studio_meeting() -> Result<()> {
        use std::{env, os::unix::fs::FileTypeExt};
        let runtime =
            PathBuf::from(env::var_os("XDG_RUNTIME_DIR").context("Missing test runtime")?);
        let socket = runtime.join("pulse/native");
        let config = runtime.join("config");
        ensure!(
            env::var("TOGLE_TEST_AUDIO").as_deref() == Ok("1")
                && runtime.parent() == Some(Path::new("/tmp"))
                && runtime
                    .file_name()
                    .is_some_and(|s| s.to_string_lossy().starts_with("togle-native-test-"))
                && env::var_os("XDG_CONFIG_HOME").as_deref() == Some(config.as_os_str())
                && env::var("PULSE_SERVER")? == format!("unix:{}", socket.display())
                && socket.metadata()?.file_type().is_socket()
                && config
                    .join("Togle Studio/link.sock")
                    .metadata()?
                    .file_type()
                    .is_socket(),
            "Only run with Togle Studio's private Linux fixture."
        );
        let dir = tempfile::tempdir_in(&runtime)?;
        let file = dir.path().join("meeting");
        let scope = Scope {
            meeting: 1,
            clip: 1,
            rate: 48_000,
        };
        let files = Files {
            clips: [(file.clone(), scope)].into(),
            active: None,
        };
        let key = Key::temporary()?;
        let writer = key.clone();
        let (feed, captions) = mpsc::sync_channel(128);
        let control = Arc::new(AtomicU64::new(0));
        let stop = control.clone();
        let worker =
            std::thread::spawn(move || record(files, writer, control, 8, Some(feed), true));
        let mut expected = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(6);
        while expected.len() < 144_000 && Instant::now() < deadline {
            match captions.recv_timeout(Duration::from_millis(100)) {
                Ok((0, 48_000, bytes)) => expected.extend(bytes),
                Err(RecvTimeoutError::Timeout) => continue,
                _ => break,
            }
        }
        super::super::stop_capture(&stop);
        worker.join().unwrap()?;
        for (epoch, rate, bytes) in captions {
            assert_eq!((epoch, rate), (0, 48_000));
            expected.extend(bytes);
        }
        ensure!(
            expected.len() >= 144_000,
            "Too little audio reached the recorder."
        );
        let mut actual = Vec::new();
        store::scan(File::open(file)?, scope, Some((&key, &mut actual)))?;
        ensure!(
            actual == expected,
            "Saved audio and caption input differed."
        );
        let signal = actual
            .chunks_exact(2)
            .filter(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs() > 65)
            .count();
        ensure!(signal > 480, "The meeting contained only silence.");
        Ok(())
    }

    #[test]
    #[ignore = "requires the companion test in Togle Studio"]
    fn studio_companion_from_private_checkout() -> Result<()> {
        let dir = PathBuf::from(
            std::env::var_os("TOGLE_STUDIO_FIXTURE").context("Missing Studio test fixture")?,
        );
        exercise_capture(Some(&dir), false)
    }
}
