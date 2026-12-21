use anyhow::{Context, Result, anyhow, ensure};
use block2::RcBlock;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use objc2::{
    MainThreadMarker, class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, ProtocolObject},
};
use objc2_avf_audio::{
    AVAudioSession, AVAudioSessionCategoryRecord, AVAudioSessionRecordPermission,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSNotificationName, NSObjectProtocol,
};
use std::{
    ptr::NonNull,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, TryRecvError, sync_channel},
    },
};
use togle_session::CAPTION_RATE;

const BATCH: usize = CAPTION_RATE as usize / 10;

#[link(name = "UIKit", kind = "framework")]
unsafe extern "C" {
    static UIApplicationWillResignActiveNotification: &'static NSNotificationName;
}

// These AVAudioSession methods support the deployment target of iOS 15.
#[allow(deprecated)]
pub fn request_permission() -> Result<bool> {
    ensure_foreground()?;
    // SAFETY: This runs on the main thread. The completion block owns no state.
    unsafe {
        let session = AVAudioSession::sharedInstance();
        match session.recordPermission() {
            AVAudioSessionRecordPermission::Granted => Ok(true),
            AVAudioSessionRecordPermission::Undetermined => {
                let done = RcBlock::new(|_: Bool| {});
                session.requestRecordPermission(&done);
                Ok(false)
            }
            _ => Err(anyhow!("Allow microphone access for Togle in Settings")),
        }
    }
}

fn ensure_foreground() -> Result<()> {
    MainThreadMarker::new().context("Open the meeting on the phone before starting captions")?;
    // SAFETY: UIKit's UIApplication singleton is queried on the main thread.
    let state: isize = unsafe {
        let app: Retained<AnyObject> = msg_send![class!(UIApplication), sharedApplication];
        msg_send![&*app, applicationState]
    };
    ensure!(state == 0, "Keep this meeting open to use the microphone");
    Ok(())
}

struct AudioSession(Retained<AVAudioSession>);

impl Drop for AudioSession {
    fn drop(&mut self) {
        // SAFETY: The stream has already been disposed on the main thread.
        let _ = unsafe { self.0.setActive_error(false) };
    }
}

pub struct Microphone {
    stream: Option<cpal::Stream>,
    _session: AudioSession,
    stopped: Arc<AtomicBool>,
    observer: Retained<ProtocolObject<dyn NSObjectProtocol>>,
    frames: Receiver<Vec<i16>>,
}

impl Microphone {
    pub fn start() -> Result<Self> {
        ensure!(
            request_permission()?,
            "The microphone permission is unavailable"
        );
        // SAFETY: The user already granted permission and the app is active.
        let session = unsafe {
            let session = AVAudioSession::sharedInstance();
            let category = AVAudioSessionCategoryRecord.context("Recording is unavailable")?;
            session
                .setCategory_error(category)
                .map_err(|_| anyhow!("Could not set up the microphone"))?;
            session
                .setActive_error(true)
                .map_err(|_| anyhow!("Could not activate the microphone"))?;
            AudioSession(session)
        };
        let device = cpal::default_host()
            .default_input_device()
            .context("No microphone is available")?;
        let supported = device.default_input_config()?;
        let config = supported.config();
        let stopped = Arc::new(AtomicBool::new(false));
        let (send, frames) = sync_channel(10);
        let stream = match supported.sample_format() {
            SampleFormat::F32 => input::<f32>(&device, &config, stopped.clone(), send)?,
            SampleFormat::I16 => input::<i16>(&device, &config, stopped.clone(), send)?,
            SampleFormat::I32 => input::<i32>(&device, &config, stopped.clone(), send)?,
            _ => return Err(anyhow!("This microphone audio format is unavailable")),
        };
        stream.play()?;
        let gate = stopped.clone();
        let inactive = RcBlock::new(move |_: NonNull<NSNotification>| {
            gate.store(true, Ordering::Release);
        });
        // SAFETY: UIKit posts this notification on the main thread. The
        // sendable block only sets an atomic flag and is removed on drop.
        let observer = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(UIApplicationWillResignActiveNotification),
                None,
                None,
                &inactive,
            )
        };
        Ok(Self {
            stream: Some(stream),
            _session: session,
            stopped,
            observer,
            frames,
        })
    }

    pub fn next(&self) -> Result<Option<Vec<i16>>> {
        ensure_foreground()?;
        ensure!(
            !self.stopped.load(Ordering::Acquire),
            "The microphone stopped"
        );
        match self.frames.try_recv() {
            Ok(frame) => Ok(Some(frame)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(anyhow!("The microphone stopped")),
        }
    }

    pub fn finish(mut self, buffer: &mut Vec<i16>) -> Result<()> {
        ensure_foreground()?;
        self.stopped.store(true, Ordering::Release);
        drop(self.stream.take());
        for frame in self.frames.try_iter() {
            buffer.extend(frame);
        }
        Ok(())
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        drop(self.stream.take());
        // SAFETY: This token belongs to this notification center.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver((*self.observer).as_ref()) };
    }
}

fn input<T: SizedSample>(
    device: &cpal::Device,
    config: &StreamConfig,
    stopped: Arc<AtomicBool>,
    send: std::sync::mpsc::SyncSender<Vec<i16>>,
) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    let rate = config.sample_rate;
    let channels = usize::from(config.channels);
    ensure!(
        rate >= CAPTION_RATE && channels > 0,
        "The microphone format is unavailable"
    );
    let failed = stopped.clone();
    let mut phase = 0;
    let mut batch = Vec::with_capacity(BATCH);
    Ok(device.build_input_stream(
        config,
        move |samples: &[T], _| {
            if stopped.load(Ordering::Acquire) {
                return;
            }
            for frame in samples.chunks_exact(channels) {
                phase += CAPTION_RATE;
                if phase < rate {
                    continue;
                }
                phase -= rate;
                let average = frame
                    .iter()
                    .map(|sample| f32::from_sample_(*sample))
                    .sum::<f32>()
                    / channels as f32;
                batch.push((average.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16);
                if batch.len() == BATCH {
                    let ready = std::mem::replace(&mut batch, Vec::with_capacity(BATCH));
                    if send.try_send(ready).is_err() {
                        stopped.store(true, Ordering::Release);
                        break;
                    }
                }
            }
        },
        move |_| failed.store(true, Ordering::Release),
        None,
    )?)
}
